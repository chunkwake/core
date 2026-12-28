//! Скалк-крикун (`SculkShriekerBlock`, `SculkShriekerBlockEntity`) и счёт
//! предупреждений хранителя у игрока (`WardenSpawnTracker`).
//!
//! Кричит крикун только из-за игрока: тот наступил на него сам или верхом,
//! либо рядом сработал скалк-сенсор, который услышал игрока. Природный
//! (`can_summon=true`) при этом поднимает уровень предупреждения всем
//! игрокам вокруг, а через 90 тиков отвечает: тьмой, рыком хранителя вдали
//! или самим хранителем. Поставленный игроком только кричит.

use super::*;
use crate::mobs::Species;

/// `SculkShriekerBlockEntity.SHRIEKING_TICKS`.
const SHRIEK_TICKS: u64 = 90;
/// `LevelEvent.PARTICLES_SCULK_SHRIEK`: частицы и сам крик рисует клиент.
const EVENT_SHRIEK: i32 = 3007;
/// `Warden.applyDarknessAround` от крикуна.
const DARKNESS_RADIUS: f64 = 40.0;
/// `WardenSpawnTracker`: кому рядом засчитывается крик и где ищут хранителя.
const PLAYER_RADIUS: f64 = 16.0;
const WARDEN_REACH: f64 = 24.0;
const MAX_WARNING: i32 = 4;
const DECREASE_EVERY: i32 = 12_000;
const WARNING_COOLDOWN: i32 = 200;
/// `SpawnUtil.trySpawnMob` хранителя: попытки и разброс.
const SPAWN_ATTEMPTS: u32 = 20;
const SPAWN_XZ: i32 = 5;
const SPAWN_Y: i32 = 6;
/// `WardenAi.EMERGE_DURATION`.
const EMERGE_TICKS: u32 = 134;

/// `WardenSpawnTracker`: предупреждения одного игрока.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct WardenTracker {
    since: i32,
    level: i32,
    cooldown: i32,
}

#[own_unit]
impl WardenTracker {
    /// Поля в порядке `ticks_since_last_warning`, `warning_level`,
    /// `cooldown_ticks`.
    pub(super) fn load([since, level, cooldown]: [i32; 3]) -> Self {
        Self {
            since: since.max(0),
            level: level.max(0),
            cooldown: cooldown.max(0),
        }
    }

    pub(super) fn save(self) -> [i32; 3] {
        [self.since, self.level, self.cooldown]
    }

    fn set_level(&mut self, level: i32) {
        self.level = level.clamp(0, MAX_WARNING);
    }

    fn tick(&mut self) {
        if self.since >= DECREASE_EVERY {
            self.set_level(self.level - 1);
            self.since = 0;
        } else {
            self.since += 1;
        }
        self.cooldown = (self.cooldown - 1).max(0);
    }

    /// `tryWarn` без поиска по миру: самый предупреждённый задаёт уровень
    /// всем. `None` — кто-то ещё не остыл от прошлого крика.
    fn warn(group: &mut [Self]) -> Option<i32> {
        if group.iter().any(|t| t.cooldown > 0) {
            return None;
        }
        let mut top = *group.iter().max_by_key(|t| t.level)?;
        top.since = 0;
        top.cooldown = WARNING_COOLDOWN;
        top.set_level(top.level + 1);
        group.fill(top);
        Some(top.level)
    }
}

/// `SOUND_BY_LEVEL`: чем отвечает хранитель, который не вышел.
fn reply_sound(level: i32) -> Option<&'static str> {
    Some(match level {
        1 => "minecraft:entity.warden.nearby_close",
        2 => "minecraft:entity.warden.nearby_closer",
        3 => "minecraft:entity.warden.nearby_closest",
        4 => "minecraft:entity.warden.listening_angry",
        _ => return None,
    })
}

fn center(pos: [i32; 3]) -> [f64; 3] {
    pos.map(|v| f64::from(v) + 0.5)
}

#[own_unit]
impl PlayPlan {
    /// `SculkShriekerBlockEntity.tryGetPlayer`: игрок, из-за которого шум, —
    /// сам, верхом на источнике, хозяин снаряда или выбросивший предмет.
    pub(super) fn noise_player(&self, source: Option<u128>, owner: Option<u128>) -> Option<Uuid> {
        let who = owner.or(source)?;
        let uuid = Uuid::from_u128(who);
        if self.hub.players.lock().unwrap().contains_key(&uuid) {
            return Some(uuid);
        }
        let boat = self
            .sim()
            .boats
            .lock()
            .unwrap()
            .values()
            .find(|b| b.uuid == uuid)
            .map(|b| b.rider_uuids().first().copied());
        if let Some(driver) = boat {
            return driver;
        }
        let mount = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .values()
            .find(|e| e.mob.uuid == who)
            .map(|e| e.rider.map(|r| r.0));
        if let Some(rider) = mount {
            return rider;
        }
        None
    }

    /// `SculkShriekerBlockEntity.tryShriek`.
    pub(super) fn try_shriek(&self, pos: [i32; 3], player: Option<Uuid>) {
        let Some(player) = player else { return };
        let Some(state) = self.shrieker_at(pos) else {
            return;
        };
        let pl = &self.survival.placement;
        if pl.prop(state, "shrieking") == Some("true") {
            return;
        }
        let level = if self.shrieker_answers(state) {
            self.warn_of_warden(pos, player)
        } else {
            Some(0)
        };
        self.set_shrieker_warning(pos, level.unwrap_or(0));
        if level.is_none() {
            return;
        }
        if let Some(next) = pl.with_prop(state, "shrieking", "true") {
            self.set_block(pos, next);
        }
        self.schedule(pos, SHRIEK_TICKS);
        self.hub.send(
            None,
            play::level_event(self.ids.level_event, EVENT_SHRIEK, pos, 0, false),
        );
        self.emit_vibration_from(center(pos), "minecraft:shriek", player);
    }

    fn shrieker_at(&self, pos: [i32; 3]) -> Option<u32> {
        self.block(pos)
            .filter(|&s| crate::redstone::is_sculk_shrieker(self.state_name(s)))
    }

    /// `SculkShriekerBlockEntity.canRespond`.
    fn shrieker_answers(&self, state: u32) -> bool {
        self.survival.placement.prop(state, "can_summon") == Some("true")
            && self.difficulty() != survival::Difficulty::Peaceful
            && self.vars.flag("spawn_wardens")
    }

    /// `WardenSpawnTracker.tryWarn`: новый уровень предупреждения.
    fn warn_of_warden(&self, pos: [i32; 3], player: Uuid) -> Option<i32> {
        let at = center(pos);
        let near_warden = self.sim().mobs.lock().unwrap().values().any(|e| {
            let (width, height) = e.mob.size();
            let p = e.mob.pos;
            e.mob.species == Species::Warden
                && (p[0] - at[0]).abs() < WARDEN_REACH + width / 2.0
                && (p[2] - at[2]).abs() < WARDEN_REACH + width / 2.0
                && p[1] < at[1] + WARDEN_REACH
                && p[1] + height > at[1] - WARDEN_REACH
        });
        if near_warden {
            return None;
        }
        let mut group = self.players_near(at, PLAYER_RADIUS, |l| l.game_mode != 3);
        if !group.contains(&player) {
            group.push(player);
        }
        let mut all = self.warden_trackers.lock().unwrap();
        let mut trackers: Vec<WardenTracker> = group
            .iter()
            .map(|uuid| all.get(uuid).copied().unwrap_or_default())
            .collect();
        let level = WardenTracker::warn(&mut trackers)?;
        all.extend(group.into_iter().zip(trackers));
        Some(level)
    }

    /// Живые игроки этого измерения ближе `radius`, прошедшие отбор.
    fn players_near(&self, at: [f64; 3], radius: f64, keep: impl Fn(&Live) -> bool) -> Vec<Uuid> {
        let dim = self.active_dim();
        let live = self.live.lock().unwrap();
        self.hub
            .players
            .lock()
            .unwrap()
            .values()
            .filter(|p| p.dimension == dim && crate::mobs::dist2(p.pos, at) < radius * radius)
            .map(|p| p.entry.uuid)
            .filter(|uuid| live.get(uuid).is_some_and(|l| l.health > 0.0 && keep(l)))
            .collect()
    }

    /// `SculkShriekerBlock.tick`: крик кончился, крикун отвечает.
    pub(super) fn shrieker_tick(&self, pos: [i32; 3], state: u32) {
        let pl = &self.survival.placement;
        if pl.prop(state, "shrieking") != Some("true") {
            return;
        }
        if let Some(next) = pl.with_prop(state, "shrieking", "false") {
            self.set_block(pos, next);
        }
        self.shrieker_respond(pos, state, self.shrieker_warning(pos));
    }

    /// `preRemoveSideEffects`: сломанный посреди крика отвечает, не дожидаясь
    /// его конца. Блок правят и под замками сущностей, а ответ их берёт сам,
    /// поэтому он ждёт [`Self::tick_shriekers`].
    pub(super) fn shrieker_removed(&self, pos: [i32; 3], old: u32) {
        let level = self.shrieker_warning(pos);
        self.sim().shriekers.lock().unwrap().remove(&pos);
        if level > 0 && self.survival.placement.prop(old, "shrieking") == Some("true") {
            let mut replies = self.sim().shriek_replies.lock().unwrap();
            replies.push((pos, old, level));
        }
    }

    /// `SculkShriekerBlockEntity.tryRespond`.
    fn shrieker_respond(&self, pos: [i32; 3], state: u32, level: i32) {
        if level <= 0 || !self.shrieker_answers(state) {
            return;
        }
        if (level < MAX_WARNING || !self.summon_warden(pos))
            && let Some(sound) = reply_sound(level)
        {
            let at = pos.map(|v| f64::from(v + rand::random::<i32>().rem_euclid(21) - 10));
            self.play_sound(None, sound, crate::sounds::HOSTILE, at, 5.0, 1.0);
        }
        let around = self.players_near(center(pos), DARKNESS_RADIUS, |l| {
            matches!(l.game_mode, 0 | 2)
        });
        self.darken(around);
    }

    /// `Warden.applyDarknessAround`: тьма тем, у кого её нет или она вот-вот
    /// кончится (`displayEffectLimit` = 200).
    pub(super) fn darken(&self, players: Vec<Uuid>) {
        let Some(&id) = self.survival.effects.get("minecraft:darkness") else {
            return;
        };
        let targets: Vec<Uuid> = {
            let live = self.live.lock().unwrap();
            players
                .into_iter()
                .filter(|uuid| {
                    live.get(uuid).is_some_and(|l| {
                        matches!(l.game_mode, 0 | 2)
                            && !l.effects.iter().any(|e| e.id == id && e.duration > 199)
                    })
                })
                .collect()
        };
        for uuid in targets {
            let mut effect = survival::Effect::plain(id, 0, 260);
            effect.particles = false;
            effect.show_icon = false;
            self.push_control(
                uuid,
                Control::Effect {
                    effect,
                    force: false,
                    command: false,
                },
            );
        }
    }

    /// `SpawnUtil.trySpawnMob(WARDEN, TRIGGERED, …, ON_TOP_OF_COLLIDER)`.
    fn summon_warden(&self, pos: [i32; 3]) -> bool {
        let near = |range: i32| rand::random::<i32>().rem_euclid(2 * range + 1) - range;
        for _ in 0..SPAWN_ATTEMPTS {
            let (dx, dz) = (near(SPAWN_XZ), near(SPAWN_XZ));
            let Some(feet) = self.collider_top([pos[0] + dx, pos[1] + SPAWN_Y, pos[2] + dz]) else {
                continue;
            };
            if !self.warden_fits(feet) {
                continue;
            }
            let spawned =
                self.spawn_mob_with(Species::Warden, feet, 0.0, false, Some("TRIGGERED"), |m| {
                    m.pose = crate::mobs::POSE_EMERGING;
                    m.warden_emerge = EMERGE_TICKS;
                });
            if spawned.is_some() {
                // `Warden.finalizeSpawn` и начало `Emerging`.
                for sound in ["agitated", "emerge"] {
                    let sound = format!("minecraft:entity.warden.{sound}");
                    self.play_sound(None, &sound, crate::sounds::HOSTILE, feet, 5.0, 1.0);
                }
                return true;
            }
        }
        false
    }

    /// `SpawnUtil.moveToPossibleSpawnPosition`: ноги на первом сверху блоке с
    /// целой верхней гранью и пустой клеткой над ним.
    fn collider_top(&self, start: [i32; 3]) -> Option<[f64; 3]> {
        let shape = |c: [i32; 3]| self.shape_at(self.block(c), c);
        let mut above = start;
        for _ in 0..=2 * SPAWN_Y {
            let below = [above[0], above[1] - 1, above[2]];
            if shape(above).is_empty() && crate::mobs::sturdy_top(shape(below)) {
                let at = above.map(f64::from);
                return Some([at[0] + 0.5, at[1], at[2] + 0.5]);
            }
            above = below;
        }
        None
    }

    /// `Warden.checkSpawnObstruction`: место свободно, сухо и внутри границы.
    fn warden_fits(&self, feet: [f64; 3]) -> bool {
        let (width, height) = Species::Warden.size();
        let half = width / 2.0;
        let lo = [feet[0] - half, feet[1], feet[2] - half].map(|v| v.floor() as i32);
        let hi =
            [feet[0] + half, feet[1] + height, feet[2] + half].map(|v| (v - 1.0e-5).floor() as i32);
        let wet = (lo[0]..=hi[0]).any(|x| {
            (lo[1]..=hi[1]).any(|y| {
                (lo[2]..=hi[2]).any(|z| {
                    self.block([x, y, z]).is_some_and(|s| {
                        crate::fluids::state_fluid(&self.survival.placement, s).is_some()
                    })
                })
            })
        });
        let now = self.game_time.load(Ordering::Relaxed);
        !wet && crate::mobs::box_free(feet, width, height, &|c| self.shape_at(self.block(c), c))
            && self
                .border_at(now)
                .contains_box(now, [lo[0], lo[2]], [hi[0], hi[2]])
    }

    /// `SculkShrieker.getWarningLevel`.
    pub(super) fn shrieker_warning(&self, pos: [i32; 3]) -> i32 {
        if let Some(&level) = self.sim().shriekers.lock().unwrap().get(&pos) {
            return level;
        }
        self.block_entity(pos)
            .and_then(|be| be.nbt.get("warning_level")?.as_i64())
            .map_or(0, |level| level as i32)
    }

    /// `SculkShrieker.setWarningLevel`: уровень хранит и блок-сущность.
    pub(super) fn set_shrieker_warning(&self, pos: [i32; 3], level: i32) {
        self.sim().shriekers.lock().unwrap().insert(pos, level);
        if let Some(mut be) = self.block_entity(pos)
            && be.nbt.get("warning_level").and_then(Tag::as_i64) != Some(level.into())
        {
            be.nbt.insert("warning_level".into(), Tag::Int(level));
            self.put_block_entity(pos, Some(be));
        }
    }

    /// Ответы сломанных крикунов и `WardenSpawnTracker.tick` игроков измерения.
    pub(super) fn tick_shriekers(&self) {
        let replies = std::mem::take(&mut *self.sim().shriek_replies.lock().unwrap());
        for (pos, state, level) in replies {
            self.shrieker_respond(pos, state, level);
        }
        let dim = self.active_dim();
        let here: Vec<Uuid> = {
            let players = self.hub.players.lock().unwrap();
            let here = players.values().filter(|p| p.dimension == dim);
            here.map(|p| p.entry.uuid).collect()
        };
        if here.is_empty() {
            return;
        }
        let mut trackers = self.warden_trackers.lock().unwrap();
        for uuid in here {
            trackers.entry(uuid).or_default().tick();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(level: i32) -> WardenTracker {
        WardenTracker::load([500, level, 0])
    }

    #[test]
    fn the_most_warned_player_sets_the_level_for_everyone() {
        let mut group = [at(0), at(2), at(1)];
        assert_eq!(WardenTracker::warn(&mut group), Some(3));
        assert_eq!(group, [WardenTracker::load([0, 3, 200]); 3]);
    }

    #[test]
    fn nobody_is_warned_while_someone_cools_down() {
        let mut group = [at(0), WardenTracker::load([0, 1, 1])];
        let before = group;
        assert_eq!(WardenTracker::warn(&mut group), None);
        assert_eq!(group, before);
        group[1].tick();
        assert_eq!(WardenTracker::warn(&mut group), Some(2));
    }

    #[test]
    fn the_level_stops_at_four_and_falls_every_ten_minutes() {
        let mut one = [at(4)];
        assert_eq!(WardenTracker::warn(&mut one), Some(4));
        for _ in 0..12_000 {
            one[0].tick();
        }
        assert_eq!(one[0].save(), [12_000, 4, 0]);
        one[0].tick();
        assert_eq!(one[0].save(), [0, 3, 0]);
    }

    #[test]
    fn each_level_has_its_own_reply() {
        let level = |n| reply_sound(n).map(|s| s.rsplit('.').next().unwrap());
        assert_eq!(level(0), None);
        assert_eq!(level(1), Some("nearby_close"));
        assert_eq!(level(3), Some("nearby_closest"));
        assert_eq!(level(4), Some("listening_angry"));
    }
}
