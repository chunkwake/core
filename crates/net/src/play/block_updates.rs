//! Что блок делает, когда меняется сосед: потеря опоры, новая форма,
//! падение, застывание цементного порошка, гибель коралла, губка, тропинка и
//! большой капельник (`updateShape`, `neighborChanged` и `tick` этих блоков).
//! Сами правила опор — в [`crate::support`].

use super::*;
use crate::support::{Habit, Loss};
use world_events::xyz;

/// Итог реакции блока на соседа для волны обновлений.
pub(super) enum Reaction {
    Keep,
    /// Новая форма: её ставит волна.
    Put(u32),
    /// Мир уже изменён: волна перечитывает блоки.
    Changed,
}

/// `BigDripleafBlock.DELAY_UNTIL_NEXT_TILT_STATE`.
fn tilt_delay(tilt: &str) -> Option<u64> {
    match tilt {
        "unstable" | "partial" => Some(10),
        "full" => Some(100),
        _ => None,
    }
}

#[own_unit]
impl PlayPlan {
    /// Что остаётся на месте блока: вода у заводнённого и водорослей.
    pub(super) fn remains(&self, s: u32) -> u32 {
        let pl = &self.survival.placement;
        if matches!(
            pl.name(s),
            Some("minecraft:water" | "minecraft:lava") | None
        ) {
            return AIR;
        }
        match crate::fluids::state_fluid(pl, s) {
            Some(f) if f.source && f.kind == crate::fluids::Kind::Water => {
                self.fluid_state(Some(f))
            }
            _ => AIR,
        }
    }

    fn is_water(&self, s: u32) -> bool {
        crate::fluids::state_fluid(&self.survival.placement, s)
            .is_some_and(|f| f.kind == crate::fluids::Kind::Water)
    }

    /// Реакция блока `s` в `p` на изменившегося соседа. `own` — это сам
    /// изменённый блок: опору он не проверяет (`setBlock` её не требует).
    pub(super) fn neighbour_reaction(
        &self,
        p: [i32; 3],
        s: u32,
        own: bool,
        at: &dyn Fn([i32; 3]) -> u32,
    ) -> Reaction {
        let pl = &self.survival.placement;
        let sup = &pl.support;
        let mut now = s;
        if !own && sup.picky(s) {
            let gone = match sup.faces_left(pl, s, p, at) {
                Some(Some(n)) => return Reaction::Put(n),
                Some(None) => true,
                None => !sup.holds(pl, s, p, at),
            };
            if gone {
                match sup.loss(pl, s) {
                    Loss::Later(n) => self.schedule(p, n),
                    Loss::Vanish => {
                        self.set_block(p, AIR);
                        return Reaction::Changed;
                    }
                    Loss::Break => {
                        if sup.vegetation(s) && self.plant_kept(p, s) {
                            return Reaction::Keep;
                        }
                        self.pop_unsupported(p, s);
                        return Reaction::Changed;
                    }
                }
            }
        }
        if let Some(n) = sup.reshape(pl, s, p, at) {
            now = n;
        }
        match sup.habit(s) {
            Habit::None | Habit::Snowy => {}
            Habit::Falls(delay) => {
                if sup.free(at(crate::redstone::step(p, 0))) {
                    self.schedule(p, u64::from(delay));
                }
            }
            Habit::Powder => {
                if self.powder_meets_water(p, at) && self.solidify(p, s) {
                    return Reaction::Changed;
                }
                if sup.free(at(crate::redstone::step(p, 0))) {
                    self.schedule(p, 2);
                }
            }
            Habit::Coral => {
                if !self.coral_wet(p, s) {
                    self.schedule(p, 60 + rand::random::<u64>() % 40);
                }
            }
            Habit::Path => {
                if self.path_covered(at(crate::redstone::step(p, 1))) {
                    self.schedule(p, 1);
                }
            }
            Habit::Dripleaf => {
                if pl.prop(now, "tilt").is_some_and(|t| t != "none")
                    && self.powered_at(p)
                    && let Some(n) = pl.with_prop(now, "tilt", "none")
                {
                    self.tilt_sound(p, "minecraft:block.big_dripleaf.tilt_up");
                    now = n;
                }
            }
            Habit::Sponge => {
                if self.absorb_water(p) {
                    return Reaction::Changed;
                }
            }
        }
        if now == s {
            Reaction::Keep
        } else {
            Reaction::Put(now)
        }
    }

    /// `VegetationBlock.updateShape` Paper: отменённый `BlockPhysicsEvent`
    /// оставляет растение без опоры.
    fn plant_kept(&self, p: [i32; 3], s: u32) -> bool {
        self.wants(Event::BlockPhysics)
            && self
                .sync_event(Event::BlockPhysics, || {
                    format!("{0}\n{0} {1}", xyz(p), self.state_string(s))
                })
                .is_some_and(|r| r.starts_with('1'))
    }

    /// Блок без опоры выпадает; знамя сохраняет узоры.
    fn pop_unsupported(&self, p: [i32; 3], s: u32) {
        if banners::banner_color(self.state_name(s)).is_some() {
            self.pop_banner(p);
        } else {
            self.pop_block(p, s);
        }
    }

    /// Отложенный тик блоков из таблиц опор; `true` — тик обработан.
    pub(super) fn support_tick(&self, p: [i32; 3], s: u32) -> bool {
        let pl = &self.survival.placement;
        let sup = &pl.support;
        if !sup.reacts(s) {
            return false;
        }
        let at = |q: [i32; 3]| self.block(q).unwrap_or(AIR);
        if sup.picky(s) && matches!(sup.loss(pl, s), Loss::Later(_)) && !sup.holds(pl, s, p, &at) {
            if sup.is_speleothem(s) && pl.prop(s, "vertical_direction") == Some("down") {
                self.drop_stalactite(p);
            } else {
                self.pop_unsupported(p, s);
                self.redstone_update(&crate::redstone::around(p));
            }
            return true;
        }
        match sup.habit(s) {
            Habit::Falls(_) | Habit::Powder => {
                if p[1] >= self.min_y() && sup.free(at(crate::redstone::step(p, 0))) {
                    self.drop_block(p, s, None);
                }
                true
            }
            Habit::Coral => {
                if !self.coral_wet(p, s) {
                    self.kill_coral(p, s);
                }
                true
            }
            Habit::Path => {
                if self.path_covered(at(crate::redstone::step(p, 1)))
                    && let Some(&dirt) = self.survival.block_defaults.get("minecraft:dirt")
                {
                    self.fade_block(p, dirt);
                }
                true
            }
            Habit::Dripleaf => {
                let tilt = pl.prop(s, "tilt").unwrap_or("none");
                let (next, sound) = if self.powered_at(p) {
                    ("none", "tilt_up")
                } else {
                    match tilt {
                        "unstable" => ("partial", "tilt_down"),
                        "partial" => ("full", "tilt_down"),
                        _ => ("none", "tilt_up"),
                    }
                };
                if tilt != "none" {
                    self.tilt_dripleaf(p, s, next, Some(sound), None);
                }
                true
            }
            _ => false,
        }
    }

    /// `ConcretePowderBlock.touchesLiquid`: вода сбоку или сверху.
    fn powder_meets_water(&self, p: [i32; 3], at: &dyn Fn([i32; 3]) -> u32) -> bool {
        (1..6).any(|d| {
            let n = at(crate::redstone::step(p, d));
            self.is_water(n)
                && !self
                    .survival
                    .placement
                    .sturdy(n, crate::placement::opposite(d))
        })
    }

    /// Твёрдый цемент для порошка `s`.
    pub(super) fn concrete_of(&self, s: u32) -> Option<u32> {
        let name = self.state_name(s).strip_suffix("_powder")?;
        self.survival.block_defaults.get(name).copied()
    }

    /// Порошок в `p` твердеет; `false` — плагин отменил `BlockFormEvent`.
    fn solidify(&self, p: [i32; 3], s: u32) -> bool {
        self.concrete_of(s).is_some_and(|n| self.form_block(p, n))
    }

    /// `scanForWater`: сам коралл заводнён или вода рядом.
    fn coral_wet(&self, p: [i32; 3], s: u32) -> bool {
        self.is_water(s)
            || (0..6).any(|d| {
                self.block(crate::redstone::step(p, d))
                    .is_none_or(|n| self.is_water(n))
            })
    }

    fn kill_coral(&self, p: [i32; 3], s: u32) {
        let pl = &self.survival.placement;
        let name = self.state_name(s).replace("minecraft:", "minecraft:dead_");
        let Some(&dead) = self.survival.block_defaults.get(&name) else {
            return;
        };
        let mut dead = pl.with_prop(dead, "waterlogged", "false").unwrap_or(dead);
        if let Some(f) = pl.prop(s, "facing") {
            dead = pl.with_prop(dead, "facing", f).unwrap_or(dead);
        }
        self.fade_block(p, dead);
    }

    /// `DirtPathBlock.canSurvive`: сверху твёрдый блок, кроме калитки.
    fn path_covered(&self, above: u32) -> bool {
        self.survival.placement.solid(above) && !self.state_name(above).ends_with("_fence_gate")
    }

    fn tilt_sound(&self, p: [i32; 3], sound: &str) {
        self.block_sound(None, sound, p, 1.0, 0.8 + rand::random::<f32>() * 0.4);
    }

    /// `BigDripleafBlock.setTiltAndScheduleTick`; `by` — токен сущности.
    pub(super) fn tilt_dripleaf(
        &self,
        p: [i32; 3],
        s: u32,
        tilt: &str,
        sound: Option<&str>,
        by: Option<&str>,
    ) {
        let pl = &self.survival.placement;
        let Some(n) = pl.with_prop(s, "tilt", tilt) else {
            return;
        };
        if let Some(by) = by
            && self.entity_cancelled(Event::EntityChangeBlock, || {
                format!("{by} {}\n{}", xyz(p), self.state_string(n))
            })
        {
            return;
        }
        if n != s {
            self.set_block(p, n);
            if tilt != "unstable" {
                let c = p.map(|v| f64::from(v) + 0.5);
                self.emit_vibration(c, "minecraft:block_change");
            }
        }
        if let Some(sound) = sound {
            self.tilt_sound(p, &format!("minecraft:block.big_dripleaf.{sound}"));
        }
        if let Some(delay) = tilt_delay(tilt) {
            self.reschedule(p, delay);
        }
    }

    /// `BigDripleafBlock.entityInside`: лист под стоящей сущностью
    /// начинает наклоняться. `y` — высота ног сущности `by`.
    pub(super) fn step_on_dripleaf(&self, p: [i32; 3], y: f64, by: &str) {
        let Some(s) = self.block(p) else { return };
        let pl = &self.survival.placement;
        if pl.support.habit(s) != Habit::Dripleaf
            || pl.prop(s, "tilt") != Some("none")
            || y <= f64::from(p[1]) + 0.6875
            || self.powered_at(p)
            || self.step_cancelled(by, p)
        {
            return;
        }
        self.tilt_dripleaf(p, s, "unstable", None, Some(by));
    }

    /// Наступили на блок: `PlayerInteractEvent` с `PHYSICAL` для игрока,
    /// `EntityInteractEvent` для остальных. `by` — токен сущности.
    pub(super) fn step_cancelled(&self, by: &str, p: [i32; 3]) -> bool {
        if let Some(id) = by.strip_prefix("P:") {
            return id.parse().is_ok_and(|uuid| {
                self.wants(Event::Interact)
                    && self
                        .sync_player_event(Event::Interact, uuid, || {
                            format!("PHYSICAL {} SELF HAND", xyz(p))
                        })
                        .is_some_and(|r| r == "c")
            });
        }
        self.wants(Event::EntityInteract)
            && self.entity_cancelled(Event::EntityInteract, || format!("{by} {}", xyz(p)))
    }

    /// Токены живых сущностей, чья коробка задевает `min..max`.
    pub(super) fn tokens_in(&self, min: [f64; 3], max: [f64; 3]) -> Vec<String> {
        let hits = |at: [f64; 3], w: f64, h: f64| {
            at[0] + w / 2.0 > min[0]
                && at[0] - w / 2.0 < max[0]
                && at[2] + w / 2.0 > min[2]
                && at[2] - w / 2.0 < max[2]
                && at[1] + h > min[1]
                && at[1] < max[1]
        };
        let dim = self.active_dim();
        let mut out: Vec<String> = self
            .hub
            .players
            .lock()
            .unwrap()
            .values()
            .filter(|p| p.dimension == dim && p.entry.game_mode != 3 && hits(p.pos, 0.6, 1.8))
            .map(|p| format!("P:{}", p.entry.uuid))
            .collect();
        out.extend(
            self.sim()
                .mobs
                .lock()
                .unwrap()
                .iter()
                .filter(|(_, e)| {
                    let (w, h) = e.mob.size();
                    e.mob.alive() && hits(e.mob.pos, w, h)
                })
                .map(|(&id, e)| entity_events::mob_token(id, e.mob.species)),
        );
        out
    }

    /// Высота ног сущности по токену.
    pub(super) fn token_feet(&self, by: &str) -> Option<f64> {
        if let Some(id) = by.strip_prefix("P:") {
            return self.player_at(id.parse().ok()?).map(|p| p.0[1]);
        }
        let id: i32 = by.split(':').nth(1)?.parse().ok()?;
        Some(self.sim().mobs.lock().unwrap().get(&id)?.mob.pos[1])
    }

    /// `FarmlandBlock.fallOn`: `PlayerInteractEvent` с `PHYSICAL`, затем
    /// `EntityChangeBlockEvent`; `true` — плагин сберёг грядку.
    pub(super) fn trample_cancelled(&self, uuid: Uuid, feet: [f64; 3]) -> bool {
        let p = [feet[0], feet[1] - 0.2, feet[2]].map(|v| v.floor() as i32);
        if !self
            .block(p)
            .is_some_and(|s| self.state_name(s) == "minecraft:farmland")
        {
            return false;
        }
        let by = format!("P:{uuid}");
        self.step_cancelled(&by, p)
            || self.wants(Event::EntityChangeBlock)
                && self.entity_cancelled(Event::EntityChangeBlock, || {
                    format!("{by} {}\nminecraft:dirt", xyz(p))
                })
    }

    /// Нажатие плиты или нити: хватит одной сущности, которой плагин не
    /// запретил (`BasePressurePlateBlock.checkPressed`). Без мобов и игроков
    /// (предмет, стрела) событие спрашивать не о ком.
    pub(super) fn press_allowed(&self, p: [i32; 3], min: [f64; 3], max: [f64; 3]) -> bool {
        if !self.wants(Event::Interact) && !self.wants(Event::EntityInteract) {
            return true;
        }
        let by = self.tokens_in(min, max);
        by.is_empty() || by.iter().any(|t| !self.step_cancelled(t, p))
    }

    /// `SpongeBlock.tryAbsorbWater`: обход в ширину на 6 блоков, не больше
    /// 64 клеток воды.
    fn absorb_water(&self, start: [i32; 3]) -> bool {
        let pl = &self.survival.placement;
        let Some(&wet) = self.survival.block_defaults.get("minecraft:wet_sponge") else {
            return false;
        };
        let mut seen: FastSet<[i32; 3]> = FastSet::default();
        seen.insert(start);
        let mut queue = std::collections::VecDeque::from([(start, 0)]);
        // (клетка, прежнее состояние, новое)
        let mut taken: Vec<([i32; 3], u32, u32)> = Vec::new();
        while let Some((p, depth)) = queue.pop_front() {
            if p != start {
                let Some(s) = self.block(p).filter(|s| self.is_water(*s)) else {
                    continue;
                };
                let next = pl.with_prop(s, "waterlogged", "false").or_else(|| {
                    matches!(
                        self.state_name(s),
                        "minecraft:water"
                            | "minecraft:bubble_column"
                            | "minecraft:kelp"
                            | "minecraft:kelp_plant"
                            | "minecraft:seagrass"
                            | "minecraft:tall_seagrass"
                    )
                    .then_some(AIR)
                });
                let Some(next) = next else { continue };
                taken.push((p, s, next));
                if taken.len() >= 64 {
                    break;
                }
            }
            if depth < 6 {
                for d in 0..6 {
                    let q = crate::redstone::step(p, d);
                    if seen.insert(q) {
                        queue.push_back((q, depth + 1));
                    }
                }
            }
        }
        if taken.is_empty()
            || self.world_cancelled(Event::SpongeAbsorb, || {
                let mut arg = xyz(start);
                for (p, _, n) in &taken {
                    arg.push_str(&format!("\n{} {}", xyz(*p), self.state_string(*n)));
                }
                arg
            })
        {
            return false;
        }
        for &(p, s, n) in &taken {
            // Водоросли выпадают, вода просто исчезает.
            if n == AIR
                && !matches!(
                    pl.name(s),
                    Some("minecraft:water" | "minecraft:bubble_column")
                )
            {
                let c = [p[0] as f64 + 0.5, p[1] as f64 + 0.25, p[2] as f64 + 0.5];
                for st in self.block_loot(s, None, None) {
                    let vel = items::pop_velocity(rand::random(), rand::random());
                    self.drop_item(c, vel, st, items::BLOCK_DELAY);
                }
            }
            self.set_block(p, n);
        }
        self.set_block(start, wet);
        self.block_sound(None, "minecraft:block.sponge.absorb", start, 1.0, 1.0);
        true
    }
}
