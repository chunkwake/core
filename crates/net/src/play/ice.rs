//! Лёд с трещинами: инеистый (`FrostedIceBlock`) тает на свету, хрупкий
//! (`BrittleIceBlock`) ломается под ногами.

use super::*;
use chunkwake_units::own_unit;

/// `BrittleIceBlock.getTickDelay`: столько тиков блок не трескается снова.
const BRITTLE_REST: u64 = 24;

/// Кто стоит на льду: права у игрока и моба проверяются по-разному.
#[derive(Clone, Copy)]
pub(super) enum Stepper {
    Player(Uuid),
    Mob,
}

#[own_unit]
impl PlayPlan {
    /// `BrittleIceBlock.stepOn`: трещина под живой сущностью не чаще раза в
    /// 24 тика; четвёртая ломает блок и трогает соседей.
    pub(super) fn step_brittle(&self, pos: [i32; 3], by: Stepper) {
        let Some(state) = self.brittle_at(pos) else {
            return;
        };
        let allowed = match by {
            Stepper::Player(uuid) => !self.spawn_blocked(uuid, pos),
            Stepper::Mob => self.rule_flag("mob_griefing"),
        };
        if !allowed || self.sim().redstone_ticks.lock().unwrap().contains(pos) {
            return;
        }
        if self.crack_brittle(pos, state) {
            for near in (0..6).map(|d| crate::redstone::step(pos, d)) {
                if let Some(state) = self.brittle_at(near)
                    && !self.crack_brittle(near, state)
                {
                    self.schedule(near, BRITTLE_REST);
                }
            }
        }
        self.schedule(pos, BRITTLE_REST);
    }

    fn brittle_at(&self, pos: [i32; 3]) -> Option<u32> {
        self.block(pos)
            .filter(|&s| self.state_name(s) == "minecraft:brittle_ice")
    }

    /// `slightlyMelt` хрупкого льда: `true` — блок сломан.
    fn crack_brittle(&self, pos: [i32; 3], state: u32) -> bool {
        let pl = &self.survival.placement;
        let next = match pl.prop(state, "age") {
            Some("0") => "1",
            Some("1") => "2",
            Some("2") => "3",
            _ => {
                self.shatter(pos, state);
                return true;
            }
        };
        let Some(cracked) = pl.with_prop(state, "age", next) else {
            return false;
        };
        self.set_block(pos, cracked);
        self.block_sound(None, "minecraft:block.brittle_ice.crack", pos, 1.0, 1.0);
        // `playCrackingIceParticle`: крошка летит только с целого блока.
        if next == "1" {
            self.hub.send(
                None,
                play::level_event(self.ids.level_event, 2014, pos, state as i32, false),
            );
        }
        self.emit_vibration(pos.map(|c| f64::from(c) + 0.5), "minecraft:block_change");
        false
    }

    fn frosted_around(&self, pos: [i32; 3]) -> Vec<[i32; 3]> {
        (0..6)
            .map(|d| crate::redstone::step(pos, d))
            .filter(|&p| {
                self.block(p)
                    .is_some_and(|s| self.state_name(s) == "minecraft:frosted_ice")
            })
            .collect()
    }

    /// `FrostedIceBlock.tick`: тает на свету от краёв к середине.
    pub(super) fn frosted_ice_tick(&self, pos: [i32; 3], state: u32) {
        let delay = || rand::Rng::gen_range(&mut rand::thread_rng(), 20..=40);
        let age = |s: u32| {
            self.survival
                .placement
                .prop(s, "age")
                .and_then(|a| a.parse::<i32>().ok())
                .unwrap_or(0)
        };
        if rand::random::<u32>().is_multiple_of(3) || self.frosted_around(pos).len() < 4 {
            let light = if self.active_dim() == Dimension::End {
                self.with_world(|w| w.block_light_at(pos).map(i32::from))
            } else {
                self.raw_brightness_at(pos)
            };
            if light.unwrap_or(0) > 11 - age(state) - 1 && self.slightly_melt(pos, state) {
                for near in self.frosted_around(pos) {
                    let Some(s) = self.block(near) else { continue };
                    if !self.slightly_melt(near, s) {
                        self.schedule(near, delay());
                    }
                }
                return;
            }
        }
        self.schedule(pos, delay());
    }

    /// `slightlyMelt`: на стадию старше; `true` — растаял совсем.
    fn slightly_melt(&self, pos: [i32; 3], state: u32) -> bool {
        let pl = &self.survival.placement;
        let next = match pl.prop(state, "age") {
            Some("0") => "1",
            Some("1") => "2",
            Some("2") => "3",
            _ => {
                self.melt(pos);
                return true;
            }
        };
        if let Some(next) = pl.with_prop(state, "age", next) {
            self.set_with_event(Event::BlockFade, pos, next, String::new);
        }
        false
    }

    /// `IceBlock.melt`: вода, а в Незере — пусто. Соседний инеистый лёд, у
    /// которого осталось меньше двух соседей, тает следом (`neighborChanged`).
    fn melt(&self, pos: [i32; 3]) {
        let water = self.survival.block_defaults.get("minecraft:water").copied();
        let to = match water {
            Some(w) if self.active_dim() != Dimension::Nether => w,
            _ => AIR,
        };
        let mut queue = vec![pos];
        while let Some(pos) = queue.pop() {
            if !self
                .block(pos)
                .is_some_and(|s| self.state_name(s) == "minecraft:frosted_ice")
                || !self.fade_block(pos, to)
            {
                continue;
            }
            for near in self.frosted_around(pos) {
                if self.frosted_around(near).len() < 2 {
                    queue.push(near);
                }
            }
        }
    }

    /// `IceBlock.playerDestroy`: сломанный без шёлка лёд над опорой или
    /// жидкостью оставляет воду.
    pub(super) fn ice_broken(&self, pos: [i32; 3], old: u32, held: Slot) {
        if !matches!(
            self.state_name(old),
            "minecraft:ice" | "minecraft:frosted_ice"
        ) || self.active_dim() == Dimension::Nether
            || held.is_some_and(|s| {
                chunkwake_protocol::components::stack_level(s.extra, "minecraft:silk_touch") > 0
            })
        {
            return;
        }
        let below = [pos[0], pos[1] - 1, pos[2]];
        let holds = self.block(below).is_some_and(|s| {
            chunkwake_world::has_flag(s, chunkwake_world::flags::SOLID)
                || matches!(self.state_name(s), "minecraft:water" | "minecraft:lava")
        });
        if holds && let Some(&water) = self.survival.block_defaults.get("minecraft:water") {
            self.set_block(pos, water);
            self.wake_near(pos);
        }
    }
}
