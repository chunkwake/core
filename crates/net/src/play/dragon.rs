//! Дракон Края: дыхание (`dragon_breath`) и лечение кристаллами.
//!
//! Дыхание — настоящее `AreaEffectCloud` (радиус 5, 200 тиков, частица
//! `minecraft:dragon_breath`, эффект `instant_damage`), из которого флакон
//! набирает `minecraft:dragon_breath`. Ближайший кристалл Края в 32 блоках
//! лечит дракона на 1 HP раз в 10 тиков.

use super::*;
use crate::mobs::dist2;

const HEAL_RANGE: f64 = 32.0;
const HEAL_TICKS: u32 = 10;
const HEAL_AMOUNT: f32 = 1.0;

/// Ближайший кристалл, чья коробка задевает `getBoundingBox().inflate(32)`.
fn nearest_crystal(dragon: [f64; 3], crystals: &[(i32, [f64; 3])]) -> Option<i32> {
    // Дракон 16×8, кристалл 2×2.
    let near = |c: &[f64; 3]| {
        (c[0] - dragon[0]).abs() < 8.0 + HEAL_RANGE + 1.0
            && (c[2] - dragon[2]).abs() < 8.0 + HEAL_RANGE + 1.0
            && c[1] + 2.0 > dragon[1] - HEAL_RANGE
            && c[1] < dragon[1] + 8.0 + HEAL_RANGE
    };
    crystals
        .iter()
        .filter(|(_, at)| near(at))
        .min_by(|a, b| dist2(a.1, dragon).total_cmp(&dist2(b.1, dragon)))
        .map(|c| c.0)
}

/// Дракон на лету: чем он задевает окружающих (`EnderDragon.aiStep`).
pub(super) struct Sweep {
    pub(super) pos: [f64; 3],
    pub(super) calm: bool,
    uuid: u128,
    sits: bool,
    parts: [crate::mobs::DragonPart; 8],
}

type Box3 = ([f64; 3], [f64; 3]);

/// Кого может задеть дракон: UUID, место, размер, игрок ли.
type Swept = (Uuid, [f64; 3], (f64, f64), bool);

#[own_unit]
impl Sweep {
    pub(super) fn of(m: &crate::mobs::Mob, calm: bool) -> Self {
        Self {
            pos: m.pos,
            calm,
            uuid: m.uuid,
            sits: crate::mobs::dragon_sits(m.dragon_phase),
            parts: crate::mobs::dragon_parts(m),
        }
    }

    /// Голова, шея и туловище: ими дракон ломает блоки.
    pub(super) fn walls(&self) -> [Box3; 3] {
        [
            crate::mobs::DRAGON_HEAD,
            crate::mobs::DRAGON_NECK,
            crate::mobs::DRAGON_BODY,
        ]
        .map(|i| self.parts[i].grown(0.0, 0.0))
    }

    /// Крылья: 4 блока вбок, 2 вверх и всё это на 2 блока ниже.
    fn wings(&self) -> [Box3; 2] {
        crate::mobs::DRAGON_WINGS.map(|i| {
            let (mut lo, mut hi) = self.parts[i].grown(4.0, 2.0);
            lo[1] -= 2.0;
            hi[1] -= 2.0;
            (lo, hi)
        })
    }

    fn jaws(&self) -> [Box3; 2] {
        [crate::mobs::DRAGON_HEAD, crate::mobs::DRAGON_NECK].map(|i| self.parts[i].grown(1.0, 1.0))
    }

    /// `EnderDragon.knockBack`: толчок от середины туловища.
    fn gust(&self, at: [f64; 3]) -> [f64; 3] {
        let body = self.parts[crate::mobs::DRAGON_BODY].pos;
        let (dx, dz) = (at[0] - body[0], at[2] - body[2]);
        let d = (dx * dx + dz * dz).max(0.1);
        [dx / d * 4.0, f64::from(0.2f32), dz / d * 4.0]
    }
}

fn touches((lo, hi): &Box3, at: [f64; 3], (width, height): (f64, f64)) -> bool {
    let half = width / 2.0;
    at[0] + half > lo[0]
        && at[0] - half < hi[0]
        && at[2] + half > lo[2]
        && at[2] - half < hi[2]
        && at[1] + height > lo[1]
        && at[1] < hi[1]
}

/// Опыт за тик смерти: по 8 % каждые 5 тиков после 150-го и 20 % в конце.
fn throes_xp(time: i32, total: i32) -> i32 {
    let share = |k: f32| (total as f32 * k).floor() as i32;
    let mut xp = 0;
    if time > 150 && time % 5 == 0 {
        xp += share(0.08);
    }
    if time >= 200 {
        xp += share(0.2);
    }
    xp
}

#[own_unit]
impl PlayPlan {
    /// Номер для нового моба: у дракона ещё восемь следом — его части,
    /// клиент бьёт по ним (`EnderDragon.recreateFromPacket`).
    pub(super) fn new_mob_id(&self, species: crate::mobs::Species) -> i32 {
        let taken = if species == crate::mobs::Species::EnderDragon {
            crate::mobs::DRAGON_IDS
        } else {
            1
        };
        self.next_entity_id.fetch_add(taken, Ordering::Relaxed)
    }

    /// Дракон и номер части, которой принадлежит `id`.
    pub(super) fn dragon_part(&self, id: i32) -> Option<(i32, usize)> {
        let mobs = self.sim().mobs.lock().unwrap();
        if mobs.contains_key(&id) {
            return None;
        }
        (1..crate::mobs::DRAGON_IDS).find_map(|n| {
            let whole = id.checked_sub(n)?;
            let e = mobs.get(&whole)?;
            (e.mob.species == crate::mobs::Species::EnderDragon).then_some((whole, n as usize - 1))
        })
    }

    /// По кому пришёлся удар клиента; у дракона запоминает, в голову ли.
    pub(super) fn struck_entity(&self, id: i32) -> i32 {
        let Some((whole, part)) = self.dragon_part(id) else {
            return id;
        };
        if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&whole) {
            e.mob.dragon_head_hit = part <= crate::mobs::DRAGON_NECK;
        }
        whole
    }

    /// Заменяет отметки драконов отметками их частей; головы и шеи — в
    /// начале списка, их число и возвращается.
    pub(super) fn mark_dragon_parts(&self, marks: &mut Vec<villagers::Mark>) -> usize {
        let mut parts: Vec<(usize, villagers::Mark)> = Vec::new();
        for (&id, e) in self.sim().mobs.lock().unwrap().iter() {
            let m = &e.mob;
            if m.species == crate::mobs::Species::EnderDragon && m.alive() {
                let all = crate::mobs::dragon_parts(m).into_iter().enumerate();
                parts.extend(all.map(|(i, p)| (i, (m.uuid, p.pos, p.size, id))));
            }
        }
        if parts.is_empty() {
            return 0;
        }
        marks.retain(|m| !parts.iter().any(|p| p.1.3 == m.3));
        parts.sort_by_key(|p| p.0);
        let heads = parts
            .iter()
            .filter(|p| p.0 <= crate::mobs::DRAGON_NECK)
            .count();
        marks.splice(0..0, parts.into_iter().map(|p| p.1));
        heads
    }

    /// `EnderDragon.onCrystalDestroyed`: на кого злиться за кристалл — тот,
    /// кто его разбил, иначе ближайший игрок в 64 блоках.
    pub(super) fn crystal_vandal(&self, at: [f64; 3], by: Option<u128>) -> Option<u128> {
        let dim = self.active_dim();
        let players = self.hub.players.lock().unwrap();
        by.filter(|u| players.contains_key(&Uuid::from_u128(*u)))
            .or_else(|| {
                players
                    .iter()
                    .filter(|(_, p)| p.dimension == dim && dist2(p.pos, at) <= 64.0 * 64.0)
                    .min_by(|a, b| dist2(a.1.pos, at).total_cmp(&dist2(b.1.pos, at)))
                    .map(|(u, _)| u.as_u128())
            })
    }

    /// `EnderDragon.knockBack` и `hurt`: крылья отбрасывают и бьют на 5,
    /// голова и шея кусают на 10.
    pub(super) fn dragon_sweep(&self, sweep: &Sweep) {
        use crate::mobs::Species;
        let (wings, jaws) = (sweep.wings(), sweep.jaws());
        let dim = self.active_dim();
        let mut hits: Vec<Swept> = {
            let live = self.live.lock().unwrap();
            let players = self.hub.players.lock().unwrap();
            players
                .iter()
                .filter(|(u, p)| {
                    p.dimension == dim && live.get(u).is_some_and(|l| matches!(l.game_mode, 0 | 2))
                })
                .map(|(u, p)| (*u, p.pos, crate::mobs::PLAYER_SIZE, true))
                .collect()
        };
        let body = |u: u128, pos, size| (Uuid::from_u128(u), pos, size, false);
        {
            let mobs = self.sim().mobs.lock().unwrap();
            hits.extend(
                mobs.values()
                    .map(|e| &e.mob)
                    .filter(|m| m.alive() && !matches!(m.species, Species::EndCrystal))
                    .filter(|m| m.uuid != sweep.uuid)
                    .map(|m| body(m.uuid, m.pos, m.size())),
            );
        }
        hits.extend(
            self.villager_marks()
                .into_iter()
                .map(|(u, pos, size, _)| body(u, pos, size)),
        );
        let near = |boxes: &[Box3; 2], pos, size| boxes.iter().any(|b| touches(b, pos, size));
        let me = Uuid::from_u128(sweep.uuid);
        let bite = |target, power| {
            self.mob_strike(Species::EnderDragon, me, target, sweep.pos, power);
        };
        for (target, pos, size, player) in hits {
            if near(&wings, pos, size) {
                let gust = sweep.gust(pos);
                if player {
                    // Клиент узнаёт о толчке только вместе с ударом.
                    let now = self.game_time.load(Ordering::Relaxed);
                    let shielded = self
                        .mob_hits
                        .lock()
                        .unwrap()
                        .get(&target)
                        .is_some_and(|(at, _)| now.wrapping_sub(*at) < 10);
                    if !sweep.sits && !shielded {
                        self.push_control(target, Control::Velocity(gust));
                    }
                } else if let Some(e) = self
                    .sim()
                    .mobs
                    .lock()
                    .unwrap()
                    .values_mut()
                    .find(|e| e.mob.uuid == target.as_u128())
                {
                    for (v, g) in e.mob.vel.iter_mut().zip(gust) {
                        *v += g;
                    }
                }
                if !sweep.sits {
                    bite(target, 5.0);
                }
            }
            if near(&jaws, pos, size) {
                bite(target, 10.0);
            }
        }
    }

    /// `EnderDragon.tickDeath`: рёв на весь сервер и опыт — 12000 за первого
    /// дракона, 500 за следующих.
    pub(super) fn dragon_throes(&self, uuid: u128, pos: [f64; 3], time: i32, silent: bool) {
        if time == 1 && !silent {
            self.global_level_event(1028, pos.map(|v| v.floor() as i32), 0);
        }
        let first = self.active_dim() == Dimension::End && {
            let fight = self.dragon_fight.lock().unwrap();
            fight.dragon == Some(uuid) && !fight.has_previously_killed
        };
        let xp = throes_xp(time, if first { 12_000 } else { 500 });
        if xp > 0 && self.rule_flag("mob_drops") {
            self.spawn_orbs_with(pos, xp, crate::orbs::REASON_ENTITY_DEATH, None, None);
        }
    }

    /// Тик дыхания (облака) и лечения кристаллами.
    pub(super) fn tick_dragons(&self) {
        self.tick_dragon_crystals();
    }

    /// `EnderDragon.checkCrystals`: лечит только ближайший кристалл, а
    /// выбирается он заново в среднем раз в 10 тиков. Луч к дракону клиент
    /// рисует сам, `DATA_BEAM_TARGET` для этого не нужен.
    fn tick_dragon_crystals(&self) {
        let mut mobs = self.sim().mobs.lock().unwrap();
        if !mobs
            .values()
            .any(|e| e.mob.species == crate::mobs::Species::EnderDragon)
        {
            return;
        }
        let crystals: Vec<(i32, [f64; 3])> = mobs
            .iter()
            .filter(|(_, e)| e.mob.species == crate::mobs::Species::EndCrystal && e.mob.alive())
            .map(|(&id, e)| (id, e.mob.pos))
            .collect();
        for e in mobs.values_mut() {
            let m = &mut e.mob;
            if m.species != crate::mobs::Species::EnderDragon || !m.alive() {
                continue;
            }
            if m.dragon_crystal
                .is_some_and(|id| !crystals.iter().any(|c| c.0 == id))
            {
                m.dragon_crystal = None;
            } else if m.dragon_crystal.is_some()
                && m.tick_count.is_multiple_of(HEAL_TICKS)
                && m.health < m.max_health()
            {
                m.health = (m.health + HEAL_AMOUNT).min(m.max_health());
            }
            if rand::random::<u32>().is_multiple_of(10) {
                m.dragon_crystal = nearest_crystal(m.pos, &crystals);
            }
        }
    }

    /// `EnderDragonFight.setDragonKilled`: активный выходной портал, шлюз на
    /// внешние острова и драконье яйцо после первого убийства.
    pub(super) fn dragon_killed(&self, uuid: u128) {
        if self.active_dim() != Dimension::End {
            return;
        }
        let first = {
            let mut fight = self.dragon_fight.lock().unwrap();
            if fight.dragon != Some(uuid) || fight.killed {
                return;
            }
            fight.killed = true;
            let first = !fight.has_previously_killed;
            fight.has_previously_killed = true;
            first
        };
        self.spawn_exit_portal(true);
        self.spawn_next_gateway();
        if first {
            let at = [0, self.motion_blocking_top(0, 0).unwrap_or(0), 0];
            // `DragonEggFormEvent`: отмена оставляет подиум без яйца.
            if !self.wants(Event::DragonEggForm)
                || !self.entity_cancelled(Event::DragonEggForm, || {
                    format!("{} {} {}", at[0], at[1], at[2])
                })
            {
                self.named_block(at, "minecraft:dragon_egg");
            }
        }
    }

    /// `EnderDragonFight.spawnExitPortal`: подиум на высоте (0, 0),
    /// над бедроком не выше 63 и не ниже дна мира.
    pub(super) fn exit_portal_pos(&self) -> [i32; 3] {
        let mut y = self.motion_blocking_top(0, 0).unwrap_or(self.min_y() + 1) - 1;
        while y > 63
            && self
                .block([0, y, 0])
                .is_some_and(|s| self.state_name(s) == "minecraft:bedrock")
        {
            y -= 1;
        }
        [0, y.max(self.min_y() + 1), 0]
    }

    /// `EndPodiumFeature.place`: сфера из бедрока/эндер-камня с колонной,
    /// активный центр — `end_portal`, по бокам настенные факелы.
    pub(super) fn end_podium(&self, [x, y, z]: [i32; 3], active: bool) {
        for dy in -1..=32 {
            for dx in -4..=4 {
                for dz in -4..=4 {
                    let d2 = (dx * dx + dy * dy + dz * dz) as f64;
                    let inner = d2 < 2.5 * 2.5;
                    let outer = d2 < 3.5 * 3.5;
                    if !inner && !outer {
                        continue;
                    }
                    let p = [x + dx, y + dy, z + dz];
                    let name = if p[1] < y {
                        if inner {
                            "minecraft:bedrock"
                        } else {
                            "minecraft:end_stone"
                        }
                    } else if p[1] > y {
                        "minecraft:air"
                    } else if !inner {
                        "minecraft:bedrock"
                    } else if active {
                        "minecraft:end_portal"
                    } else {
                        "minecraft:air"
                    };
                    self.named_block(p, name);
                }
            }
        }
        // Колонна 4 блока в центре (перекрывает центральный портал).
        for i in 0..4 {
            self.named_block([x, y + i, z], "minecraft:bedrock");
        }
        // Настенные факелы на `pos.above(2)` смотрят наружу.
        for (dx, dz, facing) in [
            (0, -1, "north"),
            (0, 1, "south"),
            (-1, 0, "west"),
            (1, 0, "east"),
        ] {
            let Some(&base) = self.survival.block_defaults.get("minecraft:wall_torch") else {
                continue;
            };
            let state = self
                .survival
                .placement
                .with_prop(base, "facing", facing)
                .unwrap_or(base);
            self.set_block([x + dx, y + 2, z + dz], state);
        }
    }

    /// Поставить блок по имени, если состояние уже такое — не трогать.
    fn named_block(&self, pos: [i32; 3], name: &str) {
        let Some(&state) = self.survival.block_defaults.get(name) else {
            return;
        };
        if self.block(pos) == Some(state) {
            return;
        }
        self.set_block(pos, state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_nearest_crystal_in_reach_heals() {
        let dragon = [0.0, 80.0, 0.0];
        let near = (1, [20.0, 80.0, 0.0]);
        let far = (2, [39.0, 80.0, 0.0]);
        assert_eq!(nearest_crystal(dragon, &[far, near]), Some(1));
        assert_eq!(nearest_crystal(dragon, &[far]), Some(2));
        assert_eq!(nearest_crystal(dragon, &[(3, [42.0, 80.0, 0.0])]), None);
        assert_eq!(nearest_crystal(dragon, &[(4, [0.0, 125.0, 0.0])]), None);
    }

    /// Опыт за дракона: 12000 за первого и 500 за остальных, с округлением.
    #[test]
    fn throes_pay_out_all_experience() {
        let paid = |total| (1..=200).map(|t| throes_xp(t, total)).sum::<i32>();
        assert_eq!(paid(12_000), 12_000);
        assert_eq!(paid(500), 500);
        assert_eq!(throes_xp(150, 500), 0);
    }

    #[test]
    fn wings_reach_down_and_throw_away_from_the_body() {
        let mut m = crate::mobs::Mob::new(crate::mobs::Species::EnderDragon, [0.0, 80.0, 0.0], 1);
        m.yaw = 180.0;
        let sweep = Sweep::of(&m, true);
        let size = crate::mobs::PLAYER_SIZE;
        let hit = |at| sweep.wings().iter().any(|w| touches(w, at, size));
        assert!(hit([6.0, 77.0, 0.0]) && hit([-6.0, 83.0, 0.0]));
        assert!(!hit([6.0, 74.0, 0.0]) && !hit([0.0, 80.0, 9.0]));
        let gust = sweep.gust([5.0, 80.0, 0.5]);
        assert!(gust[0] > 0.7 && gust[1] > 0.19, "{gust:?}");
        assert!(
            sweep
                .jaws()
                .iter()
                .any(|w| touches(w, [0.0, 80.0, 7.0], size))
        );
    }
}
