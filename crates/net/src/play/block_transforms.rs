//! Превращения блоков: топор, мотыга, воск, окисление.

use super::*;

/// `ChangeOverTimeBlock.getNextState`: шанс постареть среди `later` блоков
/// старше и `same` ровесников; первая стадия медленнее (`getChanceModifier`).
fn oxidation_chance(later: f32, same: f32, age: u8) -> f32 {
    let factor = (later + 1.0) / (same + later + 1.0);
    factor * factor * if age == 1 { 0.75 } else { 1.0 }
}

#[own_unit]
impl PlayPlan {
    /// `EyeblossomBlock.tryChangingState` из случайного (`long`) или
    /// назначенного тика.
    ///
    /// Атрибут `gameplay/eyeblossom_open` идёт из таймлайна `day` (только у
    /// оверворлда): `true` с 12600 до 23401, иначе `false`. В Аду и Краю
    /// таймлайна нет — `TriState.DEFAULT`, цветок остаётся как есть. Сменив
    /// вид, цветок назначает тики таким же цветкам в ±3/±2/±3 с задержкой
    /// `nextIntBetweenInclusive(⌊5d⌋, ⌊10d⌋)` — волна расходится по поляне.
    pub(super) fn eyeblossom_tick(&self, pos: [i32; 3], state: u32, long: bool) {
        let name = self.state_name(state);
        let potted = name.contains(":potted_");
        let open = name.ends_with("_open_eyeblossom") || name == "minecraft:open_eyeblossom";
        if self.active_dim() != Dimension::Overworld {
            return;
        }
        let should_open = crate::plants::eyeblossom_open_at(self.day_time.load(Ordering::Relaxed));
        if should_open == open {
            return;
        }
        let (target, long_sound, short_sound, color) = if open {
            (
                "minecraft:closed_eyeblossom",
                "minecraft:block.eyeblossom.close_long",
                "minecraft:block.eyeblossom.close",
                6250335,
            )
        } else {
            (
                "minecraft:open_eyeblossom",
                "minecraft:block.eyeblossom.open_long",
                "minecraft:block.eyeblossom.open",
                16545810,
            )
        };
        let pot = target.replace(":", ":potted_");
        let target = if potted { pot.as_str() } else { target };
        let Some(&next) = self.survival.block_defaults.get(target) else {
            return;
        };
        self.set_block(pos, next);
        let center = [
            pos[0] as f64 + 0.5,
            pos[1] as f64 + 0.5,
            pos[2] as f64 + 0.5,
        ];
        self.emit_vibration(center, "minecraft:block_change");
        // `Type.spawnTransformParticle`: след к случайной точке над цветком.
        let scale = 0.5 + rand::random::<f64>();
        let dir = [
            rand::random::<f64>() - 0.5,
            rand::random::<f64>() + 1.0,
            rand::random::<f64>() - 0.5,
        ];
        let to = [
            center[0] + dir[0] * scale,
            center[1] + dir[1] * scale,
            center[2] + dir[2] * scale,
        ];
        if let Some(&particle) = self.particle_types.lock().unwrap().get("minecraft:trail") {
            let body = play::trail_body(to, color, (20.0 * scale) as i32);
            self.hub.send(
                None,
                play::level_particles_with(
                    self.ids.level_particles,
                    particle,
                    Some(&body),
                    false,
                    center,
                    [0.0; 3],
                    0.0,
                    1,
                ),
            );
        }
        for dx in -3..=3 {
            for dy in -2..=2 {
                for dz in -3..=3 {
                    let p = [pos[0] + dx, pos[1] + dy, pos[2] + dz];
                    if self.block(p) != Some(state) {
                        continue;
                    }
                    let d = ((dx * dx + dy * dy + dz * dz) as f64).sqrt();
                    let (lo, hi) = ((d * 5.0) as u64, (d * 10.0) as u64);
                    self.schedule(p, lo + rand::random::<u64>() % (hi - lo + 1));
                }
            }
        }
        let sound = if long { long_sound } else { short_sound };
        self.block_sound(None, sound, pos, 1.0, 1.0);
    }

    /// Превращение блока предметом в руке: воск соты или первое подходящее
    /// превращение компонента `block_transformer`. Возвращает, тратится ли
    /// предмет из стопки и сколько износа у инструмента.
    ///
    /// `blocking` — `playerHasBlockingItemUseIntent`: основная рука, во
    /// второй щит и игрок не приседает — инструмент не действует.
    pub(super) fn item_transform(
        &self,
        uuid: Uuid,
        held: Stack,
        blocking: bool,
        pos: [i32; 3],
        face: u8,
    ) -> Option<(bool, i32)> {
        let here = self.block(pos)?;
        let pl = &self.survival.placement;
        let t = &self.survival.transforms;
        let item = self.item_name(held.item).to_owned();
        let name = self.state_name(here).to_owned();
        let center = [
            pos[0] as f64 + 0.5,
            pos[1] as f64 + 0.5,
            pos[2] as f64 + 0.5,
        ];
        let partner = if is_copper_chest(&name) {
            self.chest_partner(pos)
        } else {
            None
        };
        let at_partner = |event: i32, sound: Option<&str>| {
            if let Some((other, _)) = partner {
                let c = [
                    other[0] as f64 + 0.5,
                    other[1] as f64 + 0.5,
                    other[2] as f64 + 0.5,
                ];
                self.emit_vibration_from(c, "minecraft:block_change", uuid);
                if event != 0 {
                    self.hub.send(
                        Some(uuid),
                        play::level_event(self.ids.level_event, event, other, 0, false),
                    );
                }
                if let Some(sound) = sound {
                    self.block_sound(Some(uuid), sound, other, 1.0, 1.0);
                }
            }
        };
        if item == "minecraft:honeycomb" {
            let waxed = t.waxed.get(&name)?;
            let mut next = *self.survival.block_defaults.get(waxed)?;
            for (k, v) in pl.props(here) {
                next = pl.with_prop(next, k, v).unwrap_or(next);
            }
            self.put_transformed(pos, &name, next);
            self.emit_vibration_from(center, "minecraft:block_change", uuid);
            self.hub.send(
                Some(uuid),
                play::level_event(
                    self.ids.level_event,
                    crate::transform::EVENT_WAX_ON,
                    pos,
                    0,
                    false,
                ),
            );
            self.block_sound(Some(uuid), "minecraft:item.honeycomb.wax_on", pos, 1.0, 1.0);
            at_partner(
                crate::transform::EVENT_WAX_ON,
                Some("minecraft:item.honeycomb.wax_on"),
            );
            return Some((true, 0));
        }
        if blocking {
            return None;
        }
        let list = t.for_item(&item)?;
        let name_at = |p: [i32; 3]| {
            self.block(p).map_or_else(
                || "minecraft:air".to_owned(),
                |s| self.state_name(s).to_owned(),
            )
        };
        for tr in list {
            if tr.disallowed_faces.contains(&face) {
                continue;
            }
            let Some(next) = tr.result(pos, here, &name_at, pl, &self.survival.block_defaults)
            else {
                continue;
            };
            // `dropFromBlockInteractLootTable` до смены блока.
            if let Some(table) = &tr.loot {
                let none = |_: &str| None;
                let level = |_: &str| 0;
                let ctx = crate::loot::Ctx {
                    prop: &none,
                    table,
                    block: "",
                    tool: Some(&item),
                    level: &level,
                    entity: None,
                    killed_by_player: true,
                    smelt: &|_| None,
                    tagged: &|_| false,
                    location: &|_| false,
                };
                for drop in self.roll_with_modifiers(&ctx, None, None, &mut rand::thread_rng()) {
                    for stack in self.drop_stacks(&drop, Some(pos)) {
                        let (from, vel) = if tr.drop_from_face {
                            crate::transform::pop_from_face(pos, face, rand::random())
                        } else {
                            (
                                items::pop_point(pos, rand::random()),
                                items::pop_velocity(rand::random(), rand::random()),
                            )
                        };
                        self.drop_item(from, vel, stack, items::BLOCK_DELAY);
                    }
                }
            }
            self.put_transformed(pos, &name, next);
            if tr.update_from_neighbors {
                self.update_connections(pos);
            }
            if let Some(sound) = &tr.sound {
                self.block_sound(Some(uuid), sound, pos, 1.0, 1.0);
            }
            if tr.event != 0 {
                self.hub.send(
                    Some(uuid),
                    play::level_event(self.ids.level_event, tr.event, pos, 0, false),
                );
            }
            self.emit_vibration_from(center, "minecraft:block_change", uuid);
            if tr.copper_chest {
                at_partner(tr.event, None);
            }
            return Some((tr.consume_on_use, tr.item_damage));
        }
        None
    }

    /// `setBlock(pos, state, 11)` превращённого блока. Медный сундук меняет
    /// обе половины разом, сохраняя связь и инвентари.
    /// `CampfireBlock.douse`: гасит горящий костёр. Лопата (`useItemOn`)
    /// шлёт событие 1009 всем; вода (`placeLiquid`) играет
    /// `block.fire.extinguish` и заводняет костёр.
    pub(super) fn douse_campfire(&self, source: Option<Uuid>, pos: [i32; 3], water: bool) -> bool {
        let Some(state) = self.block(pos) else {
            return false;
        };
        let pl = &self.survival.placement;
        if !matches!(
            self.state_name(state),
            "minecraft:campfire" | "minecraft:soul_campfire"
        ) || pl.prop(state, "lit") != Some("true")
            || (water && pl.prop(state, "waterlogged") == Some("true"))
        {
            return false;
        }
        let Some(mut next) = pl.with_prop(state, "lit", "false") else {
            return false;
        };
        if water {
            next = pl.with_prop(next, "waterlogged", "true").unwrap_or(next);
            self.block_sound(None, "minecraft:block.fire.extinguish", pos, 1.0, 1.0);
        } else {
            self.hub.send(
                None,
                play::level_event(self.ids.level_event, 1009, pos, 0, false),
            );
        }
        let center = [
            pos[0] as f64 + 0.5,
            pos[1] as f64 + 0.5,
            pos[2] as f64 + 0.5,
        ];
        match source {
            Some(uuid) => self.emit_vibration_from(center, "minecraft:block_change", uuid),
            None => self.emit_vibration(center, "minecraft:block_change"),
        }
        self.set_block(pos, next);
        self.wake_near(pos);
        true
    }

    pub(super) fn put_transformed(&self, pos: [i32; 3], old_name: &str, next: u32) {
        if is_copper_chest(old_name)
            && let Some(c) = self.survival.chests.get(&next).copied()
        {
            self.set_copper_chest(pos, c.copper);
            return;
        }
        self.set_block(pos, next);
        self.wake_near(pos);
    }

    /// `ChangeOverTimeBlock.getNextState`: медь в манхэттенском радиусе 4.
    /// Любой сосед моложе — стоп; иначе шанс `((later+1)/(same+later+1))²`:
    /// сплошная медь ржавеет медленно, а старые соседи подгоняют.
    /// у неокисленной стадии ещё ×0.75 (`getChanceModifier`).
    pub(super) fn weathering_advances(&self, pos: [i32; 3], age: u8) -> bool {
        let t = &self.survival.transforms;
        let mut same = 0f32;
        let mut later = 0f32;
        for dx in -4i32..=4 {
            for dy in -4i32..=4 {
                for dz in -4i32..=4 {
                    if dx == 0 && dy == 0 && dz == 0 || dx.abs() + dy.abs() + dz.abs() > 4 {
                        continue;
                    }
                    let p = [pos[0] + dx, pos[1] + dy, pos[2] + dz];
                    let Some(state) = self.block(p) else { continue };
                    let Some(other_age) = t.copper_age(self.state_name(state)) else {
                        continue;
                    };
                    if other_age < age {
                        return false;
                    }
                    if other_age == age {
                        same += 1.0;
                    } else {
                        later += 1.0;
                    }
                }
            }
        }
        rand::random::<f32>() < oxidation_chance(later, same, age)
    }

    /// `WeatheringCopper.changeOverTime` из случайного тика: шанс 0.05688889,
    /// затем `getNextState`; следующая стадия берёт свойства блока.
    pub(super) fn tick_weathering(&self, pos: [i32; 3], state: u32) {
        if rand::random::<f32>() >= 0.05688889 {
            return;
        }
        let Some((age, Some(next))) = self
            .survival
            .transforms
            .weathering
            .get(self.state_name(state))
            .cloned()
        else {
            return;
        };
        if !self.weathering_advances(pos, age) {
            return;
        }
        let pl = &self.survival.placement;
        let Some(&default) = self.survival.block_defaults.get(&next) else {
            return;
        };
        let mut s = default;
        for (k, v) in pl.props(state) {
            s = pl.with_prop(s, k, v).unwrap_or(s);
        }
        if self.form_block(pos, s) {
            self.wake_near(pos);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copper_ages_slower_among_its_peers() {
        assert_eq!(oxidation_chance(0.0, 0.0, 0), 1.0);
        assert_eq!(oxidation_chance(0.0, 0.0, 1), 0.75);
        assert_eq!(oxidation_chance(0.0, 3.0, 0), 1.0 / 16.0);
        assert_eq!(oxidation_chance(3.0, 0.0, 0), 1.0);
    }
}
