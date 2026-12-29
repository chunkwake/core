//! События поведения мобов (`MobEventTable.java`): питомцы, слизни, ведьма,
//! черепахи, прыжки и пути.
//!
//! Тик ИИ идёт под замком `mobs`, плагины под ним звать нельзя. Поэтому часть
//! спрашивается до тика (слизни — ставится запрет в `Mob::vetoed`), остальное —
//! по разнице «до/после» тика с откатом отменённого.

use super::entity_events::mob_token;
use super::*;
use crate::mobs::goals::Goal;
use crate::mobs::{Mob, Species};
use chunkwake_mechanics::survival::{Effect, EffectTick};

/// За чем следит [`Habits`].
pub(super) const TICK_EVENTS: [Event; 12] = [
    Event::EntityToggleSit,
    Event::EntityJump,
    Event::EntityPathfind,
    Event::SlimeWander,
    Event::SlimeSwim,
    Event::SlimeTarget,
    Event::SlimeChangeDirection,
    Event::TurtleGoHome,
    Event::TurtleStartDigging,
    Event::WitchReadyPotion,
    Event::WitchConsumePotion,
    Event::TransportValidate,
];

/// Поля моба, по разнице которых до и после тика видны события.
pub(super) struct Habits {
    pos: [f64; 3],
    vel_y: f64,
    sitting: bool,
    going_home: bool,
    digging: bool,
    /// `Bat.isResting` до тика.
    pub(super) bat_resting: bool,
    drink: (i32, u8),
    /// `chosenDegrees` и `yRot` случайного направления слизня.
    wander: Option<(f32, f32)>,
    path: Option<[i32; 3]>,
    carry: Option<[i32; 3]>,
    /// Здоровье и эффекты пьющей ведьмы: отмена глотка их возвращает.
    healed: Option<(f32, Vec<crate::survival::Effect>)>,
}

#[chunkwake_units::own_unit]
impl Habits {
    pub(super) fn of(m: &Mob) -> Self {
        Habits {
            pos: m.pos,
            vel_y: m.vel[1],
            sitting: m.sitting,
            going_home: m.goals.running(|g| matches!(g, Goal::TurtleGoHome { .. })),
            digging: m.turtle_laying,
            bat_resting: m.bat_resting,
            drink: (m.witch_drink_time, m.witch_drink_kind),
            wander: m.goals.goals.iter().find_map(|g| match g.goal {
                Goal::CubeRandomDir { chosen, .. } => Some((chosen, m.cube.y_rot)),
                _ => None,
            }),
            path: m
                .nav
                .path
                .as_ref()
                .filter(|p| !p.is_done())
                .map(|p| p.target),
            carry: m.transport_target.as_ref().map(|t| t.pos),
            healed: (m.witch_drink_time > 0).then(|| (m.health, m.effects.clone())),
        }
    }
}

/// Поля питомца, которые меняет правый клик.
#[derive(Clone, Copy)]
pub(super) struct Pet {
    sitting: bool,
    wolf_collar: u8,
    cat_collar: u8,
    age_locked: bool,
    age: i32,
}

#[chunkwake_units::own_unit]
impl Pet {
    pub(super) fn of(m: &Mob) -> Self {
        Pet {
            sitting: m.sitting,
            wolf_collar: m.wolf_collar,
            cat_collar: m.cat_collar,
            age_locked: m.age_locked,
            age: m.age,
        }
    }
}

const COLORS: [&str; 16] = [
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

/// Зелья ведьмы по `witch_drink_kind` (с единицы).
const WITCH_POTIONS: [&str; 4] = [
    "minecraft:healing",
    "minecraft:fire_resistance",
    "minecraft:swiftness",
    "minecraft:water_breathing",
];

fn triple<T: std::fmt::Display>([x, y, z]: [T; 3]) -> String {
    format!("{x} {y} {z}")
}

#[own_unit]
impl PlayPlan {
    fn habit_edit(&self, id: i32, f: impl FnOnce(&mut Mob)) {
        if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&id) {
            f(&mut e.mob);
        }
    }

    /// Правый клик по питомцу: `EntityDyeEvent`, `EntityToggleSitEvent`,
    /// `PlayerToggleEntityAgeLockEvent`. `true` — отменено, предмет не тратить.
    pub(super) fn pet_events(
        &self,
        uuid: Uuid,
        id: i32,
        hand: &str,
        stack: Option<Stack>,
        before: Pet,
    ) -> bool {
        let asked = [
            Event::EntityDye,
            Event::EntityToggleSit,
            Event::ToggleAgeLock,
        ];
        if !asked.into_iter().any(|e| self.wants(e)) {
            return false;
        }
        let Some((species, now)) = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .get(&id)
            .map(|e| (e.mob.species, Pet::of(&e.mob)))
        else {
            return false;
        };
        let token = mob_token(id, species);
        let wolf = species == Species::Wolf;
        let (old, new) = if wolf {
            (before.wolf_collar, now.wolf_collar)
        } else {
            (before.cat_collar, now.cat_collar)
        };
        if old != new && self.wants(Event::EntityDye) {
            let reply = self.sync_event(Event::EntityDye, || {
                format!("{token} {} {uuid}", COLORS[usize::from(new & 15)])
            });
            let picked = match reply.as_deref().map(str::trim) {
                Some("c") => Some(old),
                Some(r) => COLORS.iter().position(|c| *c == r).map(|c| c as u8),
                None => None,
            };
            if let Some(color) = picked.filter(|&c| c != new) {
                self.habit_edit(id, |m| {
                    if wolf {
                        m.wolf_collar = color;
                    } else {
                        m.cat_collar = color;
                    }
                });
                if color == old {
                    return true;
                }
                self.refresh_mob_meta(id);
            }
        }
        if before.sitting != now.sitting
            && self.wants(Event::EntityToggleSit)
            && self.entity_cancelled(Event::EntityToggleSit, || {
                format!("{token} {}", u8::from(now.sitting))
            })
        {
            self.habit_edit(id, |m| m.sitting = before.sitting);
        }
        if before.age_locked != now.age_locked
            && self.wants(Event::ToggleAgeLock)
            && self.entity_cancelled(Event::ToggleAgeLock, || {
                format!(
                    "{token} {uuid} {hand} {}\n{}",
                    u8::from(now.age_locked),
                    stack.map_or_else(
                        || "-".into(),
                        |s| crate::stack_nbt::to_line(s, self.item_name(s.item))
                    )
                )
            })
        {
            self.habit_edit(id, |m| {
                m.age_locked = before.age_locked;
                m.age = before.age;
                m.age_lock_particle_timer = 0;
            });
            return true;
        }
        false
    }

    /// `canUse` целей слизня до тика ИИ: отменённые запрещаются на этот тик.
    /// Возвращает, у кого стоит запрет — после тика его надо снять.
    pub(super) fn cube_vetoes(&self) -> Vec<i32> {
        let asked = [Event::SlimeSwim, Event::SlimeTarget, Event::SlimeWander];
        if !asked.into_iter().any(|e| self.wants(e)) {
            return Vec::new();
        }
        let cubes: Vec<(i32, Species, bool, Option<u128>, bool)> = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, e)| {
                e.mob.alive()
                    && !e.mob.no_ai
                    && e.mob
                        .goals
                        .goals
                        .iter()
                        .any(|g| matches!(g.goal, Goal::CubeKeepJumping))
            })
            .map(|(&id, e)| {
                (
                    id,
                    e.mob.species,
                    e.mob.in_water,
                    e.mob.target,
                    e.vehicle.is_some(),
                )
            })
            .collect();
        let mut vetoed = Vec::new();
        for (id, species, wet, target, riding) in cubes {
            let token = mob_token(id, species);
            let mut bits = 0;
            if wet
                && self.wants(Event::SlimeSwim)
                && self.entity_cancelled(Event::SlimeSwim, || token.clone())
            {
                bits |= crate::mobs::VETO_SWIM;
            }
            if let Some(t) = target
                && self.wants(Event::SlimeTarget)
            {
                let who = self.token_of(t);
                if self.entity_cancelled(Event::SlimeTarget, || format!("{token} {who}")) {
                    bits |= crate::mobs::VETO_ATTACK;
                }
            }
            if !riding
                && self.wants(Event::SlimeWander)
                && self.entity_cancelled(Event::SlimeWander, || token.clone())
            {
                bits |= crate::mobs::VETO_WANDER;
            }
            if bits != 0 {
                self.habit_edit(id, |m| m.vetoed = bits);
                vetoed.push(id);
            }
        }
        vetoed
    }

    pub(super) fn lift_vetoes(&self, ids: &[i32]) {
        for &id in ids {
            self.habit_edit(id, |m| m.vetoed = 0);
        }
    }

    /// События по разнице «до/после» тика. `true` — моба надо показать заново.
    pub(super) fn habit_events(&self, id: i32, old: &Habits) -> bool {
        let Some((species, new, jumped, target)) =
            self.sim().mobs.lock().unwrap().get(&id).map(|e| {
                (
                    e.mob.species,
                    Habits::of(&e.mob),
                    e.mob.no_jump_delay == 10,
                    e.mob.target,
                )
            })
        else {
            return false;
        };
        let token = mob_token(id, species);
        let mut resync = false;
        if old.sitting != new.sitting
            && self.wants(Event::EntityToggleSit)
            && self.entity_cancelled(Event::EntityToggleSit, || {
                format!("{token} {}", u8::from(new.sitting))
            })
        {
            self.habit_edit(id, |m| m.sitting = old.sitting);
            resync = true;
        }
        // `LivingEntity.jumpFromGround`: только прыжок с земли ставит паузу 10.
        if jumped
            && self.wants(Event::EntityJump)
            && self.entity_cancelled(Event::EntityJump, || token.clone())
        {
            let (y, vy) = (old.pos[1], old.vel_y.min(0.0));
            self.habit_edit(id, |m| {
                m.pos[1] = y;
                m.vel[1] = vy;
                m.on_ground = true;
            });
            resync = true;
        }
        if let Some(to) = new.path
            && old.path != new.path
            && self.wants(Event::EntityPathfind)
        {
            let chased = target.filter(|&t| {
                self.entity_block(t)
                    .is_some_and(|b| (0..3).all(|i| (b[i] - to[i]).abs() <= 1))
            });
            let who = chased.map_or_else(|| "-".into(), |t| self.token_of(t));
            if self.entity_cancelled(Event::EntityPathfind, || {
                format!("{token} {} {who}", triple(to))
            }) {
                self.habit_edit(id, |m| m.nav.stop());
            }
        }
        if let (Some((was, y_rot)), Some((chosen, _))) = (old.wander, new.wander)
            && was != chosen
            && self.wants(Event::SlimeChangeDirection)
        {
            let reply =
                self.sync_event(Event::SlimeChangeDirection, || format!("{token} {chosen}"));
            let next = match reply.as_deref().map(str::trim) {
                Some("c") => Some((was, y_rot)),
                Some(r) => r
                    .parse::<f32>()
                    .ok()
                    .filter(|&v| v != chosen)
                    .map(|v| (v, v)),
                None => None,
            };
            if let Some((value, rot)) = next {
                self.habit_edit(id, |m| {
                    for g in &mut m.goals.goals {
                        if let Goal::CubeRandomDir { chosen, .. } = &mut g.goal {
                            *chosen = value;
                        }
                    }
                    m.cube.y_rot = rot;
                });
            }
        }
        if !old.going_home
            && new.going_home
            && self.wants(Event::TurtleGoHome)
            && self.entity_cancelled(Event::TurtleGoHome, || token.clone())
        {
            self.habit_edit(id, |m| {
                for g in &mut m.goals.goals {
                    if matches!(g.goal, Goal::TurtleGoHome { .. }) {
                        g.running = false;
                    }
                }
                m.nav.stop();
            });
        }
        if !old.digging && new.digging && self.wants(Event::TurtleStartDigging) {
            let home = self
                .sim()
                .mobs
                .lock()
                .unwrap()
                .get(&id)
                .and_then(|e| e.mob.turtle_home);
            if let Some(home) = home
                && self.entity_cancelled(Event::TurtleStartDigging, || {
                    format!("{token} {}", triple(home))
                })
            {
                self.habit_edit(id, |m| m.turtle_laying = false);
            }
        }
        if species == Species::Witch {
            self.witch_events(id, &token, old, &new);
        }
        if old.carry != new.carry
            && let Some(pos) = new.carry
            && self.wants(Event::TransportValidate)
            && self.entity_cancelled(Event::TransportValidate, || {
                format!("{token} {}", triple(pos))
            })
        {
            self.habit_edit(id, |m| m.transport_target = None);
        }
        resync
    }

    /// Клетка игрока или моба по UUID.
    fn entity_block(&self, uuid: u128) -> Option<[i32; 3]> {
        let pos = self
            .hub
            .players
            .lock()
            .unwrap()
            .get(&Uuid::from_u128(uuid))
            .map(|p| p.pos);
        let pos = pos.or_else(|| {
            self.sim()
                .mobs
                .lock()
                .unwrap()
                .values()
                .find(|e| e.mob.uuid == uuid)
                .map(|e| e.mob.pos)
        })?;
        Some(pos.map(|v| v.floor() as i32))
    }

    fn witch_potion(&self, kind: u8) -> Option<String> {
        let potion = WITCH_POTIONS.get(usize::from(kind).checked_sub(1)?)?;
        let item = self.item_id("minecraft:potion")?;
        let mut stack = Stack::new(item, 1);
        stack.extra = self.with_potion(stack.extra, potion)?;
        Some(crate::stack_nbt::to_line(stack, "minecraft:potion"))
    }

    fn witch_events(&self, id: i32, token: &str, old: &Habits, new: &Habits) {
        if old.drink.0 == 0 && new.drink.0 > 0 && self.wants(Event::WitchReadyPotion) {
            let Some(line) = self.witch_potion(new.drink.1) else {
                return;
            };
            let reply = self.sync_event(Event::WitchReadyPotion, || format!("{token}\n{line}"));
            match reply.as_deref().map(str::trim) {
                Some("c") => self.habit_edit(id, |m| {
                    m.witch_drink_time = 0;
                    m.witch_drink_kind = 0;
                }),
                Some(r) if !r.is_empty() => {
                    // Из чужих зелий ведьма умеет только свои четыре.
                    let kind = (1..=4)
                        .find(|&k| self.witch_potion(k).as_deref() == Some(r))
                        .unwrap_or(0);
                    self.habit_edit(id, |m| m.witch_drink_kind = kind);
                }
                _ => {}
            }
        }
        if old.drink.0 > 0 && new.drink.0 == 0 && self.wants(Event::WitchConsumePotion) {
            let Some(line) = self.witch_potion(old.drink.1) else {
                return;
            };
            if self.entity_cancelled(Event::WitchConsumePotion, || format!("{token}\n{line}"))
                && let Some((health, effects)) = old.healed.clone()
            {
                self.habit_edit(id, |m| {
                    m.health = health;
                    m.effects = effects;
                });
                self.refresh_mob_meta(id);
            }
        }
    }

    /// `TurtleLayEggEvent`: `None` — отменено, внутри — число яиц от плагина.
    pub(super) fn turtle_lay(&self, id: i32, at: [i32; 3]) -> Option<Option<u32>> {
        if !self.wants(Event::TurtleLayEgg) {
            return Some(None);
        }
        let eggs = 1 + rand::random::<u32>() % 4;
        let token = self.event_entity(id);
        let reply = self.sync_event(Event::TurtleLayEgg, || {
            format!("{token} {} {eggs}", triple(at))
        });
        match reply.as_deref().map(str::trim) {
            Some("c") => None,
            Some(r) => Some(Some(r.parse().map_or(eggs, |n: u32| n.clamp(1, 4)))),
            None => Some(Some(eggs)),
        }
    }

    /// `EntityFertilizeEggEvent` пары черепах, лягушек или нюхачей;
    /// `false` — отменено.
    pub(super) fn egg_fertilized(&self, mother: i32, father: i32, cause: Option<Uuid>) -> bool {
        if !self.wants(Event::FertilizeEgg) {
            return true;
        }
        let (a, b) = (self.event_entity(mother), self.event_entity(father));
        let who = cause.map_or_else(|| "-".into(), |u| u.to_string());
        let xp = 1 + rand::random::<u32>() % 7;
        !self.entity_cancelled(Event::FertilizeEgg, || format!("{a} {b} {who} {xp}\n-"))
    }
}

#[own_unit]
impl PlayPlan {
    /// `EntityConstructEvent` до разбора шаблона: сущности ещё нет, у неё будущий
    /// id. `cells` — клетки шаблона; `false` — отменено.
    pub(super) fn construct_allowed(&self, species: Species, cells: &[[i32; 3]]) -> bool {
        if !self.wants(Event::EntityConstruct) {
            return true;
        }
        let token = mob_token(self.next_entity_id.load(Ordering::Relaxed), species);
        !self.entity_cancelled(Event::EntityConstruct, || {
            let blocks: Vec<String> = cells
                .iter()
                .map(|[x, y, z]| format!("{x},{y},{z}"))
                .collect();
            format!("{token} {}", blocks.join(";"))
        })
    }
}

#[own_unit]
impl PlayPlan {
    /// `EntityAttemptSmashAttackEvent` на удар булавой: делать ли smash
    /// (`setResult` переспоривает ваниль).
    pub(super) fn smash_attempt(&self, uuid: Uuid, target: i32, held: Stack, smash: bool) -> bool {
        if !self.wants(Event::SmashAttack) {
            return smash;
        }
        let victim = self.event_entity(target);
        let reply = self.sync_event(Event::SmashAttack, || {
            format!(
                "P:{uuid} {victim} {}\n{}",
                u8::from(smash),
                crate::stack_nbt::to_line(held, self.item_name(held.item))
            )
        });
        match reply.as_deref().map(str::trim) {
            Some("1") => true,
            Some("0") => false,
            _ => smash,
        }
    }

    /// `EntityAttemptSpinAttackEvent` на цель вихря; `false` — не бить.
    pub(super) fn spin_allowed(&self, uuid: Uuid, target: i32) -> bool {
        let victim = self.event_entity(target);
        !self.entity_cancelled(Event::SpinAttack, || format!("P:{uuid} {victim}"))
    }

    /// `EntityLungeEvent`: сила выпада, `None` — отменён.
    pub(super) fn lunge_power(&self, uuid: Uuid, level: i32) -> Option<i32> {
        if !self.wants(Event::EntityLunge) {
            return Some(level);
        }
        let reply = self.sync_event(Event::EntityLunge, || format!("P:{uuid} {level}"));
        match reply.as_deref().map(str::trim) {
            Some("c") => None,
            Some(r) => Some(r.parse().unwrap_or(level)),
            None => Some(level),
        }
    }

    /// `EntityLoadCrossbowEvent`: `None` — отменено, внутри — тратить ли снаряд.
    pub(super) fn crossbow_load(&self, shooter: &str, hand: &str, crossbow: Stack) -> Option<bool> {
        if !self.wants(Event::LoadCrossbow) {
            return Some(true);
        }
        let reply = self.sync_event(Event::LoadCrossbow, || {
            format!(
                "{shooter} {hand}\n{}",
                crate::stack_nbt::to_line(crossbow, self.item_name(crossbow.item))
            )
        });
        match reply.as_deref().map(str::trim) {
            Some("c") => None,
            Some("k") => Some(false),
            _ => Some(true),
        }
    }

    /// `SulfurCubeSwallowItemEvent` после смены тела куба; отмена возвращает
    /// прежний предмет. `false` — отменено.
    pub(super) fn swallow_allowed(
        &self,
        uuid: Uuid,
        id: i32,
        item: Stack,
        previous: Option<Stack>,
    ) -> bool {
        if !self.wants(Event::SulfurSwallow) {
            return true;
        }
        let line = |s: Stack| crate::stack_nbt::to_line(s, self.item_name(s.item));
        let token = self.event_entity(id);
        if !self.entity_cancelled(Event::SulfurSwallow, || {
            format!(
                "{token} {uuid}\n{}\n{}",
                line(Stack { count: 1, ..item }),
                previous.map_or_else(|| "-".into(), line)
            )
        }) {
            return true;
        }
        if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&id) {
            e.mob.body_armor = previous;
            let name = previous.map(|s| self.item_name(s.item).to_owned());
            self.sulfur_refresh(&mut e.mob, name.as_deref());
        }
        false
    }
}

#[own_unit]
impl PlayPlan {
    /// `EntityIgniteEvent`: фитиль в тиках от плагина, `None` — не поджигать.
    fn ignite_fuse(&self, id: i32, fuse: i32) -> Option<i32> {
        if !self.wants(Event::EntityIgnite) {
            return Some(fuse);
        }
        let token = self.event_entity(id);
        let reply = self.sync_event(Event::EntityIgnite, || format!("{token} {fuse}"));
        match reply.as_deref().map(str::trim) {
            Some("c") => None,
            Some(r) => Some(r.parse().unwrap_or(fuse)).filter(|&f| f >= 0),
            None => Some(fuse),
        }
    }

    /// Фитиль ТНТ-вагонетки уже поставлен; отмена его снимает.
    pub(super) fn minecart_ignited(&self, id: i32) -> bool {
        if !self.wants(Event::EntityIgnite) {
            return true;
        }
        let Some(fuse) = self
            .sim()
            .minecarts
            .lock()
            .unwrap()
            .get(&id)
            .map(|e| e.fuse)
        else {
            return false;
        };
        let next = self.ignite_fuse(id, fuse);
        if let Some(e) = self.sim().minecarts.lock().unwrap().get_mut(&id) {
            e.fuse = next.unwrap_or(-1);
        }
        next.is_some()
    }

    /// То же для взведённого серного куба.
    pub(super) fn sulfur_ignited(&self, id: i32) -> bool {
        if !self.wants(Event::EntityIgnite) {
            return true;
        }
        let Some(fuse) = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .get(&id)
            .map(|e| e.mob.sulfur.fuse)
        else {
            return false;
        };
        let next = self.ignite_fuse(id, fuse);
        self.habit_edit(id, |m| {
            m.sulfur.fuse = next.unwrap_or(-1);
            m.sulfur.max_fuse = next.unwrap_or(-1);
        });
        next.is_some()
    }

    /// `EntityZapEvent` (свинье — `PigZapEvent`) перед превращением от молнии;
    /// у новой сущности будущий id. `false` — отменено.
    pub(super) fn zap_allowed(&self, id: i32, into: Species) -> bool {
        if !self.wants(Event::EntityZap) {
            return true;
        }
        let from = self.event_entity(id);
        let to = mob_token(self.next_entity_id.load(Ordering::Relaxed), into);
        !self.entity_cancelled(Event::EntityZap, || format!("{from} {to}"))
    }
}

#[own_unit]
impl PlayPlan {
    /// `EntityEffectTickEvent` на пульсы эффектов игрока: отмена гасит пульс
    /// этого тика, длительность идёт дальше.
    pub(super) fn player_effect_tick(
        &self,
        uuid: Uuid,
        effects: &[Effect],
        pulse: &mut EffectTick,
    ) {
        if !self.wants(Event::EntityEffectTick) {
            return;
        }
        let kinds = self.effect_kinds();
        let cancelled = |kind: Option<i32>| {
            let Some(id) = kind else { return false };
            let Some(name) = self.effect_name(id) else {
                return false;
            };
            // Последний тик уже убрал эффект из списка: уровень тогда 0.
            let amplifier = effects
                .iter()
                .find(|e| e.id == id)
                .map_or(0, |e| e.amplifier);
            self.entity_cancelled(Event::EntityEffectTick, || {
                format!("P:{uuid} {name} {amplifier}")
            })
        };
        if pulse.heal > 0.0 && cancelled(kinds.regeneration) {
            pulse.heal = 0.0;
        }
        if pulse.poison && cancelled(kinds.poison) {
            pulse.poison = false;
        }
        if pulse.wither && cancelled(kinds.wither) {
            pulse.wither = false;
        }
        if pulse.exhaustion > 0.0 && cancelled(kinds.hunger) {
            pulse.exhaustion = 0.0;
        }
    }
}

#[own_unit]
impl PlayPlan {
    /// `EntityEnterBlockEvent` на вход пчелы в улей; после отмены пчела
    /// 400 тиков туда не лезет.
    pub(super) fn hive_entry_allowed(&self, id: i32, hive: [i32; 3]) -> bool {
        let token = self.event_entity(id);
        let [x, y, z] = hive;
        let allowed =
            !self.entity_cancelled(Event::EntityEnterBlock, || format!("{token} {x} {y} {z}"));
        if !allowed {
            self.habit_edit(id, |m| m.hive_wait = 400);
        }
        allowed
    }
}

#[own_unit]
impl PlayPlan {
    /// `EnderDragonFlameEvent`: отмена убирает только что созданное облако.
    pub(super) fn dragon_flame(&self, dragon: i32, cloud: i32) {
        if !self.wants(Event::DragonFlame) {
            return;
        }
        let token = self.event_entity(dragon);
        if self.entity_cancelled(Event::DragonFlame, || {
            format!(
                "{token} {}",
                self.object_token(cloud, "minecraft:area_effect_cloud")
            )
        }) {
            self.sim().clouds.lock().unwrap().remove(&cloud);
            self.hub.remove_tracked(&[cloud]);
        }
    }

    /// `EntityTeleportEndGatewayEvent`: точка выхода, `None` — отменено.
    pub(super) fn gateway_allowed(
        &self,
        token: &str,
        at: [i32; 3],
        from: [f64; 3],
        to: [f64; 3],
    ) -> Option<[f64; 3]> {
        if !self.wants(Event::TeleportEndGateway) {
            return Some(to);
        }
        let reply = self.sync_event(Event::TeleportEndGateway, || {
            format!(
                "{token} {} {} {} {} {} {} {} {} {}",
                at[0], at[1], at[2], from[0], from[1], from[2], to[0], to[1], to[2]
            )
        });
        match reply.as_deref().map(str::trim) {
            Some("c") => None,
            Some(r) => {
                let v: Vec<f64> = r.split(' ').filter_map(|v| v.parse().ok()).collect();
                Some(<[f64; 3]>::try_from(v).unwrap_or(to))
            }
            None => Some(to),
        }
    }
}
