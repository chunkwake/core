//! События сущностей и мобов (`org.bukkit.event.entity` и соседи), номера
//! 170–239 `live::Event`; разбор на стороне Java — `EntityEventTable.java`.
//!
//! Всё событие идёт синхронно из тика, но только при слушателях, и никогда
//! под замком мира: плагин из обработчика зовёт обратно.

use super::mobs::MobEntry;
use super::*;
pub(crate) use crate::cause::bukkit_cause;
use crate::live::Event;
use crate::mobs::goals::Out;
use crate::mobs::{self as mb, Mob, Species};
use rustc_hash::{FxHashMap, FxHashSet};
use std::cell::Cell;

thread_local! {
    /// Кто сейчас роняет предмет (`EntityDropItemEvent`), -1 — никто.
    static DROPPER: Cell<i32> = const { Cell::new(-1) };
    /// Сущность, которая сейчас взрывается, и ставит ли взрыв огонь.
    static EXPLODER: std::cell::Cell<Option<(String, bool)>> = const { std::cell::Cell::new(None) };
}

/// Выполнить взрыв от имени сущности: `explode_full` возьмёт токен для
/// `EntityExplodeEvent` и огонь из `ExplosionPrimeEvent`.
pub(super) fn as_exploder(token: String, fire: bool, explode: impl FnOnce()) {
    EXPLODER.set(Some((token, fire)));
    explode();
    EXPLODER.set(None);
}

pub(super) fn take_exploder() -> Option<(String, bool)> {
    EXPLODER.take()
}

/// Аргумент события урона: сущность, `ПРИЧИНА тип`, урон, слагаемые брони и
/// прочего (у мобов их нет), признак крита и кто ударил — двумя строками.
pub(super) fn damage_arg(token: &str, cause: &str, amount: f32, rest: &str) -> String {
    format!("{token}\n{cause} {amount} 0 0 0 0 0 0 {rest}")
}

/// Ключ `damage_type` для причин, у которых в реестре нет своей записи.
fn registry_kind(kind: &str) -> &str {
    match kind {
        "" => "minecraft:generic",
        "poison" => "minecraft:magic",
        "melting" => "minecraft:on_fire",
        "sweep" => "minecraft:player_attack",
        k => k,
    }
}

/// Токен немобовой сущности (`Ctx.entity`).
#[own_unit]
impl PlayPlan {
    /// `PlayerLaunchProjectileEvent` придержанному снаряду: `None` — отменён
    /// и убран, иначе — тратить ли предмет.
    pub(super) fn launch_event(&self, player: Uuid, id: i32, stack: Stack) -> Option<bool> {
        let kind = Event::PlayerLaunchProjectile;
        if !self.wants(kind) {
            return Some(true);
        }
        let reply = self.sync_player_event(kind, player, || {
            format!("{}\n{}", self.shot_token(id), self.slot_line(Some(stack)))
        });
        match reply.as_deref() {
            Some("c") => {
                self.drop_shot(id);
                None
            }
            Some("k") => Some(false),
            _ => Some(true),
        }
    }

    pub(super) fn object_token(&self, id: i32, name: &str) -> String {
        format!("E:{id}:{name}:{}", self.native_uuid(id))
    }
}

/// Умерший, который ещё не отдал добычу; дракон платит в конце анимации.
/// Только признак: копия моба велика, и возвращать её на каждого живого дорого.
#[inline]
fn take_corpse(e: &mut MobEntry) -> bool {
    let due = e.mob.death_time != 0 && !e.looted && e.mob.species != Species::EnderDragon;
    e.looted |= due;
    due
}

/// Появления и исчезновения сущностей, накопленные `Hub` до безопасной точки.
#[derive(Default)]
pub(super) struct Lifecycle {
    pub(super) on: AtomicBool,
    /// (мир, id, кто уронил (-1), появилась?)
    #[allow(clippy::type_complexity)]
    queue: Mutex<Vec<(Option<Dimension>, i32, i32, bool)>>,
    /// Токен живой сущности: после удаления её уже не найти.
    known: Mutex<FxHashMap<i32, String>>,
    /// Миры, чьи прежние сущности уже записаны в `known`.
    seeded: Mutex<Vec<Option<Dimension>>>,
    /// Токены недавно удалённых: `PlayerUntrackEntityEvent` приходит следом.
    gone: Mutex<std::collections::VecDeque<(std::time::Instant, i32, String)>>,
    /// Причина `EntityRemoveEvent`, если место удаления её знает.
    causes: Mutex<FxHashMap<i32, &'static str>>,
}

#[chunkwake_units::own_unit]
impl Lifecycle {
    /// Токен сущности, которой, может быть, уже нет.
    fn token(&self, id: i32) -> Option<String> {
        let known = self.known.lock().unwrap().get(&id).cloned();
        known.or_else(|| {
            let gone = self.gone.lock().unwrap();
            gone.iter().rev().find(|g| g.1 == id).map(|g| g.2.clone())
        })
    }

    fn remember(&self, id: i32, token: String) {
        let now = std::time::Instant::now();
        let mut gone = self.gone.lock().unwrap();
        while gone
            .front()
            .is_some_and(|g| now.duration_since(g.0).as_secs() >= 5)
        {
            gone.pop_front();
        }
        gone.push_back((now, id, token));
    }

    pub(super) fn added(&self, id: i32) {
        if self.on.load(Ordering::Relaxed) {
            let by = DROPPER.with(Cell::get);
            self.queue.lock().unwrap().push((tick_dim(), id, by, true));
        }
    }

    pub(super) fn removed(&self, ids: &[i32]) {
        if self.on.load(Ordering::Relaxed) {
            let dim = tick_dim();
            self.queue
                .lock()
                .unwrap()
                .extend(ids.iter().map(|&id| (dim, id, -1, false)));
        }
    }

    pub(super) fn cause(&self, id: i32, cause: &'static str) {
        if self.on.load(Ordering::Relaxed) {
            self.causes.lock().unwrap().insert(id, cause);
        }
    }
}

/// Ответ `c` — отмена.
fn is_cancel(reply: &Option<String>) -> bool {
    reply.as_deref().is_some_and(|r| r.trim() == "c")
}

/// Три числа ответа.
fn triple(s: &str) -> Option<[f64; 3]> {
    let mut it = s.split_whitespace().map(str::parse::<f64>);
    let v = [it.next()?.ok()?, it.next()?.ok()?, it.next()?.ok()?];
    v.iter().all(|c| c.is_finite()).then_some(v)
}

fn xyz(p: [f64; 3]) -> String {
    format!("{} {} {}", p[0], p[1], p[2])
}

fn block_xyz(p: [i32; 3]) -> String {
    format!("{} {} {}", p[0], p[1], p[2])
}

pub(super) fn mob_token(id: i32, species: Species) -> String {
    format!("M:{id}:{}", species.short())
}

/// Причина отбрасывания моба: живой обидчик этого тика — `ENTITY_ATTACK`.
fn knock_cause(m: &Mob) -> (&'static str, Option<u128>) {
    match m.last_hurt_by {
        Some((a, tick)) if tick.wrapping_add(1) >= m.tick_count => ("ENTITY_ATTACK", Some(a)),
        _ => ("DAMAGE", None),
    }
}

/// Поля моба до тика: по разнице видно, что менять и что откатывать.
struct Seen {
    species: Species,
    pos: [f64; 3],
    yaw: f32,
    pitch: f32,
    burning: u32,
    health: f32,
    spell: u8,
    phase: u8,
    anger: u32,
    suffocating: bool,
    puff: u8,
    powered: bool,
    sheared: bool,
    tamed: bool,
    carried: Option<i32>,
    vehicle: Option<i32>,
    equipment: [Option<Stack>; 6],
    warden: Vec<(u128, u16)>,
    habits: super::mob_events::Habits,
}

#[chunkwake_units::own_unit]
impl Seen {
    fn of(e: &MobEntry) -> Self {
        let m = &e.mob;
        Seen {
            species: m.species,
            pos: m.pos,
            yaw: m.yaw,
            pitch: m.pitch,
            burning: e.environment.burning,
            health: m.health,
            spell: m.evoker_spell,
            phase: m.dragon_phase,
            anger: m.anger_time,
            suffocating: m.strider_suffocating,
            puff: m.puff_state,
            powered: m.powered,
            sheared: m.sheared,
            tamed: m.tamed,
            carried: m.carried_block,
            vehicle: e.vehicle,
            equipment: m.equipment,
            warden: m.warden_anger.clone(),
            habits: super::mob_events::Habits::of(m),
        }
    }
}

/// Снимок мобов тика; пуст, если следить не за чем.
pub(super) struct Watch {
    seen: FxHashMap<i32, Seen>,
    /// Слизни с запретом целей на этот тик (`cube_vetoes`).
    vetoed: Vec<i32>,
}

const WATCHED: [Event; 15] = [
    Event::EntityMove,
    Event::EntityCombust,
    Event::MobRegainHealth,
    Event::EntitySpellCast,
    Event::EnderDragonChangePhase,
    Event::PigZombieAnger,
    Event::StriderTemperature,
    Event::PufferFishState,
    Event::CreeperPower,
    Event::SheepRegrowWool,
    Event::EntityTame,
    Event::EntityChangeBlock,
    Event::EntityTeleport,
    Event::EntityDismount,
    Event::MobEquipmentChanged,
];

const SPELLS: [&str; 6] = [
    "NONE",
    "SUMMON_VEX",
    "FANGS",
    "WOLOLO",
    "DISAPPEAR",
    "BLINDNESS",
];

const PHASES: [&str; 11] = [
    "CIRCLING",
    "STRAFING",
    "FLY_TO_PORTAL",
    "LAND_ON_PORTAL",
    "LEAVE_PORTAL",
    "BREATH_ATTACK",
    "SEARCH_FOR_BREATH_ATTACK_TARGET",
    "ROAR_BEFORE_ATTACK",
    "CHARGE_PLAYER",
    "DYING",
    "HOVER",
];

const SLOT_NAMES: [&str; 6] = ["HAND", "OFF_HAND", "FEET", "LEGS", "CHEST", "HEAD"];

#[own_unit]
impl PlayPlan {
    /// Событие с одной лишь отменой.
    pub(super) fn entity_cancelled(&self, kind: Event, arg: impl FnOnce() -> String) -> bool {
        is_cancel(&self.sync_event(kind, arg))
    }

    /// Токен по UUID игрока или моба.
    pub(super) fn token_of(&self, uuid: u128) -> String {
        let id = Uuid::from_u128(uuid);
        if self.hub.players.lock().unwrap().contains_key(&id) {
            return format!("P:{id}");
        }
        self.sim()
            .mobs
            .lock()
            .unwrap()
            .iter()
            .find(|(_, e)| e.mob.uuid == uuid)
            .map_or_else(|| "-".into(), |(&i, e)| mob_token(i, e.mob.species))
    }

    /// `EntityCombustEvent` (`by`: `-`, `B x y z` или токен); `None` — отменено,
    /// иначе длительность в тиках.
    pub(super) fn combust(&self, token: &str, ticks: u32, by: &str) -> Option<u32> {
        let reply = self.sync_event(Event::EntityCombust, || {
            format!("{token} {}\n{by}", ticks as f32 / 20.0)
        });
        match reply.as_deref().map(str::trim) {
            Some("c") => None,
            Some(r) => Some(
                r.parse::<f32>()
                    .map_or(ticks, |s| (s.max(0.0) * 20.0) as u32),
            ),
            None => Some(ticks),
        }
    }

    /// `EntityRegainHealthEvent`; `None` — отменено.
    pub(super) fn regain(&self, token: &str, amount: f32, reason: &str) -> Option<f32> {
        let reply = self.sync_event(Event::MobRegainHealth, || {
            format!("{token} {amount} {reason}")
        });
        match reply.as_deref().map(str::trim) {
            Some("c") => None,
            Some(r) => Some(r.parse::<f32>().unwrap_or(amount).max(0.0)),
            None => Some(amount),
        }
    }

    /// `EntityKnockbackEvent` и родня: `add` — прибавка к скорости; `None` — отменено.
    pub(super) fn knockback_event(
        &self,
        token: &str,
        cause: &str,
        attacker: &str,
        add: [f64; 3],
        velocity: [f64; 3],
    ) -> Option<[f64; 3]> {
        let reply = self.sync_event(Event::EntityKnockback, || {
            let force = (add[0] * add[0] + add[2] * add[2]).sqrt();
            format!(
                "{token} {cause} {attacker} {force} {} {}",
                xyz(add),
                xyz(velocity)
            )
        });
        match reply.as_deref().map(str::trim) {
            Some("c") => None,
            Some(r) => Some(triple(r).unwrap_or(add)),
            None => Some(add),
        }
    }

    /// Толчок, который сервер шлёт клиенту пакетом движения (удар по игроку):
    /// новая скорость или `None`.
    pub(super) fn pushed(
        &self,
        entity_id: i32,
        cause: &str,
        attacker: Uuid,
        vel: [f64; 3],
    ) -> Option<[f64; 3]> {
        if !self.wants(Event::EntityKnockback) {
            return Some(vel);
        }
        let token = self.event_entity(entity_id);
        if token == "-" {
            return Some(vel);
        }
        self.knockback_event(&token, cause, &format!("P:{attacker}"), vel, [0.0; 3])
    }

    /// `EntityPushedByEntityAttackEvent` (`Entity.push(…, pusher)`).
    pub(super) fn attack_push(
        &self,
        entity_id: i32,
        attacker: i32,
        vel: [f64; 3],
    ) -> Option<[f64; 3]> {
        if !self.wants(Event::EntityPushedByEntityAttack) {
            return Some(vel);
        }
        let (token, by) = (self.event_entity(entity_id), self.event_entity(attacker));
        let reply = self.sync_event(Event::EntityPushedByEntityAttack, || {
            format!("{token} {by} {}", xyz(vel))
        });
        match reply.as_deref().map(str::trim) {
            Some("c") => None,
            Some(r) => Some(triple(r).unwrap_or(vel)),
            None => Some(vel),
        }
    }

    /// Отбрасывания мобов, накопленные `mobs::knockback`: событие после замка,
    /// отмена и замена вектора правят скорость.
    pub(super) fn drain_knockbacks(&self) {
        if !self.wants(Event::EntityKnockback) {
            return;
        }
        let hits: Vec<_> = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            mobs.iter_mut()
                .filter_map(|(&id, e)| {
                    let add = e.mob.knock.take()?;
                    let (cause, by) = knock_cause(&e.mob);
                    Some((id, e.mob.species, add, e.mob.vel, cause, by))
                })
                .collect()
        };
        for (id, species, add, vel, cause, by) in hits {
            let attacker = by.map_or_else(|| "-".into(), |u| self.token_of(u));
            let before = std::array::from_fn(|i| vel[i] - add[i]);
            let new = self.knockback_event(&mob_token(id, species), cause, &attacker, add, before);
            let new = new.unwrap_or([0.0; 3]);
            if new != add
                && let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&id)
            {
                for i in 0..3 {
                    e.mob.vel[i] += new[i] - add[i];
                }
            }
        }
    }

    /// Кто ударил: сущность, задевшая цель, и виновник — по токену в строке.
    /// Снаряд к этому мигу уже исчез, поэтому стрелок едет вместе с ним.
    pub(super) fn blame_tokens(&self, blame: survival::Blame) -> String {
        let by = blame.by.map_or_else(|| "-".into(), |u| self.token_of(u));
        match blame.direct {
            Some((id, name)) => format!("{}|{by}\n{by}", self.object_token(id, name)),
            None => format!("{by}\n{by}"),
        }
    }

    /// Виновник взрыва по токену взрывающейся сущности.
    pub(super) fn blame_of(&self, token: &str) -> survival::Blame {
        let mut f = token.splitn(3, ':');
        let kind = f.next();
        let Some(id) = f.next().and_then(|v| v.parse::<i32>().ok()) else {
            return survival::Blame::NONE;
        };
        match kind {
            Some("M") => survival::Blame::owner(self.mob_uuid(id)),
            Some("E") => {
                let name = f
                    .next()
                    .and_then(|r| r.rsplit_once(':'))
                    .map_or("", |r| r.0);
                survival::Blame::NONE.via(id, survival::intern_name(name))
            }
            _ => survival::Blame::NONE,
        }
    }

    pub(super) fn mob_uuid(&self, id: i32) -> Option<u128> {
        let mobs = self.sim().mobs.lock().unwrap();
        mobs.get(&id).map(|e| e.mob.uuid)
    }

    /// `EntityDamageEvent` мобов: раны прошлого тика. Обработчик видит
    /// здоровье до удара, как у Paper, поэтому урон откатывается и
    /// засчитывается заново с ответом плагина.
    pub(super) fn drain_wounds(&self) {
        let listen = self.wants(Event::MobDamage);
        mb::LOG_WOUNDS.store(listen, Ordering::Relaxed);
        // Чары после удара (`doPostAttackEffects`): отменённый удар их не даёт.
        let mut strikes: Vec<(i32, Vec<(u128, bool)>)> = Vec::new();
        // Удары, которые не показали сразу.
        let mut unseen = Vec::new();
        let hurt: Vec<(i32, Species, bool, Vec<mb::Wound>)> = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            unseen.extend(mobs.iter().filter_map(|(&id, e)| e.mob.impact.map(|_| id)));
            mobs.iter_mut()
                .filter(|(_, e)| !e.mob.wounds.is_empty() || !e.mob.strikes.is_empty())
                .map(|(&id, e)| {
                    if !e.mob.strikes.is_empty() {
                        strikes.push((id, std::mem::take(&mut e.mob.strikes)));
                    }
                    let wounds = std::mem::take(&mut e.mob.wounds);
                    let dead = e.mob.health <= 0.0 && !e.looted;
                    if listen && !e.looted {
                        e.mob.health += wounds.iter().map(|w| w.lost).sum::<f32>();
                    }
                    (id, e.mob.species, dead, wounds)
                })
                .collect()
        };
        for id in unseen {
            self.show_hurt(id);
        }
        if !listen {
            self.strike_effects(strikes);
            return;
        }
        for (id, species, dead, wounds) in hurt {
            if wounds.is_empty() {
                continue;
            }
            let token = mob_token(id, species);
            for w in wounds {
                let blame = survival::Blame {
                    by: w.src.attacker,
                    direct: w.src.direct,
                    ..survival::Blame::NONE
                };
                let blamed = blame != survival::Blame::NONE;
                let reply = self.sync_event(Event::MobDamage, || {
                    damage_arg(
                        &token,
                        &format!(
                            "{} {}",
                            bukkit_cause(w.src.kind, blamed),
                            registry_kind(w.src.kind)
                        ),
                        w.amount,
                        &format!("0\n{}", self.blame_tokens(blame)),
                    )
                });
                let mut mobs = self.sim().mobs.lock().unwrap();
                let Some(e) = mobs.get_mut(&id).filter(|e| !e.looted) else {
                    break;
                };
                match reply.as_deref().map(str::trim) {
                    Some("c") => {
                        w.undo(&mut e.mob);
                        strikes.retain(|(hit, _)| *hit != id);
                    }
                    r => {
                        let amount = r
                            .and_then(|r| r.strip_prefix("d "))
                            .and_then(|a| a.parse::<f32>().ok())
                            .unwrap_or(w.amount);
                        e.mob.health = (e.mob.health - amount.max(0.0)).max(0.0);
                    }
                }
            }
            let shown = {
                let mut mobs = self.sim().mobs.lock().unwrap();
                let Some(e) = mobs.get_mut(&id).filter(|e| !e.looted) else {
                    continue;
                };
                let now = e.mob.health <= 0.0;
                match (dead, now) {
                    (true, false) => {
                        e.mob.death_time = 0;
                        e.killer = None;
                        e.killer_damage = None;
                        Some(self.mob_tracked(id, &e.mob))
                    }
                    (false, true) => {
                        e.mob.death_time = 1;
                        None
                    }
                    _ => None,
                }
                .map(|t| (t, self.mob_packets(id, &e.mob)))
            };
            // Клиент уже повалил моба: только новое появление его поднимет.
            if let Some((tracked, packets)) = shown {
                self.hub.reshow_tracked(tracked, packets);
            }
            self.refresh_mob(id);
        }
        self.strike_effects(strikes);
    }

    /// Только что умершие: `LivingEntity.die` роняет добычу и опыт сразу, а
    /// тело лежит ещё 20 тиков. Дракон платит в конце своей анимации.
    pub(super) fn drop_deaths(&self) {
        self.burst_crystals();
        let dead: Vec<(i32, MobEntry)> = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            mobs.iter_mut()
                .filter_map(|(&id, e)| take_corpse(e).then(|| (id, e.clone())))
                .collect()
        };
        self.pay_deaths(dead);
    }

    /// Смерть от команды: добыча падает сразу, не дожидаясь фазы мобов.
    pub(super) fn drop_death(&self, id: i32) {
        let corpse = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            mobs.get_mut(&id)
                .and_then(|e| take_corpse(e).then(|| e.clone()))
        };
        self.pay_deaths(corpse.map(|e| (id, e)));
    }

    fn pay_deaths(&self, dead: impl IntoIterator<Item = (i32, MobEntry)>) {
        for (id, e) in dead {
            let Some(health) = self.mob_loot(id, &e) else {
                // Кристалл Края не живой: просто исчезает (`burst_crystals`).
                if e.mob.synced_health().is_none() {
                    continue;
                }
                // `LivingEntity.die`: по событию 3 клиент валит тело, какой бы
                // урон его ни убил. Другого места у него нет.
                self.hub
                    .send_about(id, inv::entity_event(self.ids.entity_event, id, 3));
                self.hub.send_about(
                    id,
                    play::entity_meta(
                        self.ids.set_entity_data,
                        id,
                        &[
                            (6, play::Meta::Pose(mb::POSE_DYING)),
                            (9, play::Meta::Float(0.0)),
                        ],
                    ),
                );
                self.pet_death_message(id, &e.mob);
                continue;
            };
            let shown = {
                let mut mobs = self.sim().mobs.lock().unwrap();
                let Some(e) = mobs.get_mut(&id) else { continue };
                e.looted = false;
                e.mob.death_time = 0;
                e.mob.health = health.clamp(1.0, e.mob.max_health());
                e.killer = None;
                e.killer_damage = None;
                (self.mob_tracked(id, &e.mob), self.mob_packets(id, &e.mob))
            };
            self.hub.reshow_tracked(shown.0, shown.1);
        }
    }

    /// Токен и разряд сущности по id без полного перебора мира.
    fn describe(&self, id: i32) -> Option<(String, Kind)> {
        let sim = self.sim();
        if let Some(e) = sim.mobs.lock().unwrap().get(&id) {
            return Some((mob_token(id, e.mob.species), Kind::Living));
        }
        let other = |name: &str| self.object_token(id, name);
        if sim.dropped.lock().unwrap().contains_key(&id) {
            return Some((other("minecraft:item"), Kind::Item));
        }
        if sim.arrows.lock().unwrap().contains_key(&id) {
            let name = sim.arrows.lock().unwrap().get(&id)?.entity_name();
            return Some((other(name), Kind::Projectile));
        }
        if sim.tnt.lock().unwrap().contains_key(&id) {
            return Some((other("minecraft:tnt"), Kind::Other));
        }
        if sim.orbs.lock().unwrap().contains_key(&id) {
            return Some((other("minecraft:experience_orb"), Kind::Other));
        }
        if sim.clouds.lock().unwrap().contains_key(&id) {
            return Some((other("minecraft:area_effect_cloud"), Kind::Other));
        }
        if sim.falling_blocks.lock().unwrap().contains_key(&id) {
            return Some((other("minecraft:falling_block"), Kind::Other));
        }
        if sim.eyes.lock().unwrap().contains_key(&id) {
            return Some((other("minecraft:eye_of_ender"), Kind::Projectile));
        }
        if let Some(b) = sim.boats.lock().unwrap().get(&id) {
            return Some((other(&b.kind), Kind::Vehicle));
        }
        if let Some(c) = sim.minecarts.lock().unwrap().get(&id) {
            return Some((other(c.variant_name()), Kind::Vehicle));
        }
        if let Some(v) = sim.villagers.lock().unwrap().get(&id) {
            return Some((other(v.trader.entity_name()), Kind::Living));
        }
        if sim.armor_stands.lock().unwrap().contains_key(&id) {
            return Some((other("minecraft:armor_stand"), Kind::Living));
        }
        None
    }

    /// Включить очередь появлений, если её кто-то читает.
    pub(super) fn watch_lifecycle(&self) {
        let on = [
            Event::EntityAddToWorld,
            Event::EntityRemoveFromWorld,
            Event::EntityRemove,
            Event::EntitySpawn,
            Event::ItemSpawn,
            Event::EntityDropItem,
            Event::PlayerUntrackEntity,
        ]
        .iter()
        .any(|&k| self.wants(k));
        let life = &self.hub.life;
        life.on.store(on, Ordering::Relaxed);
        let dim = tick_dim();
        let mut seeded = life.seeded.lock().unwrap();
        if !on {
            if !seeded.is_empty() {
                seeded.clear();
                life.known.lock().unwrap().clear();
            }
            return;
        }
        // Слушатель появился при живом мире: об уходе прежних сущностей он
        // тоже должен узнать, а их токенов ещё никто не записал.
        if seeded.contains(&dim) {
            return;
        }
        seeded.push(dim);
        drop(seeded);
        let tokens: Vec<_> = self
            .entity_ids()
            .into_iter()
            .filter_map(|id| Some((id, self.describe(id)?.0)))
            .collect();
        life.known.lock().unwrap().extend(tokens);
    }

    /// Все сущности мира, кроме игроков: те же виды, что знает [`Self::describe`].
    fn entity_ids(&self) -> Vec<i32> {
        let sim = self.sim();
        let mut out = Vec::new();
        macro_rules! keys {
            ($($map:ident),+) => {
                $(out.extend(sim.$map.lock().unwrap().keys().copied());)+
            };
        }
        keys!(
            mobs,
            dropped,
            arrows,
            tnt,
            orbs,
            clouds,
            falling_blocks,
            eyes,
            boats,
            minecarts,
            villagers,
            armor_stands
        );
        out
    }

    /// Появления и исчезновения этого мира: `EntityAddToWorld`, `ItemSpawn`,
    /// `EntitySpawn`, `EntityDropItem`, `EntityRemove…`.
    pub(super) fn drain_lifecycle(&self) {
        let life = &self.hub.life;
        if !life.on.load(Ordering::Relaxed) {
            return;
        }
        let dim = tick_dim();
        let batch: Vec<_> = {
            let mut q = life.queue.lock().unwrap();
            let (mine, rest): (Vec<_>, Vec<_>) = q.drain(..).partition(|e| e.0 == dim);
            *q = rest;
            mine
        };
        if batch.is_empty() {
            return;
        }
        let mut added = String::new();
        let mut removed = String::new();
        let mut spawns = Vec::new();
        for (_, id, by, is_add) in batch {
            if is_add {
                let Some((token, kind)) = self.describe(id) else {
                    continue;
                };
                life.known.lock().unwrap().insert(id, token.clone());
                added.push_str(&token);
                added.push('\n');
                spawns.push((id, by, token, kind));
            } else {
                // Переезд между видящими — не удаление: сущность ещё есть.
                if self.describe(id).is_some() {
                    continue;
                }
                let cause = life.causes.lock().unwrap().remove(&id);
                let token = life.known.lock().unwrap().remove(&id);
                if let Some(token) = token {
                    life.remember(id, token.clone());
                    removed.push_str(&format!("{token} {}\n", cause.unwrap_or("DISCARD")));
                }
            }
        }
        if !added.is_empty() {
            let _ = self.sync_event(Event::EntityAddToWorld, || added);
        }
        for (id, by, token, kind) in spawns {
            let pos = || self.entity_position(id);
            let cancelled = match kind {
                Kind::Item => {
                    by >= 0 && {
                        let dropper = self.event_entity(by);
                        self.entity_cancelled(Event::EntityDropItem, || {
                            format!("{dropper} {token}")
                        })
                    } || self
                        .entity_cancelled(Event::ItemSpawn, || format!("{token} {}", xyz(pos())))
                }
                Kind::Other => self.entity_cancelled(Event::EntitySpawn, || token.clone()),
                Kind::Living | Kind::Projectile | Kind::Vehicle => false,
            };
            if cancelled {
                self.remove_entity(id);
            }
        }
        if !removed.is_empty() {
            let _ = self.sync_event(Event::EntityRemoveFromWorld, || removed.clone());
            // `CHANGED_DIMENSION` у Paper без причины: `EntityRemoveEvent` нет.
            let real: String = removed
                .split_inclusive('\n')
                .filter(|l| !l.ends_with(" TRAVEL\n"))
                .collect();
            if !real.is_empty() {
                let _ = self.sync_event(Event::EntityRemove, || real);
            }
        }
    }

    /// `PlayerTrackEntityEvent`: отменён ли показ сущности игроку.
    pub(super) fn track_vetoed(&self, viewer: Uuid, id: i32) -> bool {
        self.wants(Event::PlayerTrackEntity)
            && self.veto(Event::PlayerTrackEntity, viewer, || self.event_entity(id))
    }

    /// `PlayerUntrackEntityEvent`: сущность ушла из виду или её не стало.
    pub(super) fn untracked(&self, viewer: Uuid, id: i32) {
        if !self.wants(Event::PlayerUntrackEntity) {
            return;
        }
        let token = match self.event_entity(id) {
            gone if gone == "-" => match self.hub.life.token(id) {
                Some(token) => token,
                None => return,
            },
            token => token,
        };
        self.notify_event(Event::PlayerUntrackEntity, viewer, || token);
    }

    fn entity_position(&self, id: i32) -> [f64; 3] {
        let sim = self.sim();
        if let Some(d) = sim.dropped.lock().unwrap().get(&id) {
            return d.pos;
        }
        sim.mobs
            .lock()
            .unwrap()
            .get(&id)
            .map_or([0.0; 3], |e| e.mob.pos)
    }

    /// Снимок мобов перед тиком ИИ.
    pub(super) fn watch_mobs(&self) -> Option<Watch> {
        self.veto_mob_effects();
        let tick = &super::mob_events::TICK_EVENTS;
        let small = &super::small_mechanics::TICK_EVENTS;
        if !WATCHED
            .iter()
            .chain(tick)
            .chain(small)
            .any(|&k| self.wants(k))
        {
            return None;
        }
        let vetoed = self.cube_vetoes();
        self.veto_enderman_escapes();
        let mobs = self.sim().mobs.lock().unwrap();
        Some(Watch {
            seen: mobs.iter().map(|(&id, e)| (id, Seen::of(e))).collect(),
            vetoed,
        })
    }

    /// Разница после тика ИИ: события, откаты отменённого и то, что из
    /// отложенных действий выполнять не надо. Возвращает мобов, которых надо
    /// заново показать клиентам.
    pub(super) fn check_mobs(
        &self,
        watch: Watch,
        outs: &mut Vec<(i32, Out)>,
        summons: &mut Vec<[f64; 3]>,
        blocks: &mut Vec<([i32; 3], u32)>,
    ) -> Vec<i32> {
        self.lift_vetoes(&watch.vetoed);
        let changed: Vec<(i32, Seen, Seen, u128)> = {
            let mobs = self.sim().mobs.lock().unwrap();
            watch
                .seen
                .into_iter()
                .filter_map(|(id, old)| {
                    let e = mobs.get(&id)?;
                    let new = Seen::of(e);
                    Some((id, old, new, e.mob.target.unwrap_or(0)))
                })
                .collect()
        };
        let mut resync = FxHashSet::default();
        let edit = |id: i32, f: &dyn Fn(&mut MobEntry)| {
            if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&id) {
                f(e);
            }
        };
        let mut moves: Vec<(i32, String, [f64; 3], f32, f32)> = Vec::new();
        let listen_move = self.wants(Event::EntityMove);
        for (id, old, new, target) in &changed {
            let (id, target) = (*id, *target);
            let token = mob_token(id, old.species);
            if self.habit_events(id, &old.habits) {
                resync.insert(id);
            }
            if self.small_mob_checks(id, old.habits.bat_resting, outs) {
                resync.insert(id);
            }
            // Телепорт ИИ (эндермен, шалкер, питомец) — скачок за один тик.
            let d2: f64 = (0..3).map(|i| (new.pos[i] - old.pos[i]).powi(2)).sum();
            let jumper = matches!(old.species, Species::Enderman | Species::Shulker)
                || (old.tamed
                    && matches!(old.species, Species::Wolf | Species::Cat | Species::Parrot));
            if jumper && d2 > 9.0 {
                let reply = self.sync_event(Event::EntityTeleport, || {
                    format!("{token} {} {}", xyz(old.pos), xyz(new.pos))
                });
                let to = match reply.as_deref().map(str::trim) {
                    Some("c") => Some(old.pos),
                    Some(r) => triple(r).filter(|&p| p != new.pos),
                    None => None,
                };
                if let Some(to) = to {
                    edit(id, &|e| e.mob.pos = to);
                    resync.insert(id);
                }
            } else if listen_move
                && (new.pos != old.pos || new.yaw != old.yaw || new.pitch != old.pitch)
            {
                moves.push((
                    id,
                    format!(
                        "{token} {} {} {} {} {} {}",
                        xyz(old.pos),
                        old.yaw,
                        old.pitch,
                        xyz(new.pos),
                        new.yaw,
                        new.pitch
                    ),
                    old.pos,
                    old.yaw,
                    old.pitch,
                ));
            }
            if old.burning == 0 && new.burning > 0 {
                let ticks = self.combust(&token, new.burning, "-").unwrap_or(0);
                if ticks != new.burning {
                    edit(id, &|e| e.environment.burning = ticks);
                    resync.insert(id);
                }
            }
            if new.health > old.health && old.health > 0.0 && self.wants(Event::MobRegainHealth) {
                let reason = match old.species {
                    Species::EnderDragon => "ENDER_CRYSTAL",
                    Species::Wither => "REGEN",
                    Species::Horse | Species::Camel | Species::Llama => "REGEN",
                    _ => "MAGIC_REGEN",
                };
                let gain = new.health - old.health;
                let got = self.regain(&token, gain, reason).unwrap_or(0.0);
                if got != gain {
                    edit(id, &|e| {
                        e.mob.health = (old.health + got).min(e.mob.max_health());
                    });
                    resync.insert(id);
                }
            }
            if old.spell != 0
                && new.spell == 0
                && self.entity_cancelled(Event::EntitySpellCast, || {
                    format!("{token} {}", SPELLS[usize::from(old.spell).min(5)])
                })
            {
                outs.retain(|(i, o)| {
                    *i != id
                        || !matches!(
                            o,
                            Out::EvokerFang { .. }
                                | Out::EvokerWololo { .. }
                                | Out::IllusionerMirror
                                | Out::IllusionerBlindness { .. }
                        )
                });
                if old.spell == 1 {
                    summons.retain(|p| {
                        (0..3).map(|i| (p[i] - new.pos[i]).powi(2)).sum::<f64>() > 16.0
                    });
                }
            }
            if old.species == Species::EnderDragon && old.phase != new.phase {
                let name = |p: u8| PHASES[usize::from(p).min(10)];
                let reply = self.sync_event(Event::EnderDragonChangePhase, || {
                    format!("{token} {} {}", name(old.phase), name(new.phase))
                });
                let next = match reply.as_deref().map(str::trim) {
                    Some("c") => Some(old.phase),
                    Some(r) => PHASES.iter().position(|p| *p == r).map(|p| p as u8),
                    None => None,
                };
                if let Some(next) = next.filter(|&p| p != new.phase) {
                    edit(id, &|e| e.mob.dragon_phase = next);
                    resync.insert(id);
                }
            }
            if old.species == Species::ZombifiedPiglin && old.anger == 0 && new.anger > 0 {
                let by = if target == 0 {
                    "-".into()
                } else {
                    self.token_of(target)
                };
                let reply = self.sync_event(Event::PigZombieAnger, || {
                    format!("{token} {by} {}", new.anger)
                });
                match reply.as_deref().map(str::trim) {
                    Some("c") => edit(id, &|e| {
                        e.mob.stop_being_angry();
                    }),
                    Some(r) => {
                        if let Ok(t) = r.parse::<u32>() {
                            edit(id, &|e| e.mob.anger_time = t);
                        }
                    }
                    None => {}
                }
            }
            if old.suffocating != new.suffocating
                && self.entity_cancelled(Event::StriderTemperature, || {
                    format!("{token} {}", u8::from(new.suffocating))
                })
            {
                edit(id, &|e| e.mob.strider_suffocating = old.suffocating);
                resync.insert(id);
            }
            if old.species == Species::Pufferfish
                && old.puff != new.puff
                && self.entity_cancelled(Event::PufferFishState, || format!("{token} {}", new.puff))
            {
                edit(id, &|e| e.mob.puff_state = old.puff);
                resync.insert(id);
            }
            if !old.powered
                && new.powered
                && self.entity_cancelled(Event::CreeperPower, || format!("{token} LIGHTNING -"))
            {
                edit(id, &|e| e.mob.powered = false);
                resync.insert(id);
            }
            if old.sheared
                && !new.sheared
                && old.species == Species::Sheep
                && self.entity_cancelled(Event::SheepRegrowWool, || token.clone())
            {
                edit(id, &|e| e.mob.sheared = true);
                resync.insert(id);
            }
            if !old.tamed && new.tamed {
                let owner = self
                    .sim()
                    .mobs
                    .lock()
                    .unwrap()
                    .get(&id)
                    .and_then(|e| e.mob.owner);
                if let Some(owner) = owner
                    && self.entity_cancelled(Event::EntityTame, || {
                        format!("{token} {}", Uuid::from_u128(owner))
                    })
                {
                    edit(id, &|e| {
                        e.mob.set_tame(false);
                        e.mob.owner = None;
                        e.mob.sitting = false;
                    });
                    resync.insert(id);
                }
            }
            if old.species == Species::Enderman && old.carried != new.carried {
                // Блок взят (мир стал воздухом) или поставлен.
                let near = blocks.iter().position(|(p, _)| {
                    (0..3)
                        .map(|i| (f64::from(p[i]) - new.pos[i]).powi(2))
                        .sum::<f64>()
                        < 64.0
                });
                if let Some(i) = near {
                    let (p, state) = blocks[i];
                    if self.entity_cancelled(Event::EntityChangeBlock, || {
                        format!("{token} {}\n{}", block_xyz(p), self.state_string(state))
                    }) {
                        blocks.remove(i);
                        edit(id, &|e| e.mob.carried_block = old.carried);
                        resync.insert(id);
                    }
                }
            }
            if let Some(vehicle) = old.vehicle
                && new.vehicle != Some(vehicle)
            {
                let on = self.event_entity(vehicle);
                if on != "-"
                    && self.entity_cancelled(Event::EntityDismount, || format!("{token} {on} 1"))
                {
                    edit(id, &|e| e.vehicle = Some(vehicle));
                    resync.insert(id);
                }
            }
            if old.equipment != new.equipment && self.wants(Event::MobEquipmentChanged) {
                let _ = self.sync_event(Event::MobEquipmentChanged, || {
                    let mut arg = token.clone();
                    let line = |s: Option<Stack>| {
                        s.map_or_else(
                            || "-".into(),
                            |s| crate::stack_nbt::to_line(s, self.item_name(s.item)),
                        )
                    };
                    for (i, slot) in SLOT_NAMES.iter().enumerate().take(6) {
                        if old.equipment[i] != new.equipment[i] {
                            arg.push_str(&format!(
                                "\n{}\n{}\n{}",
                                slot,
                                line(old.equipment[i]),
                                line(new.equipment[i])
                            ));
                        }
                    }
                    arg
                });
            }
            if old.species == Species::Warden
                && old.warden != new.warden
                && self.wants(Event::WardenAngerChange)
            {
                for &(uuid, anger) in &new.warden {
                    let before = old.warden.iter().find(|w| w.0 == uuid).map_or(0, |w| w.1);
                    // Само затухание на единицу за тик плагинам не шлётся.
                    if anger <= before {
                        continue;
                    }
                    let who = self.token_of(uuid);
                    let reply = self.sync_event(Event::WardenAngerChange, || {
                        format!("{token} {who} {before} {anger}")
                    });
                    let set = match reply.as_deref().map(str::trim) {
                        Some("c") => Some(before),
                        Some(r) => r.parse::<u16>().ok(),
                        None => None,
                    };
                    if let Some(set) = set {
                        edit(id, &|e| {
                            if let Some(w) = e.mob.warden_anger.iter_mut().find(|w| w.0 == uuid) {
                                w.1 = set.min(150);
                            }
                        });
                    }
                }
            }
        }
        if !moves.is_empty() {
            let reply = self.sync_event(Event::EntityMove, || {
                moves
                    .iter()
                    .map(|m| m.1.as_str())
                    .collect::<Vec<_>>()
                    .join("\n")
            });
            if let Some(reply) = reply {
                for ((id, _, from, yaw, pitch), line) in moves.iter().zip(reply.split('\n')) {
                    let line = line.trim();
                    let (to, look) = if line == "c" {
                        (*from, Some((*yaw, *pitch)))
                    } else if let Some(to) = triple(line) {
                        (to, None)
                    } else {
                        continue;
                    };
                    edit(*id, &|e| {
                        e.mob.pos = to;
                        if let Some((yaw, pitch)) = look {
                            e.mob.yaw = yaw;
                            e.mob.pitch = pitch;
                        }
                    });
                    resync.insert(*id);
                }
            }
        }
        resync.into_iter().collect()
    }

    /// Показать клиентам мобов после отката: позиция и метаданные.
    pub(super) fn resync_mobs(&self, ids: &[i32]) {
        for &id in ids {
            let at = self.sim().mobs.lock().unwrap().get_mut(&id).map(|e| {
                e.sent = play::quantize(e.mob.pos);
                (e.mob.pos, e.mob.yaw, e.mob.pitch, e.mob.on_ground)
            });
            let Some((pos, yaw, pitch, ground)) = at else {
                continue;
            };
            self.hub.send_about(
                id,
                play::entity_position_sync(
                    self.ids.entity_position_sync,
                    id,
                    pos,
                    yaw,
                    pitch,
                    ground,
                ),
            );
            self.refresh_mob(id);
        }
    }

    /// Событие перед отложенным действием моба; `false` — не выполнять.
    pub(super) fn mob_out_allowed(&self, id: i32, out: &Out) -> bool {
        let block_change = match out {
            Out::Eat(pos, plant) => Some((
                if *plant {
                    *pos
                } else {
                    [pos[0], pos[1] - 1, pos[2]]
                },
                if *plant {
                    "minecraft:air".to_owned()
                } else {
                    "minecraft:dirt".to_owned()
                },
            )),
            Out::DoorBroken(pos) => Some((*pos, "minecraft:air".to_owned())),
            Out::RabbitRaid { pos, .. } => Some((*pos, "minecraft:air".to_owned())),
            Out::FoxEatBerries { pos, .. } => Some((*pos, "minecraft:air".to_owned())),
            Out::TurtleEgg(pos) => Some((*pos, "minecraft:turtle_egg".to_owned())),
            _ => None,
        };
        let kind = match out {
            // Подписчик только на дверь не выставляет бит общего события.
            Out::DoorBroken(_) => Event::EntityBreakDoor,
            _ if block_change.is_some() => Event::EntityChangeBlock,
            Out::WitchThrow { .. } => Event::WitchThrowPotion,
            Out::SkeletonTrap => Event::SkeletonHorseTrap,
            _ => return true,
        };
        if !self.wants(kind) {
            return true;
        }
        let Some((token, pos)) = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .get(&id)
            .map(|e| (mob_token(id, e.mob.species), e.mob.pos))
        else {
            return true;
        };
        if let Some((at, data)) = block_change {
            return !self.entity_cancelled(kind, || format!("{token} {}\n{data}", block_xyz(at)));
        }
        match out {
            Out::WitchThrow {
                target: victim,
                potion,
            } => {
                let victim = self.token_of(*victim);
                !self.entity_cancelled(Event::WitchThrowPotion, || {
                    format!("{token} {victim} {potion}")
                })
            }
            Out::SkeletonTrap => {
                let near: Vec<String> = self
                    .hub
                    .players
                    .lock()
                    .unwrap()
                    .values()
                    .filter(|p| (0..3).map(|i| (p.pos[i] - pos[i]).powi(2)).sum::<f64>() < 100.0)
                    .map(|p| p.entry.uuid.to_string())
                    .collect();
                !self.entity_cancelled(Event::SkeletonHorseTrap, || {
                    format!("{token} {}", near.join(" "))
                })
            }
            _ => true,
        }
    }

    /// Токен взрывающегося: строится только при слушателях взрыва.
    pub(super) fn blast_token(&self, token: impl FnOnce() -> String) -> String {
        if [
            Event::ExplosionPrime,
            Event::EntityExplode,
            Event::MobDamage,
            Event::Damage,
        ]
        .into_iter()
        .any(|k| self.wants(k))
        {
            token()
        } else {
            String::new()
        }
    }

    /// `ExplosionPrimeEvent`; `None` — отменён.
    pub(super) fn prime_explosion(
        &self,
        token: &str,
        radius: f32,
        fire: bool,
    ) -> Option<(f32, bool)> {
        let reply = self.sync_event(Event::ExplosionPrime, || {
            format!("{token} {radius} {}", u8::from(fire))
        });
        let Some(reply) = reply else {
            return Some((radius, fire));
        };
        let reply = reply.trim();
        if reply == "c" {
            return None;
        }
        let mut it = reply.split(' ');
        let radius = it
            .next()
            .and_then(|r| r.parse::<f32>().ok())
            .map_or(radius, |r| r.clamp(0.0, 100.0));
        let fire = it.next().map_or(fire, |f| f == "1");
        Some((radius, fire))
    }

    /// `EntityExplodeEvent` со списком блоков: (отмена, `yield`, блоки).
    pub(super) fn entity_explode(
        &self,
        token: &str,
        center: [f64; 3],
        drop: f32,
        blocks: Vec<[i32; 3]>,
    ) -> (bool, f32, Vec<[i32; 3]>) {
        let reply = self.sync_event(Event::EntityExplode, || {
            let mut list = String::with_capacity(blocks.len() * 12);
            for b in &blocks {
                if self.block(*b).is_some_and(|s| s != AIR) {
                    use std::fmt::Write;
                    let _ = write!(list, "{},{},{};", b[0], b[1], b[2]);
                }
            }
            format!("{token} {} {drop}\n{list}", xyz(center))
        });
        let Some(reply) = reply.filter(|r| !r.is_empty()) else {
            return (false, drop, blocks);
        };
        let mut lines = reply.split('\n');
        let head = lines.next().unwrap_or("").trim();
        let cancelled = head.starts_with('c');
        let drop = head
            .trim_start_matches("c ")
            .parse::<f32>()
            .map_or(drop, |y| y.clamp(0.0, 1.0));
        let blocks = lines
            .next()
            .unwrap_or("")
            .split(';')
            .filter_map(|p| {
                let mut c = p.split(',').map(str::parse::<i32>);
                Some([c.next()?.ok()?, c.next()?.ok()?, c.next()?.ok()?])
            })
            .collect();
        (cancelled, drop, blocks)
    }

    /// Пометить удаление: причина для `EntityRemoveEvent`.
    pub(super) fn removal_cause(&self, ids: &[i32], cause: &'static str) {
        for &id in ids {
            self.hub.life.cause(id, cause);
        }
    }

    /// `ItemDespawnEvent`: отменённый предмет живёт заново, остальные исчезают.
    pub(super) fn despawn_items(&self, expired: &[i32], gone: &mut Vec<i32>) {
        for &id in expired {
            let Some(pos) = self.sim().dropped.lock().unwrap().get(&id).map(|d| d.pos) else {
                continue;
            };
            let token = self.object_token(id, "minecraft:item");
            let keep =
                self.entity_cancelled(Event::ItemDespawn, || format!("{token} {}", xyz(pos)));
            let mut dropped = self.sim().dropped.lock().unwrap();
            if keep {
                if let Some(d) = dropped.get_mut(&id) {
                    d.age = 0;
                }
            } else if dropped.remove(&id).is_some() {
                self.hub.life.cause(id, "DESPAWN");
                gone.push(id);
            }
        }
    }

    /// `ItemMergeEvent`: пары `(остаётся, поглощается)` сливаются после ответа.
    pub(super) fn merge_items(
        &self,
        pairs: &[(i32, i32)],
        updated: &mut Vec<(i32, Stack)>,
        gone: &mut Vec<i32>,
    ) {
        for &(keep, absorbed) in pairs {
            if self.entity_cancelled(Event::ItemMerge, || {
                format!(
                    "{} {}",
                    self.object_token(absorbed, "minecraft:item"),
                    self.object_token(keep, "minecraft:item")
                )
            }) {
                continue;
            }
            let mut dropped = self.sim().dropped.lock().unwrap();
            let (Some(add), true) = (dropped.get(&absorbed).copied(), dropped.contains_key(&keep))
            else {
                continue;
            };
            let d = dropped.get_mut(&keep).unwrap();
            d.stack.count += add.stack.count;
            d.pickup_delay = d.pickup_delay.max(add.pickup_delay);
            d.age = d.age.min(add.age);
            updated.push((keep, d.stack));
            dropped.remove(&absorbed);
            self.hub.life.cause(absorbed, "MERGE");
            gone.push(absorbed);
        }
    }
}

/// Кого и с какой силой накроет зелье после `PotionSplashEvent`.
pub(super) type Splash = FxHashMap<String, f64>;

/// Строки `токен=сила;…` ответа.
fn intensities(s: &str) -> Splash {
    s.split(';')
        .filter_map(|p| {
            let (token, v) = p.split_once('=')?;
            Some((token.to_owned(), v.parse::<f64>().ok()?.clamp(0.0, 1.0)))
        })
        .collect()
}

#[own_unit]
impl PlayPlan {
    fn item_line(&self, name: &str, extra: u32) -> String {
        self.item_id(name).map_or_else(
            || "-".into(),
            |item| {
                let mut stack = Stack::new(item, 1);
                stack.extra = extra;
                crate::stack_nbt::to_line(stack, name)
            },
        )
    }

    /// `PotionSplashEvent`: `Err` — отменено, `Ok(None)` — слушателей нет.
    pub(super) fn splash_event(
        &self,
        extra: u32,
        pos: [f64; 3],
        margin: f64,
        direct: Option<Uuid>,
    ) -> Result<Option<Splash>, ()> {
        if !self.wants(Event::PotionSplash) {
            return Ok(None);
        }
        let mut targets = String::new();
        {
            use std::fmt::Write;
            for p in self
                .hub
                .players
                .lock()
                .unwrap()
                .values()
                .filter(|p| p.collects)
            {
                let hit = direct == Some(p.entry.uuid);
                let reach =
                    crate::potions::splash_reach(pos, margin, p.pos, crate::mobs::PLAYER_SIZE);
                if let Some(d) = reach.or(hit.then_some(0.0)) {
                    let s = crate::potions::splash_strength(d, hit);
                    let _ = write!(targets, "P:{}={s};", p.entry.uuid);
                }
            }
            for (&id, e) in self.sim().mobs.lock().unwrap().iter() {
                if !e.mob.alive() {
                    continue;
                }
                let hit = direct.is_some_and(|d| d.as_u128() == e.mob.uuid);
                let reach = crate::potions::splash_reach(pos, margin, e.mob.pos, e.mob.size());
                if let Some(d) = reach.or(hit.then_some(0.0)) {
                    let s = crate::potions::splash_strength(d, hit);
                    let _ = write!(targets, "{}={s};", mob_token(id, e.mob.species));
                }
            }
            for (uuid, feet, size, id) in self.villager_marks() {
                let hit = direct.is_some_and(|d| d.as_u128() == uuid);
                let reach = crate::potions::splash_reach(pos, margin, feet, size);
                if let Some(d) = reach.or(hit.then_some(0.0)) {
                    let s = crate::potions::splash_strength(d, hit);
                    let _ = write!(targets, "{}={s};", self.event_entity(id));
                }
            }
        }
        let reply = self.sync_event(Event::PotionSplash, || {
            format!(
                "{}\n{}\n{targets}",
                xyz(pos),
                self.item_line("minecraft:splash_potion", extra)
            )
        });
        match reply.as_deref() {
            Some("c") => Err(()),
            Some(r) if !r.is_empty() => Ok(Some(intensities(r))),
            _ => Ok(None),
        }
    }

    /// `ThrownEggHatchEvent`/`PlayerEggThrowEvent`: сколько и кого вылупить.
    pub(super) fn egg_event(&self, id: i32, owner: Option<Uuid>, count: u8) -> (u8, Species) {
        let chicken = (count, Species::Chicken);
        let reply = self.sync_event(Event::ThrownEgg, || {
            format!(
                "{} {} {count}",
                self.object_token(id, "minecraft:egg"),
                owner.map_or_else(|| "-".into(), |u| u.to_string())
            )
        });
        let Some(reply) = reply.filter(|r| !r.is_empty()) else {
            return chicken;
        };
        let mut it = reply.split(' ');
        let count = it.next().and_then(|n| n.parse::<u8>().ok());
        let species = it.next().and_then(Species::from_name);
        match (count, species) {
            (Some(n), Some(s)) => (n, s),
            _ => chicken,
        }
    }

    /// `ExpBottleEvent`; отмена — опыта нет.
    pub(super) fn exp_bottle_event(&self, id: i32, xp: i32) -> i32 {
        let reply = self.sync_event(Event::ExpBottle, || {
            format!(
                "{} {xp}",
                self.object_token(id, "minecraft:experience_bottle")
            )
        });
        match reply.as_deref().map(str::trim) {
            Some("c") => 0,
            Some(r) => r.parse().map_or(xp, |v: i32| v.max(0)),
            None => xp,
        }
    }
}

/// Поля моба, которые меняет `Mob.mobInteract` с событиями.
pub(super) struct Before {
    love: i32,
    tamed: bool,
    owner: Option<u128>,
    sitting: bool,
    trusting: bool,
    health: f32,
    ignited: bool,
    color: u8,
}

#[chunkwake_units::own_unit]
impl Before {
    pub(super) fn of(m: &Mob) -> Self {
        Before {
            love: m.love,
            tamed: m.tamed,
            owner: m.owner,
            sitting: m.sitting,
            trusting: m.ocelot_trusting,
            health: m.health,
            ignited: m.ignited,
            color: m.color,
        }
    }
}

pub(super) enum Interaction {
    Keep,
    /// Действие отменено целиком: предмет не тратится.
    Cancel,
    /// Приручение отменено: предмет тратится, моб не приручён.
    TameFailed,
}

const DYES: [&str; 16] = [
    "WHITE",
    "ORANGE",
    "MAGENTA",
    "LIGHT_BLUE",
    "YELLOW",
    "LIME",
    "PINK",
    "GRAY",
    "LIGHT_GRAY",
    "CYAN",
    "PURPLE",
    "BLUE",
    "BROWN",
    "GREEN",
    "RED",
    "BLACK",
];

#[own_unit]
impl PlayPlan {
    fn edit_mob(&self, id: i32, f: impl FnOnce(&mut Mob)) {
        if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&id) {
            f(&mut e.mob);
        }
    }

    /// События взаимодействия игрока с мобом: `EntityTame`, `EnterLoveMode`,
    /// `EntityRegainHealth`, `CreeperIgnite`, `SheepDyeWool`.
    pub(super) fn check_interaction(&self, uuid: Uuid, id: i32, before: Before) -> Interaction {
        let Some((species, now)) = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .get(&id)
            .map(|e| (e.mob.species, Before::of(&e.mob)))
        else {
            return Interaction::Keep;
        };
        let asked = [
            Event::EntityTame,
            Event::EntityEnterLoveMode,
            Event::MobRegainHealth,
            Event::CreeperIgnite,
            Event::SheepDyeWool,
        ];
        if !asked.into_iter().any(|e| self.wants(e)) {
            return Interaction::Keep;
        }
        let token = mob_token(id, species);
        if (now.tamed && !before.tamed || now.trusting && !before.trusting)
            && self.entity_cancelled(Event::EntityTame, || format!("{token} {uuid}"))
        {
            self.edit_mob(id, |m| {
                m.set_tame(before.tamed);
                m.health = before.health;
                m.owner = before.owner;
                m.sitting = before.sitting;
                m.ocelot_trusting = before.trusting;
            });
            return Interaction::TameFailed;
        }
        if now.love > before.love {
            let reply = self.sync_event(Event::EntityEnterLoveMode, || {
                format!("{token} {uuid} {}", now.love)
            });
            match reply.as_deref().map(str::trim) {
                Some("c") => {
                    self.edit_mob(id, |m| m.love = before.love);
                    self.love_cause.lock().unwrap().remove(&id);
                    return Interaction::Cancel;
                }
                Some(r) => {
                    if let Ok(ticks) = r.parse::<i32>() {
                        self.edit_mob(id, |m| m.love = ticks.max(0));
                    }
                }
                None => {}
            }
        }
        if now.health > before.health && self.wants(Event::MobRegainHealth) {
            let gain = now.health - before.health;
            let got = self.regain(&token, gain, "EATING").unwrap_or(0.0);
            if got != gain {
                self.edit_mob(id, |m| m.health = (before.health + got).min(m.max_health()));
            }
        }
        if now.ignited
            && !before.ignited
            && self.entity_cancelled(Event::CreeperIgnite, || format!("{token} 1"))
        {
            self.edit_mob(id, |m| m.ignited = false);
            return Interaction::Cancel;
        }
        if species == Species::Sheep && now.color != before.color {
            let name = DYES[usize::from(now.color & 15)];
            let reply = self.sync_event(Event::SheepDyeWool, || format!("{token} {name} {uuid}"));
            match reply.as_deref().map(str::trim) {
                Some("c") => {
                    self.edit_mob(id, |m| m.color = before.color);
                    return Interaction::Cancel;
                }
                Some(r) => {
                    if let Some(c) = DYES.iter().position(|d| *d == r) {
                        self.edit_mob(id, |m| m.color = c as u8);
                        self.refresh_mob_meta(id);
                    }
                }
                None => {}
            }
        }
        Interaction::Keep
    }

    /// `EntityMountEvent` игрока.
    pub(super) fn mount_allowed(&self, uuid: Uuid, vehicle: i32) -> bool {
        if !self.wants(Event::EntityMount) {
            return true;
        }
        let on = self.event_entity(vehicle);
        !self.entity_cancelled(Event::EntityMount, || format!("P:{uuid} {on}"))
    }

    /// `EntityDismountEvent` игрока, вышедшего из транспорта по приседу.
    pub(super) fn dismount_cancelled(&self, uuid: Uuid) -> bool {
        if !self.wants(Event::EntityDismount) {
            return false;
        }
        let vehicle = self
            .boat_of_rider(uuid)
            .map(|b| b.1)
            .or_else(|| self.cart_of_rider(uuid).map(|c| c.0))
            .or_else(|| self.cushion_of_rider(uuid))
            .or_else(|| {
                self.sim()
                    .mobs
                    .lock()
                    .unwrap()
                    .iter()
                    .find(|(_, e)| e.players().any(|r| r.0 == uuid))
                    .map(|(&id, _)| id)
            });
        let Some(vehicle) = vehicle else {
            return false;
        };
        let on = self.event_entity(vehicle);
        self.entity_cancelled(Event::EntityDismount, || format!("P:{uuid} {on} 1"))
    }

    /// `PlayerLeashEntityEvent`.
    pub(super) fn leash_allowed(&self, player: Uuid, target: i32) -> bool {
        self.leash_allowed_to(player, target, None)
    }

    /// `holder` — новый держатель, если это не сам игрок.
    pub(super) fn leash_allowed_to(&self, player: Uuid, target: i32, holder: Option<i32>) -> bool {
        if !self.wants(Event::PlayerLeashEntity) {
            return true;
        }
        let token = self.event_entity(target);
        !self.entity_cancelled(Event::PlayerLeashEntity, || {
            let holder = holder.map_or_else(|| format!("P:{player}"), |id| self.event_entity(id));
            format!("{token} {holder} {player} HAND")
        })
    }

    /// `PlayerUnleashEntityEvent`: `None` — отменено, иначе ронять ли поводок.
    pub(super) fn unleash_allowed(&self, player: Uuid, target: i32) -> Option<bool> {
        if !self.wants(Event::PlayerUnleashEntity) {
            return Some(true);
        }
        let token = self.event_entity(target);
        let reply = self.sync_event(Event::PlayerUnleashEntity, || {
            format!("{token} {player} HAND 1")
        });
        match reply.as_deref().map(str::trim) {
            Some("c") => None,
            r => Some(r != Some("0")),
        }
    }

    /// `EntityUnleashEvent` сервера: ронять ли поводок.
    pub(super) fn unleash_drops(&self, target: i32, reason: &str) -> bool {
        if !self.wants(Event::EntityUnleash) {
            return true;
        }
        let token = self.event_entity(target);
        let reply = self.sync_event(Event::EntityUnleash, || format!("{token} {reason} 1"));
        reply.as_deref().map(str::trim) != Some("0")
    }

    /// `EntityCombustByEntityEvent` молнии и `CreeperPowerEvent`: тики огня
    /// по мобам и криперы, которых плагин не дал зарядить.
    pub(super) fn lightning_replies(
        &self,
        touches: impl Fn([f64; 3], (f64, f64)) -> bool,
    ) -> FxHashSet<i32> {
        let mut uncharged = FxHashSet::default();
        if !self.wants(Event::CreeperPower) {
            return uncharged;
        }
        let near: Vec<i32> = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, e)| {
                e.mob.species == Species::Creeper
                    && !e.mob.powered
                    && e.mob.alive()
                    && touches(e.mob.pos, e.mob.size())
            })
            .map(|(&id, _)| id)
            .collect();
        for id in near {
            let token = mob_token(id, Species::Creeper);
            if self.entity_cancelled(Event::CreeperPower, || format!("{token} LIGHTNING -")) {
                uncharged.insert(id);
            }
        }
        uncharged
    }

    /// Уже применённое лечение моба: отменить или заменить прибавку.
    pub(super) fn confirm_regain(&self, id: i32, before: f32, reason: &str) {
        if !self.wants(Event::MobRegainHealth) {
            return;
        }
        let Some((species, health)) = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .get(&id)
            .map(|e| (e.mob.species, e.mob.health))
        else {
            return;
        };
        let gain = health - before;
        if gain <= 0.0 {
            return;
        }
        let got = self
            .regain(&mob_token(id, species), gain, reason)
            .unwrap_or(0.0);
        if got != gain {
            self.edit_mob(id, |m| m.health = (before + got).min(m.max_health()));
        }
    }

    /// `PlayerBucketEntityEvent`.
    pub(super) fn bucket_entity_allowed(
        &self,
        uuid: Uuid,
        id: i32,
        hand: &str,
        held: Stack,
        bucket: &str,
    ) -> bool {
        if !self.wants(Event::PlayerBucketEntity) {
            return true;
        }
        let token = self.event_entity(id);
        !self.entity_cancelled(Event::PlayerBucketEntity, || {
            format!(
                "{token} {uuid} {hand}\n{}\n{}",
                crate::stack_nbt::to_line(held, self.item_name(held.item)),
                self.item_line(bucket, 0)
            )
        })
    }

    /// `EntityTransformEvent` вокруг превращения: старый моб уже вынут из
    /// мира, `spawn` создаёт нового. Отмена убирает нового и возвращает старого.
    pub(super) fn transform(
        &self,
        old_id: i32,
        old: MobEntry,
        reason: &str,
        spawn: impl FnOnce(&Mob) -> Option<i32>,
    ) {
        let new = spawn(&old.mob);
        let species = old.mob.species;
        if let Some(new) = new
            && self.wants(Event::EntityTransform)
        {
            self.sim().mobs.lock().unwrap().insert(old_id, old);
            let converted = self.event_entity(new);
            if self.entity_cancelled(Event::EntityTransform, || {
                format!("{} {reason} {converted}", mob_token(old_id, species))
            }) {
                self.remove_entity(new);
                // Таймер превращения начинается заново, а не срабатывает снова.
                self.edit_mob(old_id, |m| {
                    m.hoglin_overworld_time = 0;
                    m.husk_water_time = -1;
                    m.husk_conversion_time = -1;
                });
                return;
            }
            self.sim().mobs.lock().unwrap().remove(&old_id);
        }
        self.hub.remove_tracked(&[old_id]);
    }
}

#[own_unit]
impl PlayPlan {
    /// `EntityShootBowEvent` моба: стрела `shot` ещё не полетела.
    pub(super) fn shoot_bow_cancelled(
        &self,
        id: i32,
        species: Species,
        power: f32,
        weapon: Slot,
        shot: i32,
    ) -> bool {
        self.entity_cancelled(Event::MobShootBow, || {
            let bow = weapon.map_or_else(
                || "-".into(),
                |s| crate::stack_nbt::to_line(s, self.item_name(s.item)),
            );
            format!(
                "{} {} {power}\n{bow}",
                mob_token(id, species),
                self.shot_token(shot)
            )
        })
    }

    /// `EntityPickupItemEvent` моба.
    pub(super) fn mob_pickup_cancelled(&self, id: i32, item: i32, remaining: i32) -> bool {
        self.entity_cancelled(Event::MobPickup, || {
            format!(
                "{} {} {remaining}",
                self.event_entity(id),
                self.event_entity(item)
            )
        })
    }

    /// `PiglinBarterEvent`: `false` — отменено, иначе `drops` заменены ответом.
    pub(super) fn barter_event(&self, id: i32, input: Slot, drops: &mut Vec<Stack>) -> bool {
        if !self.wants(Event::PiglinBarter) {
            return true;
        }
        let line = |s: Stack| crate::stack_nbt::to_line(s, self.item_name(s.item));
        let reply = self.sync_event(Event::PiglinBarter, || {
            let mut out = format!(
                "{}\n{}",
                mob_token(id, Species::Piglin),
                input.map_or_else(|| "-".into(), line)
            );
            for &s in drops.iter() {
                out.push('\n');
                out.push_str(&line(s));
            }
            out
        });
        match reply.as_deref() {
            Some("c") => false,
            Some(r) if r.starts_with('=') => {
                *drops = r
                    .lines()
                    .skip(1)
                    .filter_map(|l| crate::stack_nbt::from_line(l, |name: &str| self.item_id(name)))
                    .collect();
                true
            }
            _ => true,
        }
    }

    /// `ElderGuardianAppearanceEvent`: кого из игроков проклинать.
    pub(super) fn elder_curse_allowed(&self, player: Uuid) -> bool {
        if !self.wants(Event::ElderGuardianAppearance) {
            return true;
        }
        let Some(feet) = self.player_at(player).map(|p| p.0) else {
            return true;
        };
        let dist = |p: [f64; 3]| (0..3).map(|i| (p[i] - feet[i]).powi(2)).sum::<f64>();
        let elder = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, e)| e.mob.species == Species::ElderGuardian)
            .min_by(|a, b| dist(a.1.mob.pos).total_cmp(&dist(b.1.mob.pos)))
            .map(|(&id, _)| id);
        elder.is_none_or(|id| {
            !self.entity_cancelled(Event::ElderGuardianAppearance, || {
                format!("{} {player}", mob_token(id, Species::ElderGuardian))
            })
        })
    }

    /// `PreSpawnerSpawnEvent`: `None` — спавнить, `Some(true)` — прервать
    /// весь цикл спавнера, `Some(false)` — пропустить попытку.
    pub(super) fn pre_spawner_veto(
        &self,
        species: Species,
        at: [f64; 3],
        spawner: [i32; 3],
    ) -> Option<bool> {
        let reply = self.sync_event(Event::PreSpawnerSpawn, || {
            format!(
                "{} {} {}",
                species.name().trim_start_matches("minecraft:"),
                xyz(at),
                block_xyz(spawner)
            )
        });
        match reply.as_deref().map(str::trim) {
            Some("a") => Some(true),
            Some("c") => Some(false),
            _ => None,
        }
    }

    /// `SpawnerSpawnEvent`: отменённый моб убирается.
    pub(super) fn spawner_spawned(&self, id: i32, spawner: [i32; 3]) -> bool {
        if self.entity_cancelled(Event::SpawnerSpawn, || {
            format!("{} {}", self.event_entity(id), block_xyz(spawner))
        }) {
            self.remove_entity(id);
            return false;
        }
        true
    }

    /// `EntityPlaceEvent`: лодка, вагонетка или стойка из руки игрока.
    pub(super) fn entity_place_cancelled(
        &self,
        uuid: Uuid,
        kind: &str,
        block: [i32; 3],
        face: i32,
    ) -> bool {
        const FACES: [&str; 6] = ["DOWN", "UP", "NORTH", "SOUTH", "WEST", "EAST"];
        self.entity_cancelled(Event::EntityPlace, || {
            format!(
                "{} {uuid} {} {} HAND",
                self.object_token(0, kind),
                block_xyz(block),
                FACES.get(face as usize).copied().unwrap_or("UP")
            )
        })
    }
}

/// Пока жив, созданные на этом потоке предметы считаются уроненными мобом
/// (`EntityDropItemEvent`).
pub(super) struct Dropper(i32);

#[chunkwake_units::own_unit]
impl Dropper {
    pub(super) fn of(id: i32, out: &Out) -> Self {
        let drops = matches!(
            out,
            Out::SnifferDig
                | Out::ArmadilloScute
                | Out::TurtleGrow
                | Out::CatMorningGift
                | Out::PandaSneeze
                | Out::AllayThrow(_)
        );
        Dropper(DROPPER.with(|d| d.replace(if drops { id } else { -1 })))
    }
}

impl Drop for Dropper {
    fn drop(&mut self) {
        DROPPER.with(|d| d.set(self.0));
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Living,
    Item,
    Projectile,
    Vehicle,
    Other,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replies_parse() {
        assert!(is_cancel(&Some("c\n".into())));
        assert!(!is_cancel(&Some("1".into())));
        assert_eq!(triple("1 -2.5 3"), Some([1.0, -2.5, 3.0]));
        assert_eq!(triple("1 NaN 3"), None);
        assert_eq!(triple("1 2"), None);
        assert_eq!(mob_token(7, Species::Creeper), "M:7:creeper");
        // Ответ `PotionSplashEvent`: мусор отброшен, сила в пределах 0..1.
        let picked = intensities(";M:7:creeper=0.5;P:x=3;плохо;");
        assert_eq!(picked.len(), 2);
        assert_eq!((picked["M:7:creeper"], picked["P:x"]), (0.5, 1.0));
    }
}
