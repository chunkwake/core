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
    /// `sides` — с каких сторон пришла перемена.
    pub(super) fn neighbour_reaction(
        &self,
        p: [i32; 3],
        s: u32,
        own: bool,
        sides: u8,
        at: &dyn Fn([i32; 3]) -> u32,
    ) -> Reaction {
        let pl = &self.survival.placement;
        let sup = &pl.support;
        let mut now = s;
        // Только что поставленный блок ваниль проверяет со всех сторон.
        let sides = if own || sup.minds_signal(s) {
            crate::support::ALL_SIDES
        } else {
            sides
        };
        if own && let Some(Some(n)) = sup.faces_left(pl, s, p, sides, at) {
            return Reaction::Put(n);
        }
        if sup.picky(s) && (!own || sup.drops_when_placed(pl, s)) {
            let gone = match sup.faces_left(pl, s, p, sides, at) {
                Some(Some(n)) => return Reaction::Put(n),
                Some(None) => true,
                None => sup.broken(pl, s, p, sides, at),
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
            now = self.fresh_vine_tip(s, n);
        }
        match sup.habit(s) {
            Habit::None
            | Habit::Snowy
            | Habit::Stairs
            | Habit::Gate
            | Habit::Chest
            | Habit::Fire
            | Habit::Portal
            | Habit::Rail => {}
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
                if self.absorb_water(p, own) {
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

    /// `GrowingPlantBodyBlock.updateShape`: стебель без верхушки сам становится
    /// ею, со случайным возрастом (`getStateForPlacement`).
    fn fresh_vine_tip(&self, old: u32, new: u32) -> u32 {
        if !self.state_name(old).ends_with("_plant") || self.state_name(new).ends_with("_plant") {
            return new;
        }
        let age = (rand::random::<u32>() % 25).to_string();
        self.survival
            .placement
            .with_prop(new, "age", &age)
            .unwrap_or(new)
    }

    /// `NetherPortalBlock.updateShape`: портал гаснет, когда сосед в его
    /// плоскости (`changed`) перестал быть порталом, а форма уже не цельная.
    pub(super) fn portal_reaction(
        &self,
        p: [i32; 3],
        s: u32,
        changed: &dyn Fn([i32; 3]) -> bool,
    ) -> Reaction {
        let pl = &self.survival.placement;
        let along_x = pl.prop(s, "axis") == Some("x");
        let sides = if along_x { [4, 5] } else { [2, 3] };
        let broken = [0, 1].into_iter().chain(sides).any(|d| {
            let q = crate::redstone::step(p, d);
            changed(q) && self.block(q).is_some_and(|n| !pl.support.is_portal(n))
        });
        if !broken || self.portal_complete(p, along_x) {
            return Reaction::Keep;
        }
        self.pop_block(p, s);
        Reaction::Changed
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
                self.wake_near(p);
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
        // `canEntityTilt`: только стоящий на листе.
        let flying = by
            .split(':')
            .nth(1)
            .and_then(|id| id.parse::<i32>().ok())
            .is_some_and(|id| {
                let mobs = self.sim().mobs.lock().unwrap();
                mobs.get(&id).is_some_and(|e| !e.mob.on_ground)
            });
        if flying
            || pl.support.habit(s) != Habit::Dripleaf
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

    /// Вода в шести шагах от `start` обходом в ширину, не больше `limit`
    /// клеток; `gone` уже осушены. Клетка, прежнее состояние и новое.
    fn reach_water(
        &self,
        start: [i32; 3],
        gone: &[[i32; 3]],
        limit: usize,
    ) -> Vec<([i32; 3], u32, u32)> {
        let pl = &self.survival.placement;
        // `BlockPos.breadthFirstTraversal`: клетка считается посещённой, когда
        // до неё дошла очередь, губка входит в предел 65.
        let mut seen: FastSet<[i32; 3]> = gone.iter().copied().collect();
        let mut queue = std::collections::VecDeque::from([(start, 0)]);
        let mut taken = Vec::new();
        while let Some((p, depth)) = queue.pop_front() {
            if !seen.insert(p) {
                continue;
            }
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
                if taken.len() >= limit {
                    break;
                }
            }
            if depth < 6 {
                for d in 0..6 {
                    queue.push_back((crate::redstone::step(p, d), depth + 1));
                }
            }
        }
        taken
    }

    /// `SpongeBlock.tryAbsorbWater`: обход в ширину на 6 блоков, не больше
    /// 64 клеток воды. У поставленной губки (`placed`) первая убранная вода
    /// будит саму губку: внутри обхода проходит второй, полный, без этой
    /// клетки, а затем первый идёт дальше.
    fn absorb_water(&self, start: [i32; 3], placed: bool) -> bool {
        let pl = &self.survival.placement;
        let Some(&wet) = self.survival.block_defaults.get("minecraft:wet_sponge") else {
            return false;
        };
        let mut taken = self.reach_water(start, &[], 64);
        if placed && let Some(&first) = taken.first() {
            let inner = self.reach_water(start, &[first.0], 64);
            let gone: Vec<[i32; 3]> = inner.iter().map(|t| t.0).collect();
            taken = self.reach_water(start, &gone, 64);
            taken.extend(inner);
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
                for st in self.block_loot(s, None, None) {
                    self.pop_resource(p, st);
                }
            }
            self.set_block(p, n);
        }
        self.set_block(start, wet);
        self.block_sound(None, "minecraft:block.sponge.absorb", start, 1.0, 1.0);
        true
    }

    /// Вода над песком душ или магмой ждёт столба пузырей, сам столб —
    /// перепроверки (`LiquidBlock.onPlace`, `BubbleColumnBlock.updateShape`).
    /// `changed` — сторона изменившегося соседа, 6 — сам блок.
    pub(super) fn wake_bubbles(&self, n: [i32; 3], s: u32, changed: usize) {
        let name = self.state_name(s);
        let below = self.block(crate::redstone::step(n, 0)).unwrap_or(AIR);
        if name == "minecraft:water" {
            if bubble_drag(self.state_name(below)).is_some() && self.bubbles_fit(s) {
                self.schedule(n, 20);
            }
        } else if name == "minecraft:bubble_column" && changed != 6 {
            let low = self.state_name(below);
            let above = || self.block(crate::redstone::step(n, 1)).unwrap_or(AIR);
            if changed == 0
                || low != name && bubble_drag(low).is_none()
                || changed == 1 && self.state_name(above()) != name && self.bubbles_fit(above())
            {
                self.schedule(n, 5);
            }
        }
    }

    /// `BubbleColumnBlock.canOccupy`.
    fn bubbles_fit(&self, s: u32) -> bool {
        let name = self.state_name(s);
        name == "minecraft:bubble_column"
            || name == "minecraft:water" && self.survival.placement.prop(s, "level") == Some("0")
    }

    /// `BubbleColumnBlock.updateColumn`: столб по блоку снизу.
    pub(super) fn bubble_tick(&self, p: [i32; 3], s: u32) {
        let pl = &self.survival.placement;
        if !self.bubbles_fit(s) {
            return;
        }
        let below = self.block(crate::redstone::step(p, 0)).unwrap_or(AIR);
        let low = self.state_name(below);
        let default = |name: &str| self.survival.block_defaults.get(name).copied();
        let next = if low == "minecraft:bubble_column" {
            Some(below)
        } else if let Some(drag) = bubble_drag(low) {
            default("minecraft:bubble_column")
                .and_then(|c| pl.with_prop(c, "drag", if drag { "true" } else { "false" }))
        } else if self.state_name(s) == "minecraft:bubble_column" {
            default("minecraft:water")
        } else {
            None
        };
        let Some(next) = next else { return };
        self.set_block(p, next);
        let mut q = crate::redstone::step(p, 1);
        while self
            .block(q)
            .is_some_and(|s| s != next && self.bubbles_fit(s))
        {
            self.set_block(q, next);
            q = crate::redstone::step(q, 1);
        }
    }
}

/// `#enables_bubble_column_*`: тянет ли столб над блоком вниз.
fn bubble_drag(name: &str) -> Option<bool> {
    match name {
        "minecraft:soul_sand" => Some(false),
        "minecraft:magma_block" => Some(true),
        _ => None,
    }
}
