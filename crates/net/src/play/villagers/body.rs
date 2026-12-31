//! Тело жителя: скорость, опора, среда и раны — то, что у мобов даёт
//! `LivingEntity`.
//!
//! Движение считает та же физика, что и у мобов ([`mb::travel`]): на время шага
//! тело переносится в «оболочку» — одного моба без целей, общего на весь обход.

use super::*;
use crate::environment as env;
use crate::mobs as mb;
use crate::play::steps::Footing;

/// `LivingEntity.tickDeath`: через столько тиков умерший исчезает.
const DEATH_TICKS: u8 = 20;
/// `Entity.checkBelowWorld`: ниже дна мира на столько бьёт пустота.
const VOID_DEPTH: f64 = 64.0;
/// Атрибут `max_health` жителя и торговца.
pub(super) const MAX_HEALTH: f32 = 20.0;

/// Состояние тела между тиками.
#[derive(Clone, Debug, Default)]
pub struct Body {
    pub vel: [f64; 3],
    pub on_ground: bool,
    /// Колонка блока опоры ([`mb::Mob::column`]).
    column: Option<[i32; 2]>,
    /// `fallDistance`.
    pub fall: f64,
    /// Вязкость блока, задетого в прошлом тике (`stuckSpeedMultiplier`).
    pub stuck: [f64; 3],
    pub environment: env::State,
    /// `invulnerableTime` и `lastHurt`.
    pub invulnerable: u8,
    pub last_damage: f32,
    /// `LivingEntity.deathTime`; не ноль — житель уже мёртв.
    pub death_time: u8,
    /// Куда и с какой скоростью (`Mob.setSpeed`) идёт в этом тике.
    pub(super) drive: Option<(f32, f64)>,
    pub(super) jump: bool,
    pub(super) no_jump_delay: u8,
    /// Лодка или вагонетка, в которой сидит.
    pub(in crate::play) vehicle: Option<i32>,
    /// Что эффекты делают с движением; пусто — их нет.
    pull: Option<mb::EffectPull>,
    /// Последние разосланные цвета частиц эффектов.
    effect_meta: EffectLook,
    /// Флаг невидимости, что знают клиенты.
    unseen: bool,
    blocked: bool,
    stride: mb::steps::Stride,
    /// Последний осмотр блоков: место, номер правки мира и что задето.
    pub(super) seen: Option<([f64; 3], u64, env::View)>,
}

/// Урон, который применят после обхода, когда замок жителей свободен.
pub(super) struct Harm {
    pub(super) id: i32,
    pub(super) amount: f32,
    /// Ключ `damage_type`.
    pub(super) source: &'static str,
    /// Случился до того, как истёк тик неуязвимости (`baseTick`).
    pub(super) early: bool,
}

/// Итог обхода тел: что сделать, когда замок жителей отпущен.
#[derive(Default)]
pub(super) struct Toll {
    pub(super) harms: Vec<Harm>,
    /// Загорелись или потухли: разослать флаги.
    pub(super) flags: Vec<i32>,
    /// Хрупкий лёд под ногами.
    pub(super) cracks: Vec<[i32; 3]>,
    /// Шаги и приземления: место, звук, громкость и тон.
    pub(super) sounds: Vec<([f64; 3], String, f32, f32)>,
    pub(super) treads: Vec<([f64; 3], &'static str, u128)>,
}

/// Правила мира и мелочи, одинаковые для всех жителей обхода.
pub(super) struct BodyRules {
    fire: bool,
    drown: bool,
    freeze: bool,
    fall: bool,
    fireproof: Option<i32>,
    wither: Option<i32>,
    min_y: i32,
    border: crate::play::commands::state::WorldBorder,
    raining: bool,
    now: i64,
}

#[own_unit]
impl Body {
    /// Удар `amount` по неуязвимости: сколько пройдёт; `None` — ничего.
    ///
    /// `generic_kill` (`f32::MAX`) счётчика не замечает: `bypasses_cooldown`.
    pub(super) fn take_hit(&mut self, amount: f32, early: bool) -> Option<f32> {
        if amount == f32::MAX {
            return Some(amount);
        }
        // Урон `baseTick` ваниль считает до убыли счётчика этого тика.
        let left = self.invulnerable + u8::from(early);
        let dealt = if left > 10 {
            if amount <= self.last_damage {
                return None;
            }
            amount - self.last_damage
        } else {
            self.invulnerable = 20 - u8::from(early);
            amount
        };
        self.last_damage = amount;
        Some(dealt)
    }

    /// `LivingEntity.knockback(power, xd, zd)`.
    pub(in crate::play) fn knock(&mut self, power: f64, xd: f64, zd: f64) {
        // Удар точно сверху отбрасывает в случайную сторону.
        let (mut xd, mut zd) = (xd, zd);
        while xd * xd + zd * zd < f64::from(1.0e-5f32) {
            let side = || (rand::random::<f64>() - rand::random::<f64>()) * 0.01;
            (xd, zd) = (side(), side());
        }
        let len = xd.hypot(zd);
        self.vel[0] = self.vel[0] / 2.0 - xd / len * power;
        self.vel[2] = self.vel[2] / 2.0 - zd / len * power;
        if self.on_ground {
            self.vel[1] = (self.vel[1] / 2.0 + power).min(0.4);
        }
    }

    /// Поля `Entity.saveWithoutId` и `LivingEntity`, которые держит тело.
    pub(super) fn write_nbt(&self, c: &mut Compound) {
        let env = &self.environment;
        let list = self.vel.into_iter().map(Tag::Double).collect();
        c.insert("Motion".into(), Tag::List(list));
        c.insert("OnGround".into(), Tag::Byte(i8::from(self.on_ground)));
        c.insert("fall_distance".into(), Tag::Double(self.fall));
        let burning = env.burning.min(i16::MAX as u32) as i16;
        c.insert("Fire".into(), Tag::Short(burning));
        c.insert("Air".into(), Tag::Short(env.air as i16));
        if env.frozen > 0 {
            c.insert("TicksFrozen".into(), Tag::Int(env.frozen as i32));
        }
        c.insert("DeathTime".into(), Tag::Short(i16::from(self.death_time)));
    }

    pub(super) fn read_nbt(&mut self, c: &Compound) {
        let num = |key: &str| c.get(key).and_then(number);
        if let Some(vel) = list3(c.get("Motion")) {
            // `Entity.load`: больше 10 блоков за тик не принимает.
            self.vel = vel.map(|v| if v.abs() > 10.0 { 0.0 } else { v });
        }
        if let Some(on) = c.get("OnGround").and_then(Tag::as_i64) {
            self.on_ground = on != 0;
        }
        if let Some(fall) = num("fall_distance") {
            self.fall = fall.max(0.0);
        }
        let env = &mut self.environment;
        if let Some(fire) = c.get("Fire").and_then(Tag::as_i64) {
            env.burning = fire.max(0) as u32;
        }
        if let Some(air) = c.get("Air").and_then(Tag::as_i64) {
            env.air = air as i32;
        }
        if let Some(frozen) = c.get("TicksFrozen").and_then(Tag::as_i64) {
            env.frozen = frozen.max(0) as u32;
        }
        if let Some(dead) = c.get("DeathTime").and_then(Tag::as_i64) {
            self.death_time = dead.clamp(0, i64::from(DEATH_TICKS)) as u8;
        }
    }

    /// Перенос без движения (`/tp`, кровать, посадка).
    pub(in crate::play) fn settle(&mut self) {
        self.vel = [0.0; 3];
        self.fall = 0.0;
        self.on_ground = true;
        self.drive = None;
        self.jump = false;
    }
}

#[own_unit]
impl Villager {
    /// База атрибута: `Villager.createAttributes` даёт скорость 0,5, торговцу
    /// остаётся `Mob` — 0,7.
    pub(in crate::play) fn attr_base(&self, name: &str) -> f64 {
        match name {
            "minecraft:movement_speed" if self.trader == TraderKind::Villager => 0.5,
            "minecraft:movement_speed" => 0.7,
            "minecraft:follow_range" => 16.0,
            _ => crate::attributes::bounds(name).map_or(0.0, |b| b.base),
        }
    }

    /// `LivingEntity.getAttributeValue`.
    pub(in crate::play) fn attr(&self, name: &str) -> f64 {
        let base = self.attr_base(name);
        self.attrs.as_ref().map_or(base, |a| a.value(name, base))
    }

    pub(in crate::play) fn max_health(&self) -> f32 {
        match &self.attrs {
            None => MAX_HEALTH,
            Some(a) => a.value("minecraft:max_health", f64::from(MAX_HEALTH)) as f32,
        }
    }

    /// Правит атрибут; здоровье не остаётся выше нового максимума.
    pub(in crate::play) fn edit_attr(
        &mut self,
        name: &str,
        change: impl FnOnce(&mut crate::attributes::AttrState),
    ) {
        self.attrs.get_or_insert_default().edit(name, change);
        self.health = self.health.min(self.max_health());
    }

    fn scale(&self) -> f64 {
        match &self.attrs {
            None => 1.0,
            Some(a) => a.value("minecraft:scale", 1.0),
        }
    }

    /// `LivingEntity.getDimensions`: размер вида, умноженный на `scale`.
    pub(in crate::play) fn size(&self) -> (f64, f64) {
        let (w, h) = self.own_size();
        // Поза сна свой размер не меняет.
        let scale = if self.sleeping.is_some() {
            1.0
        } else {
            self.scale()
        };
        (w * scale, h * scale)
    }

    /// `Villager.getDefaultDimensions`: детёныш жителя 0.49×0.98.
    fn own_size(&self) -> (f64, f64) {
        if self.sleeping.is_some() {
            // `LivingEntity.SLEEPING_DIMENSIONS`.
            (f64::from(0.2f32), f64::from(0.2f32))
        } else if self.age < 0 {
            (f64::from(0.49f32), f64::from(0.98f32))
        } else {
            (f64::from(0.6f32), f64::from(1.95f32))
        }
    }

    pub(crate) fn eye_height(&self) -> f64 {
        if self.sleeping.is_some() {
            self.own_eye_height()
        } else {
            self.own_eye_height() * self.scale()
        }
    }

    fn own_eye_height(&self) -> f64 {
        if self.sleeping.is_some() {
            f64::from(0.2f32)
        } else if self.age < 0 {
            f64::from(0.63f32)
        } else {
            f64::from(1.62f32)
        }
    }

    pub(in crate::play) fn alive(&self) -> bool {
        self.health > 0.0
    }
}

/// Оболочка для [`mb::travel`]: обычный гуманоид без своих особенностей.
pub(super) fn body_shell() -> mb::Mob {
    mb::Mob::new(mb::Species::Evoker, [0.0; 3], 0)
}

#[own_unit]
impl PlayPlan {
    pub(super) fn body_rules(&self) -> BodyRules {
        BodyRules {
            fire: self.rule_flag("fire_damage"),
            drown: self.rule_flag("drowning_damage"),
            freeze: self.rule_flag("freeze_damage"),
            fall: self.rule_flag("fall_damage"),
            fireproof: self
                .survival
                .effects
                .get("minecraft:fire_resistance")
                .copied(),
            wither: self.survival.effects.get("minecraft:wither").copied(),
            min_y: self.min_y(),
            border: self.border_at(self.game_time()),
            raining: self.weather().rain,
            now: self.game_time(),
        }
    }

    /// Какие блоки задевает тело. `skip` — клетки, чей контакт отменил плагин.
    pub(in crate::play) fn look_around(
        &self,
        w: &WorldView<'_>,
        pos: [f64; 3],
        (width, height): (f64, f64),
        eye_height: f64,
        skip: impl Fn([i32; 3]) -> bool,
    ) -> env::View {
        let feet = pos[1].floor() as i32;
        // `Entity.updateFluidOnEyes`: `getEyeY() - 0.11111111F`.
        let eye = eye_height - f64::from(0.111_111_11_f32);
        let mut v = env::probe(pos, width, height, eye, |p| {
            if skip(p) {
                return 0;
            }
            let kind = self.environment_kind(w.block(p));
            // Над поверхностью мелкой воды сухо.
            if p[1] == feet && kind & (env::WATER | env::LAVA) != 0 && !self.wades(w, pos[1], p) {
                return kind & !(env::WATER | env::LAVA);
            }
            kind
        });
        if v.submerged {
            let y = pos[1] + eye;
            let cell = [pos[0], y, pos[2]].map(|v| v.floor() as i32);
            v.submerged = self.wades(w, y, cell);
        }
        v
    }

    fn villager_view(&self, w: &WorldView<'_>, v: &mut Villager) -> env::View {
        let now = w.revision(v.pos, v.size().0);
        if let Some((at, edits, view)) = v.body.seen
            && at == v.pos
            && edits == now
        {
            return view;
        }
        let view = self.look_around(w, v.pos, v.size(), v.eye_height(), |_| false);
        v.body.seen = Some((v.pos, now, view));
        view
    }

    /// `Entity.baseTick` и `LivingEntity.baseTick`: огонь, удушье, воздух и
    /// неуязвимость — до разума и движения. `true` — умерший пора убрать.
    pub(super) fn body_base(
        &self,
        id: i32,
        v: &mut Villager,
        rules: &BodyRules,
        toll: &mut Toll,
    ) -> bool {
        let view = self.with_world(|w| {
            let view = self.villager_view(w, v);
            let stuck = v.alive()
                && view.walls
                && env::in_wall(v.pos, v.size().0, v.eye_height(), |c| {
                    self.suffocating(w.block(c), c)
                });
            (view, stuck)
        });
        let (view, in_wall) = view;
        let old = v.body.environment;
        let pulse = v.body.environment.base(view, false);
        if v.alive() {
            let burns = rules.fire && !v.effects.iter().any(|e| Some(e.id) == rules.fireproof);
            let astray = rules.border.outside_damage(rules.now, v.pos[0], v.pos[2]);
            let below = v.pos[1] < f64::from(rules.min_y) - VOID_DEPTH;
            for (hit, amount, source) in [
                (below, 4.0, "minecraft:out_of_world"),
                (pulse.burn && burns, 1.0, "minecraft:on_fire"),
                (in_wall, 1.0, "minecraft:in_wall"),
                (astray > 0.0 && !in_wall, astray, "minecraft:outside_border"),
                (pulse.drown && rules.drown, 2.0, "minecraft:drown"),
            ] {
                if hit {
                    toll.harms.push(Harm {
                        id,
                        amount,
                        source,
                        early: true,
                    });
                }
            }
        }
        self.sync_environment(id, old, v.body.environment, toll);
        v.body.invulnerable = v.body.invulnerable.saturating_sub(1);
        if v.alive() {
            self.villager_effects(id, v, toll);
            return false;
        }
        v.body.death_time = v.body.death_time.saturating_add(1);
        v.body.drive = None;
        v.body.jump = false;
        v.body.death_time >= DEATH_TICKS
    }

    /// `LivingEntity.tickEffects`: лечение, яд, иссушение, движение и частицы.
    fn villager_effects(&self, id: i32, v: &mut Villager, toll: &mut Toll) {
        if v.effects.is_empty() && v.body.pull.is_none() {
            return;
        }
        let kinds = self.effect_kinds();
        let due = mb::tick_effect_list(&mut v.effects, kinds);
        let meta = self.ids.set_entity_data;
        if due.heal > 0.0 && v.health < v.max_health() {
            v.health = (v.health + due.heal).min(v.max_health());
            self.hub.send_about(
                id,
                play::mob_data(meta, id, Some(v.health), None, None, None),
            );
        }
        for (hit, source) in [
            // `PoisonMobEffect`: не добивает.
            (due.poison && v.health > 1.0, "minecraft:poison"),
            (due.wither, "minecraft:wither"),
        ] {
            if hit {
                toll.harms.push(Harm {
                    id,
                    amount: 1.0,
                    source,
                    early: false,
                });
            }
        }
        let unseen = v.has_effect(self.survival.effects.get("minecraft:invisibility").copied());
        if v.body.unseen != unseen {
            v.body.unseen = unseen;
            toll.flags.push(id);
        }
        let worn = !v.effects.is_empty();
        v.body.pull = worn.then(|| mb::EffectPull::of(&v.effects, kinds));
        let look = self.effect_particles(&v.effects);
        if look != v.body.effect_meta {
            let (list, ambient) = look.clone();
            v.body.effect_meta = look;
            let swirl = play::Meta::Particles(list);
            self.hub.send_about(
                id,
                play::entity_meta(meta, id, &[(10, swirl), (11, play::Meta::Bool(ambient))]),
            );
        }
    }

    /// Флаг огня, воздух и мороз клиентам, если изменились.
    fn sync_environment(&self, id: i32, old: env::State, new: env::State, toll: &mut Toll) {
        let meta = self.ids.set_entity_data;
        if (old.burning > 0) != (new.burning > 0) {
            toll.flags.push(id);
        }
        if old.air != new.air {
            self.hub
                .send_about(id, inv::set_entity_air(meta, id, new.air));
        }
        if old.frozen != new.frozen {
            self.hub
                .send_about(id, inv::set_entity_frozen(meta, id, new.frozen as i32));
        }
    }

    /// `LivingEntity.aiStep` после разума: прыжок, движение, падение и блоки,
    /// которые тело задело (`applyEffectsFromBlocks`).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn body_move(
        &self,
        id: i32,
        v: &mut Villager,
        shell: &mut mb::Mob,
        weightless: bool,
        rules: &BodyRules,
        toll: &mut Toll,
    ) {
        let free = v.body.vehicle.is_none();
        let moves = free && !v.no_ai && v.sleeping.is_none() && v.jump_phase == 0;
        let from = v.pos;
        self.with_world(|w| {
            let feet = v.pos.map(|c| c.floor() as i32);
            // Невыданный чанк: ваниль таких не тикает.
            if w.block([feet[0], feet[1].max(rules.min_y), feet[2]])
                .is_none()
            {
                return;
            }
            let before = self.villager_view(w, v);
            let mut deep = false;
            if before.water || before.lava {
                let depth = self.fluid_push(w, v.pos, v.size(), &mut v.body.vel);
                deep = swim_gate(depth.water, before.lava);
                // `Swim` (core-пакет): `JumpControl.jump()` с шансом 0.8.
                if moves && v.alive() && deep && swim_should_jump(rand::random()) {
                    v.body.jump = true;
                }
            }
            if moves {
                self.villager_travel(w, v, shell, weightless, before, deep, rules);
                self.villager_tread(w, v, shell, before, from, rules, toll);
            }
            let descent = (from[1] - v.pos[1]).max(0.0);
            let view = self.villager_view(w, v);
            // `EntityFluidInteraction.getFallDistanceMultiplier`.
            let soften = if view.water
                || before.water
                || descent >= 1.0 && self.water_between(w, from[1], v.pos, v.size().0)
            {
                0.0
            } else if before.lava {
                0.5
            } else {
                1.0
            };
            let fall = (v.body.fall + descent) * soften;
            let landed = v.body.on_ground && fall > 0.0;
            let floats = v
                .body
                .pull
                .is_some_and(|p| p.levitation.is_some() || p.slow_falling);
            let reset = v.body.on_ground || floats || !free;
            v.body.fall = if reset { 0.0 } else { fall };
            if landed && v.alive() && moves {
                let on = self.landing(w, v.pos, v.size().0);
                let damage = mb::fall_damage(fall, 3.0, on);
                let p = v.pos;
                let under = w.block([p[0], p[1] - 0.2, p[2]].map(|v| v.floor() as i32));
                let voice = Some([
                    "minecraft:entity.generic.small_fall",
                    "minecraft:entity.generic.big_fall",
                ]);
                let harm = damage.floor() as i32;
                for (name, volume, pitch) in self.step_table().fall_sounds(under, fall, harm, voice)
                {
                    toll.sounds.push((p, name, volume, pitch));
                }
                if !self.muffles(w, p, v.size().0) {
                    toll.treads
                        .push((p, "minecraft:hit_ground", v.uuid.as_u128()));
                }
                if damage > 0.0 && rules.fall {
                    toll.harms.push(Harm {
                        id,
                        amount: damage,
                        source: on.damage_type(),
                        early: false,
                    });
                }
            }
            self.villager_contact(w, id, v, view, from, rules, toll);
        });
        v.body.drive = None;
        v.body.jump = false;
        if v.jump_phase == 0 {
            v.airborne = !v.body.on_ground;
        }
    }

    /// Шаги жителя — тем же кодом, что у мобов.
    #[allow(clippy::too_many_arguments)]
    fn villager_tread(
        &self,
        w: &WorldView<'_>,
        v: &mut Villager,
        shell: &mb::Mob,
        view: env::View,
        from: [f64; 3],
        rules: &BodyRules,
        toll: &mut Toll,
    ) {
        let moved: [f64; 3] = std::array::from_fn(|i| v.pos[i] - from[i]);
        if moved == [0.0; 3] || !v.alive() {
            return;
        }
        let footing = Footing {
            pos: v.pos,
            moved,
            width: v.size().0,
            grounded: v.body.on_ground,
            crouching: false,
            swimming: false,
            in_water: view.water,
            in_lava: view.lava,
        };
        let mut heard = Vec::new();
        let stride = &mut v.body.stride;
        let near = |_: f64| true;
        if let Some(event) = self.mob_tread(
            w, shell, false, stride, &footing, rules.now, near, &mut heard,
        ) {
            toll.treads.push((v.pos, event, v.uuid.as_u128()));
        }
        for (name, volume, pitch) in heard {
            // Оболочка — вызыватель, а житель плещется не как враг.
            let name = name.replace("hostile.swim", "generic.swim");
            toll.sounds.push((v.pos, name, volume, pitch));
        }
    }

    /// Шаг физики через оболочку моба.
    #[allow(clippy::too_many_arguments)]
    fn villager_travel(
        &self,
        w: &WorldView<'_>,
        v: &mut Villager,
        shell: &mut mb::Mob,
        weightless: bool,
        view: env::View,
        deep: bool,
        rules: &BodyRules,
    ) {
        let size = v.size();
        let from = v.pos;
        let b = &mut v.body;
        shell.body_size = Some((size.0 as f32, size.1 as f32));
        shell.pos = v.pos;
        shell.vel = b.vel;
        shell.on_ground = b.on_ground;
        shell.column = b.column;
        shell.stuck = b.stuck;
        shell.wet = Some((view.water, view.lava));
        shell.no_gravity = weightless;
        shell.yaw = v.yaw;
        shell.move_speed = 0.0;
        shell.levitation = b.pull.and_then(|p| p.levitation);
        shell.slow_falling = b.pull.is_some_and(|p| p.slow_falling);
        let mut forward = 0.0;
        if let Some((yaw, speed)) = b.drive {
            let speed = speed * b.pull.map_or(1.0, |p| p.speed);
            shell.yaw = yaw;
            shell.move_speed = speed;
            forward = speed * 0.98;
        }
        // `LivingEntity.aiStep`: малая скорость гаснет до нуля.
        for c in &mut shell.vel {
            if c.abs() < 0.003 {
                *c = 0.0;
            }
        }
        b.no_jump_delay = b.no_jump_delay.saturating_sub(1);
        if b.jump {
            if (view.water || view.lava) && (!b.on_ground || deep) {
                shell.vel[1] += f64::from(0.04f32);
            } else if b.on_ground && b.no_jump_delay == 0 {
                shell.vel[1] = shell.vel[1].max(f64::from(0.42f32));
                b.no_jump_delay = 10;
            }
        } else {
            b.no_jump_delay = 0;
        }
        let diving = b.fall > 2.5;
        let shape = |c: [i32; 3]| {
            let state = w.block(c);
            if diving && self.surface(state).grip == mb::Grip::Snow {
                crate::play::mobs::SNOW_CATCH
            } else {
                self.shape_at(state, c)
            }
        };
        let water = |c: [i32; 3]| self.water_at(w.block(c));
        let surface = |c: [i32; 3]| self.surface(w.block(c));
        let world = mb::World {
            shape: &shape,
            water: &water,
            cell: None,
            info: None,
            surface: Some(&surface),
            min_y: rules.min_y,
        };
        b.blocked = mb::travel(shell, forward, &world);
        let clipped = rules
            .border
            .clip_movement(rules.now, from, shell.pos, size.0);
        for axis in [0, 2] {
            if clipped[axis] != shell.pos[axis] {
                shell.pos[axis] = clipped[axis];
                shell.vel[axis] = 0.0;
            }
        }
        let slimy = shell.on_ground && shell.vel[1].abs() < 0.1;
        let perched = view.powder_snow && mb::perched_on_snow(shell, b.fall);
        if (view.sticky || view.bubbles || slimy) && !perched && mb::block_contact(shell, &world) {
            b.fall = 0.0;
        }
        b.vel = shell.vel;
        b.on_ground = shell.on_ground;
        b.column = shell.column;
        b.stuck = shell.stuck;
        v.pos = shell.pos;
    }

    /// `applyEffectsFromBlocks` и мороз: урон задетых блоков.
    #[allow(clippy::too_many_arguments)]
    fn villager_contact(
        &self,
        w: &WorldView<'_>,
        id: i32,
        v: &mut Villager,
        view: env::View,
        from: [f64; 3],
        rules: &BodyRules,
        toll: &mut Toll,
    ) {
        if !v.alive() {
            return;
        }
        let old = v.body.environment;
        let mut touch = view;
        touch.magma &= v.body.on_ground;
        touch.freezing = v.has_effect(self.effect_kinds().freezing);
        if view.underfoot && v.body.on_ground {
            let p = v.pos;
            toll.cracks
                .push([p[0], p[1] - 0.2, p[2]].map(|v| v.floor() as i32));
        }
        if old.burning > 0 && rules.raining {
            let y = v.pos[1] + v.eye_height();
            let cell = [v.pos[0], y, v.pos[2]].map(|c| c.floor() as i32);
            touch.rain = w.sky_light_at(cell) == Some(15) && self.raining_in_view(w, cell);
        }
        let pulse = v
            .body
            .environment
            .contact(touch, v.tick_count.unsigned_abs(), false, false);
        if view.trigger
            && let Some(wither) = rules.wither
            && self.in_wither_rose(w, v.pos, v.size())
        {
            // `WitherRoseBlock.entityInside`: иссушение на 2 секунды.
            v.add_effect(crate::survival::Effect::plain(wither, 0, 40));
        }
        let burns = rules.fire && !v.effects.iter().any(|e| Some(e.id) == rules.fireproof);
        let moved = [0, 2]
            .iter()
            .any(|&i| (v.pos[i] - from[i]).abs() >= f64::from(0.003f32));
        for (hit, amount, source) in [
            (pulse.magma && burns, 1.0, "minecraft:hot_floor"),
            (pulse.cactus, 1.0, "minecraft:cactus"),
            (pulse.berries && moved, 1.0, "minecraft:sweet_berry_bush"),
            (
                pulse.campfire > 0.0 && burns,
                pulse.campfire,
                "minecraft:campfire",
            ),
            (pulse.fire > 0.0 && burns, pulse.fire, "minecraft:in_fire"),
            (pulse.lava && burns, 4.0, "minecraft:lava"),
            (
                pulse.freeze > 0.0 && rules.freeze,
                pulse.freeze,
                "minecraft:freeze",
            ),
        ] {
            if hit {
                toll.harms.push(Harm {
                    id,
                    amount,
                    source,
                    early: false,
                });
            }
        }
        self.sync_environment(id, old, v.body.environment, toll);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_hits_wait_for_the_cooldown() {
        let mut b = Body::default();
        assert_eq!(b.take_hit(4.0, false), Some(4.0));
        // Слабее или равный — ничего, сильнее — только разница.
        assert_eq!(b.take_hit(4.0, false), None);
        assert_eq!(b.take_hit(6.0, false), Some(2.0));
        b.invulnerable = 10;
        assert_eq!(b.take_hit(1.0, false), Some(1.0));
        assert_eq!(b.invulnerable, 20);
        // Урон `baseTick`: счётчик в этом тике уже убыл.
        b.invulnerable = 10;
        assert_eq!(b.take_hit(1.0, true), None);
        b.invulnerable = 9;
        assert_eq!(b.take_hit(1.0, true), Some(1.0));
        assert_eq!(b.invulnerable, 19);
    }

    #[test]
    fn knockback_lifts_only_from_the_ground() {
        let mut b = Body::default();
        b.knock(0.4, 1.0, 0.0);
        assert_eq!(b.vel, [-0.4, 0.0, 0.0]);
        b.on_ground = true;
        b.knock(0.4, 0.0, -2.0);
        assert_eq!(b.vel, [-0.2, 0.4, 0.4]);
        // Удар точно сверху — в случайную сторону, но той же силы.
        let mut b = Body::default();
        b.knock(0.4, 0.0, 0.0);
        assert!((b.vel[0].hypot(b.vel[2]) - 0.4).abs() < 1.0e-9);
    }
}
