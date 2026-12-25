//! Огонь: распространение и поджог.

use super::*;

#[own_unit]
impl PlayPlan {
    pub(super) fn collect_fires(
        &self,
        (cx, cz): (i32, i32),
        column: &ChunkColumn,
    ) -> Vec<[i32; 3]> {
        let mut out = Vec::new();
        let burning = |s: u32| crate::fire::is_fire(self.state_name(s));
        for (section_y, section) in column.sections.iter().enumerate() {
            if !section.any_state(burning) {
                continue;
            }
            for i in 0..4096 {
                if burning(section.get(i)) {
                    out.push([
                        cx * 16 + (i & 15) as i32,
                        self.min_y() + section_y as i32 * 16 + (i >> 8) as i32,
                        cz * 16 + ((i >> 4) & 15) as i32,
                    ]);
                }
            }
        }
        out
    }

    pub(super) fn fire_fuel(&self, pos: [i32; 3]) -> Option<(u32, u32)> {
        crate::fire::flammability(self.state_name(self.block(pos)?))
    }

    pub(super) fn fire_state(&self, pos: [i32; 3], age: u8) -> Option<u32> {
        let below = [pos[0], pos[1] - 1, pos[2]];
        let support = self.block(below)?;
        let base = if matches!(
            self.state_name(support),
            "minecraft:soul_sand" | "minecraft:soul_soil"
        ) {
            "minecraft:soul_fire"
        } else {
            "minecraft:fire"
        };
        let mut state = *self.survival.block_defaults.get(base)?;
        if base == "minecraft:soul_fire" {
            return Some(state);
        }
        let sturdy = self.survival.placement.sturdy(support, 1);
        let near = (0..6).any(|d| self.fire_fuel(crate::redstone::step(pos, d)).is_some());
        if !sturdy && !near {
            return None;
        }
        state = self
            .survival
            .placement
            .with_prop(state, "age", &age.min(15).to_string())
            .unwrap_or(state);
        if !sturdy {
            for (d, prop) in [
                (1, "up"),
                (2, "north"),
                (3, "south"),
                (4, "west"),
                (5, "east"),
            ] {
                if self.fire_fuel(crate::redstone::step(pos, d)).is_some() {
                    state = self
                        .survival
                        .placement
                        .with_prop(state, prop, "true")
                        .unwrap_or(state);
                }
            }
        }
        Some(state)
    }

    /// Дождь достигает клетки только если над ней нет блоков и в биоме
    /// именно дождь (`Level.isRainingAt`): в пустыне и снежном биоме огонь
    /// от общей погоды не гаснет.
    pub(super) fn fire_rained_on(&self, pos: [i32; 3]) -> bool {
        if !self.vars.weather().rain || !self.raining_at(pos) {
            return false;
        }
        let top = self.min_y() + self.template().height() as i32;
        (pos[1] + 1..top).all(|y| {
            self.block([pos[0], y, pos[2]])
                .is_some_and(|s| self.state_name(s).ends_with(":air"))
        })
    }

    /// `BlockIgniteEvent`: `x y z ПРИЧИНА [sx sy sz|-] [uuid|-]` → `c` отменяет.
    pub(super) fn ignite_cancelled(
        &self,
        pos: [i32; 3],
        cause: &str,
        source: Option<[i32; 3]>,
        player: Option<Uuid>,
    ) -> bool {
        self.sync_event(Event::Ignite, || {
            let src =
                source.map_or_else(|| "-".to_owned(), |s| format!("{} {} {}", s[0], s[1], s[2]));
            let who = player.map_or_else(|| "-".to_owned(), |u| u.to_string());
            format!("{} {} {} {cause} {src} {who}", pos[0], pos[1], pos[2])
        })
        .is_some_and(|r| r.trim() == "c")
    }

    /// `BlockBurnEvent`: `x y z sx sy sz` (горящий блок и огонь) → `c` отменяет.
    pub(super) fn burn_cancelled(&self, pos: [i32; 3], fire: [i32; 3]) -> bool {
        self.sync_event(Event::Burn, || {
            format!(
                "{} {} {} {} {} {}",
                pos[0], pos[1], pos[2], fire[0], fire[1], fire[2]
            )
        })
        .is_some_and(|r| r.trim() == "c")
    }

    pub(super) fn ignite_at(&self, pos: [i32; 3], age: u8) -> bool {
        let Some(state) = self.block(pos) else {
            return false;
        };
        if block_use::can_light(&self.survival.placement, state)
            && let Some(lit) = self.survival.placement.with_prop(state, "lit", "true")
        {
            self.set_block(pos, lit);
            return true;
        }
        if self.state_name(state) == "minecraft:tnt" {
            if self.prime_tnt(pos, crate::tnt::FUSE, "FIRE", None, None) {
                self.redstone_update(&crate::redstone::around(pos));
                return true;
            }
            return false;
        }
        if !self.state_name(state).ends_with(":air") {
            return false;
        }
        // `BaseFireBlock.onPlace`: в пустой рамке портала огонь зажигает портал.
        if self.try_light_portal(pos, age) {
            return true;
        }
        let Some(fire) = self.fire_state(pos, age) else {
            return false;
        };
        self.set_block(pos, fire);
        self.redstone_update(&crate::redstone::around(pos));
        true
    }

    /// `ServerLevel.canSpreadFireAround`: `-1` обновляет огонь везде, иначе
    /// только если игрок не в режиме наблюдателя ближе радиуса.
    pub(super) fn fire_may_spread(&self, pos: [i32; 3]) -> bool {
        let radius = self.vars.number("fire_spread_radius_around_player");
        if radius == -1 {
            return true;
        }
        let dim = self.active_dim();
        // `live` раньше `hub.players` (docs/lock-order.md).
        let modes: Vec<(Uuid, u8)> = self
            .live
            .lock()
            .unwrap()
            .iter()
            .map(|(id, live)| (*id, live.game_mode))
            .collect();
        let players = self.hub.players.lock().unwrap();
        players.values().filter(|p| p.dimension == dim).any(|p| {
            let mode = modes
                .iter()
                .find(|(id, _)| *id == p.entry.uuid)
                .map(|(_, mode)| i32::from(*mode))
                .unwrap_or(p.entry.game_mode);
            mode != 3 && crate::fire::within_spread(p.pos, pos, radius)
        })
    }

    pub(super) fn fire_tick(&self, pos: [i32; 3], old: u32) {
        // `FireBlock.tick` всегда ставит следующий тик, а само обновление
        // (возраст, затухание, распространение) — только рядом с игроком.
        if !self.fire_may_spread(pos) {
            self.schedule(pos, crate::fire::TICK_DELAY);
            return;
        }
        let old_name = self.state_name(old);
        let age = self
            .survival
            .placement
            .prop(old, "age")
            .and_then(|v| v.parse::<u8>().ok())
            .unwrap_or(0);
        let Some(next) = self.fire_state(pos, age) else {
            self.fade_block(pos, AIR);
            return;
        };
        if self.fire_rained_on(pos) {
            self.fade_block(pos, AIR);
            return;
        }
        if old_name == "minecraft:soul_fire" || self.state_name(next) == "minecraft:soul_fire" {
            if next != old {
                self.set_block(pos, next);
            } else {
                self.schedule(pos, crate::fire::TICK_DELAY);
            }
            return;
        }
        let age = crate::fire::next_age(age, rand::random());
        let next = self.fire_state(pos, age).unwrap_or(next);
        if next != old {
            self.set_block(pos, next);
        } else {
            self.schedule(pos, crate::fire::TICK_DELAY + rand::random::<u64>() % 10);
        }
        let has_fuel = (0..6).any(|d| self.fire_fuel(crate::redstone::step(pos, d)).is_some());
        let eternal = self.block([pos[0], pos[1] - 1, pos[2]]).is_some_and(|s| {
            matches!(
                self.state_name(s),
                "minecraft:netherrack" | "minecraft:magma_block"
            )
        });
        if age == 15 && !eternal && !has_fuel && rand::random::<u8>().is_multiple_of(4) {
            self.fade_block(pos, AIR);
            return;
        }
        // FireBlock.tryCatchFire: соседний блок либо сгорает, либо становится огнём.
        for d in 0..6 {
            let target = crate::redstone::step(pos, d);
            let Some((_, burn)) = self.fire_fuel(target) else {
                continue;
            };
            let denominator = if d < 2 { 250 } else { 300 };
            if rand::random::<u32>() % denominator >= burn {
                continue;
            }
            // `BlockBurnEvent` в `checkBurnOut` (CraftBukkit) — до поджига ТНТ.
            if self.burn_cancelled(target, pos) {
                continue;
            }
            if self.state_name(self.block(target).unwrap_or(AIR)) == "minecraft:tnt" {
                self.ignite_at(target, 0);
                continue;
            }
            let Some(state) = self.block(target) else {
                continue;
            };
            self.wake_bed(target);
            if self.block_entity(target).is_some() && self.vars.flag("block_drops") {
                let from = target.map(|v| v as f64 + 0.5);
                for stack in self.container_items(target).into_iter().flatten() {
                    self.drop_item(
                        from,
                        items::pop_velocity(rand::random(), rand::random()),
                        stack,
                        items::BLOCK_DELAY,
                    );
                }
            }
            self.set_block_entity(target, None);
            self.set_block(target, AIR);
            self.unlink_chest(target, state);
            self.update_connections(target);
            if !rand::random::<u8>().is_multiple_of(3) && !self.fire_rained_on(target) {
                self.ignite_at(
                    target,
                    age.saturating_add(rand::random::<u8>() % 5 / 4).min(15),
                );
            }
            self.redstone_update(&crate::redstone::around(target));
        }
        // Пламя переходит в соседний воздух, если рядом есть горючая грань.
        for d in 0..6 {
            let target = crate::redstone::step(pos, d);
            if !self
                .block(target)
                .is_some_and(|s| self.state_name(s).ends_with(":air"))
            {
                continue;
            }
            let encouragement = (0..6)
                .filter_map(|side| {
                    self.fire_fuel(crate::redstone::step(target, side))
                        .map(|f| f.0)
                })
                .max()
                .unwrap_or(0);
            if encouragement > 0
                && rand::random::<u32>() % (age as u32 + 30) < encouragement / 3
                && !self.fire_rained_on(target)
                && !self.ignite_cancelled(target, "SPREAD", Some(pos), None)
                && self
                    .fire_state(target, age.saturating_add(1).min(15))
                    .is_none_or(|fire| {
                        self.state_event(Event::BlockSpread, target, fire, || {
                            world_events::xyz(pos)
                        })
                        .is_some()
                    })
            {
                self.ignite_at(target, age.saturating_add(1).min(15));
            }
        }
    }
}
