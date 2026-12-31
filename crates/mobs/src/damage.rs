//! Урон и отбрасывание.

use super::*;

#[chunkwake_units::own_unit]
impl Mob {
    /// `Crackiness.GOLEM`: по ступени на каждую потерянную четверть здоровья.
    fn golem_cracks(&self) -> u8 {
        let part = self.health / self.max_health();
        match self.species {
            Species::IronGolem if part < 0.25 => 3,
            Species::IronGolem if part < 0.5 => 2,
            Species::IronGolem if part < 0.75 => 1,
            _ => 0,
        }
    }
}

/// Источник урона (`DamageSource`): откуда и кто.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Source {
    /// Точка источника: отбрасывание от неё.
    pub from: Option<[f64; 3]>,
    /// Обидчик (`lastHurtByMob`) — UUID игрока: его берёт целью `HurtByTargetGoal`.
    pub attacker: Option<u128>,
    /// Снаряд (`AbstractArrow`/`WindCharge`): визер во второй половине
    /// здоровья (`isPowered`) такой урон игнорирует.
    pub projectile: bool,
    /// Ключ `damage_type`; пусто — `generic`. Для событий плагинов ещё
    /// `poison`, `melting` и `sweep`: в реестре их нет, а у Bukkit это
    /// отдельные причины.
    pub kind: &'static str,
    /// Сущность, которая задела моба сама (снаряд, динамит).
    pub direct: Option<(i32, &'static str)>,
    /// Плагины уже ответили на этот удар (`MobDamage` до расчёта).
    pub asked: bool,
    /// Уровень `breach`: ослабляет броню цели.
    pub breach: i32,
}

/// Виды урона, после которых ваниль зовёт `EnchantmentHelper.doPostAttackEffects`:
/// удары и снаряды, но не взрывы, зелья и сами шипы.
pub fn is_strike(kind: &str) -> bool {
    matches!(
        kind.strip_prefix("minecraft:").unwrap_or(kind),
        "player_attack"
            | "sweep"
            | "mob_attack"
            | "mob_attack_no_aggro"
            | "mace_smash"
            | "spear"
            | "sting"
            | "spit"
            | "arrow"
            | "trident"
            | "mob_projectile"
            | "fireball"
            | "wither_skull"
    )
}

/// Пугает ли урон животных: `#panic_environmental_causes`, а с `foes` — весь
/// `#panic_causes`.
pub(crate) fn scares(kind: &str, foes: bool) -> bool {
    match kind.strip_prefix("minecraft:").unwrap_or(kind) {
        "cactus" | "freeze" | "hot_floor" | "sulfur_cube_hot" | "in_fire" | "lava"
        | "lightning_bolt" | "on_fire" => true,
        "arrow"
        | "dragon_breath"
        | "explosion"
        | "fireball"
        | "fireworks"
        | "indirect_magic"
        | "magic"
        | "mob_attack"
        | "mob_projectile"
        | "player_explosion"
        | "sonic_boom"
        | "sting"
        | "thrown"
        | "trident"
        | "unattributed_fireball"
        | "wind_charge"
        | "wither"
        | "wither_skull"
        | "player_attack"
        | "spear"
        | "mace_smash"
        | "sweep"
        | "poison" => foes,
        _ => false,
    }
}

/// Принятый урон, о котором плагины ещё не знают: `EntityDamageEvent` уходит
/// на следующем шаге, когда замок мобов свободен.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wound {
    pub src: Source,
    /// Урон события и сколько здоровья он снял.
    pub amount: f32,
    pub lost: f32,
    pub knock: [f64; 3],
    pub(super) invulnerable: u8,
    pub(super) last_damage: f32,
    pub(super) last_hurt_by: Option<(u128, u32)>,
    pub(super) dragon_phase: u8,
    pub(super) absorption: f32,
}

#[chunkwake_units::own_unit]
impl Wound {
    /// Отмена: отбрасывание, неуязвимость и память об обидчике — как до удара.
    pub fn undo(&self, m: &mut Mob) {
        for i in 0..3 {
            m.vel[i] -= self.knock[i];
        }
        m.invulnerable = self.invulnerable;
        m.last_damage = self.last_damage;
        m.last_hurt_by = self.last_hurt_by;
        m.dragon_phase = self.dragon_phase;
        m.absorption = self.absorption;
    }
}

/// Записывать ли раны: есть слушатели `EntityDamageEvent`.
pub static LOG_WOUNDS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[chunkwake_units::own_unit]
impl Source {
    /// Чары оружия `breach`.
    pub fn breach(mut self, level: i32) -> Self {
        self.breach = level;
        self
    }

    pub fn at(from: [f64; 3], attacker: Option<u128>) -> Self {
        Self {
            from: Some(from),
            attacker,
            ..Self::default()
        }
    }

    /// Урон среды: ключ `damage_type`.
    pub fn of(kind: &'static str) -> Self {
        Self {
            kind,
            ..Self::default()
        }
    }

    pub fn kind(self, kind: &'static str) -> Self {
        Self { kind, ..self }
    }

    pub fn via(self, direct: Option<(i32, &'static str)>) -> Self {
        Self { direct, ..self }
    }

    pub fn asked(self) -> Self {
        Self {
            asked: true,
            ..self
        }
    }

    /// Урон снарядом: `WitherBoss.hurtServer` отбрасывает его при `isPowered`.
    pub fn projectile(from: [f64; 3], attacker: Option<u128>) -> Self {
        Self {
            from: Some(from),
            attacker,
            projectile: true,
            ..Self::default()
        }
    }
}

/// Удар по мобу (`LivingEntity.hurt`): неуязвимость, отбрасывание, память об
/// обидчике и источнике (для `HurtByTargetGoal` и `PanicGoal`).
/// `None` — урон не прошёл; `Some(true)` — моб умер.
/// `LivingEntity.calculateFallDamage`: урон только за высоту сверх безопасной;
/// `on` — чем смягчил блок приземления.
pub fn fall_damage(fall: f64, safe: f32, on: crate::Landing) -> f32 {
    let extra = if on.spike { 2.5 } else { 0.0 };
    let power = fall * on.height + extra + 1.0e-6 - f64::from(safe);
    (power * f64::from(on.harm)).floor().max(0.0) as f32
}

/// `Frog.calculateFallDamage`: `super.calculateFallDamage(distance, multiplier) - 5`.
pub fn fall_damage_for(species: Species, fall: f64, safe: f32, on: crate::Landing) -> f32 {
    if species.never_falls() {
        return 0.0;
    }
    // `createBaseHorseAttributes`: `fall_damage_multiplier` 0.5.
    let on = crate::Landing {
        harm: if species.is_horse_like() {
            on.harm * 0.5
        } else {
            on.harm
        },
        ..on
    };
    let base = fall_damage(fall, safe, on);
    match species {
        Species::Frog => (base - 5.0).max(0.0),
        // `Goat.calculateFallDamage`.
        Species::Goat => (base - 10.0).max(0.0),
        _ => base,
    }
}

/// `LivingEntity.knockback(power, xd, zd)`: отбрасывание по единичному
/// направлению `(xd, zd)`; вверх — только стоя на земле.
pub fn knockback(m: &mut Mob, power: f64, xd: f64, zd: f64) {
    let power = power * (1.0 - m.knockback_resistance());
    if power <= 0.0 {
        return;
    }
    let len = (xd * xd + zd * zd).sqrt();
    if len <= 1e-4 {
        return;
    }
    m.needs_sync = true;
    let before = m.vel;
    m.vel[0] = m.vel[0] / 2.0 - xd / len * power;
    m.vel[2] = m.vel[2] / 2.0 - zd / len * power;
    if m.on_ground {
        m.vel[1] = (m.vel[1] / 2.0 + power).min(0.4);
    }
    // Прибавку заберёт `EntityKnockbackEvent` после замка мобов.
    let held = m.knock.unwrap_or_default();
    m.knock = Some(std::array::from_fn(|i| held[i] + m.vel[i] - before[i]));
}

/// `Axolotl.hurtServer`: `nextInt(3) == 0`, `nextInt(3) < damage`,
/// урон не смертельный.
pub fn axolotl_plays_dead(first: u8, second: u8, amount: f32, health: f32) -> bool {
    first.is_multiple_of(3) && f32::from(second % 3) < amount && amount < health
}

/// `Enderman.hurtServer`: снаряд (`IS_PROJECTILE`) телепортирует без урона;
/// урон от не-живого источника с шансом 9/10 тоже телепортирует, от живого —
/// нет. `roll` — `RandomSource.nextInt(10)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndermanHit {
    Deflect,
    Teleport,
    Plain,
}

pub fn enderman_hit(projectile: bool, has_attacker: bool, roll: u32) -> EndermanHit {
    if projectile {
        EndermanHit::Deflect
    } else if !has_attacker && !roll.is_multiple_of(10) {
        EndermanHit::Teleport
    } else {
        EndermanHit::Plain
    }
}

/// `WitherBoss.isPowered`: от щита отскакивают только стрелы, ветряной заряд
/// и ледяной шар.
fn repels(shot: &str) -> bool {
    matches!(
        shot,
        "minecraft:arrow"
            | "minecraft:spectral_arrow"
            | "minecraft:trident"
            | "minecraft:wind_charge"
            | "minecraft:ice_ball"
    )
}

/// Кого-то ранили в этом тике; гасит начало следующего.
pub static HURT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn hurt(m: &mut Mob, mut amount: f32, src: Source, knockback_power: f64) -> Option<bool> {
    if !m.alive() {
        return None;
    }
    // `Panda.hurtServer`: вскакивает от любого удара.
    m.set_panda_flag(PANDA_SITTING, false);
    // `Entity.isInvulnerableToBase` (`#bypasses_invulnerability`) и страж,
    // наполовину ушедший в землю.
    if (m.immune || m.warden_burrowed())
        && !matches!(
            src.kind,
            "minecraft:out_of_world" | "minecraft:generic_kill"
        )
    {
        return None;
    }
    // `Bee.hurtServer`: от удара бросает цветок.
    m.bee.pollinating = false;
    // `WitherBoss.hurtServer`: пока идёт фаза неуязвимости.
    if m.wither_invul > 0
        && !matches!(
            src.kind,
            "minecraft:out_of_world" | "minecraft:generic_kill"
        )
    {
        return None;
    }
    if m.species == Species::SulfurCube {
        if m.sulfur.fuse >= 0 {
            return None;
        }
        if m.sulfur_filled()
            && let Some(from) = src.from
            && (src.projectile || knockback_power > 0.0)
        {
            m.sulfur_hit(from, None, amount, 0.0);
            return Some(false);
        }
    }
    // `Enderman.hurtServer`: снаряд не ранит, а запускает телепорт.
    let enderman = (m.species == Species::Enderman).then(|| {
        enderman_hit(
            src.projectile && !m.passenger,
            src.attacker.is_some(),
            rand::random::<u32>() % 10,
        )
    });
    if enderman == Some(EndermanHit::Deflect) {
        m.enderman_flee(64, "INDIRECT"); // `repeatedlyTryToTeleport`
        return None;
    }
    // Удар мог и не пройти: `teleport` зовут после `super.hurtServer` всегда.
    if enderman == Some(EndermanHit::Teleport) {
        let drowns = src.kind == "minecraft:drown";
        m.enderman_flee(1, if drowns { "DROWN" } else { "CRITICAL_HIT" });
    }
    // `Armadillo.hurtServer`: в шаре урон `(amount − 1) / 2`.
    if m.species == Species::Armadillo && m.armadillo_state != ARMADILLO_IDLE {
        amount = ((amount - 1.0) / 2.0).max(0.0);
    }
    if m.species == Species::EnderDragon {
        let head = std::mem::take(&mut m.dragon_head_hit);
        amount = dragon_blow(m, &src, amount, head)?;
    }
    // `Axolotl.hurtServer`: в воде после не смертельного удара притворяется
    // мёртвым на 200 тиков (`PLAY_DEAD_TICKS`).
    if m.species == Species::Axolotl
        && !m.no_ai
        && m.in_water
        && m.axolotl_play_dead == 0
        && (src.from.is_some() || src.attacker.is_some())
        && axolotl_plays_dead(rand::random(), rand::random(), amount, m.health)
    {
        m.axolotl_play_dead = 200;
    }
    // `WitherBoss.hurtServer`: во второй половине здоровья (`isPowered`)
    // стрелы и ветряные заряды не ранят.
    if m.species == Species::Wither {
        let repelled = src.kind == "minecraft:drown"
            || src.projectile && m.wither_powered() && src.direct.is_none_or(|d| repels(d.1));
        if repelled {
            return None;
        }
        wither_hurt(m);
    }
    // `Shulker.hurtServer`: закрытая крышка (`isClosed`) не пропускает стрелы.
    if src.projectile && m.species == Species::Shulker && m.shulker_peek == 0 {
        return None;
    }
    // `Guardian.hurtServer`: замерший страж колет того, кто ударил сам.
    if matches!(m.species, Species::Guardian | Species::ElderGuardian)
        && !m.guardian_moving
        && !src.projectile
        && src.direct.is_none()
        && let Some(target) = src.attacker
        && !matches!(src.kind, "minecraft:magic" | "minecraft:thorns")
        && !src.kind.contains("explosion")
    {
        m.out.push(Out::Thorns { target });
    }
    // `Allay.hurtServer`: от своего игрока урона нет.
    if m.species == Species::Allay && m.allay_liked.is_some() && m.allay_liked == src.attacker {
        return None;
    }
    // `Breeze.deflection`: снаряды отражаются, урона нет.
    if src.projectile && m.species == Species::Breeze {
        return None;
    }
    // `Creaking.hurtServer`: пока цело сердце, удары достаются ему; без
    // сердца крикун — обычный моб.
    if m.species == Species::Creaking
        && m.creaking_home.is_some()
        && !matches!(
            src.kind,
            "minecraft:out_of_world" | "minecraft:generic_kill"
        )
    {
        // Обидчика помнят пять секунд (`resolvePlayerResponsibleForDamage`).
        let recent = |t: u32| m.tick_count.wrapping_sub(t) < 100;
        let grudge = m.last_hurt_by.filter(|h| recent(h.1)).map(|h| h.0);
        let by = src.attacker.or(grudge);
        let blamed = by.is_some() || src.projectile;
        if !blamed || m.creaking_tearing > 0 || m.tick_count < m.creaking_shrug {
            return None;
        }
        m.creaking_shrug = m.tick_count + 8;
        if let Some(by) = src.attacker {
            m.last_hurt_by = Some((by, m.tick_count));
        }
        m.out.push(Out::CreakingStruck { by });
        return Some(false);
    }
    if !HURT.load(std::sync::atomic::Ordering::Relaxed) {
        HURT.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    // `EndCrystal.hurtServer`: любой удар, кроме драконьего, уничтожает.
    if m.species == Species::EndCrystal {
        if src.direct.is_some_and(|d| d.1 == "minecraft:ender_dragon") {
            return None;
        }
        amount = amount.max(m.health);
    }
    let mut wound = Wound {
        src,
        amount: 0.0,
        lost: 0.0,
        knock: m.vel,
        invulnerable: m.invulnerable,
        last_damage: m.last_damage,
        last_hurt_by: m.last_hurt_by,
        dragon_phase: m.dragon_phase,
        absorption: m.absorption,
    };
    // `#bypasses_cooldown`.
    let through = src.kind == "minecraft:generic_kill";
    let dealt = if m.invulnerable > m.invulnerable_duration / 2 && !through {
        if amount <= m.last_damage {
            return None;
        }
        amount - m.last_damage
    } else {
        m.invulnerable = m.invulnerable_duration;
        m.impact = Some(src);
        amount
    };
    m.last_damage = amount;
    wound.amount = dealt;
    // Поглощение списывается раньше здоровья (`actuallyHurt`).
    let mut taken = m.absorb(dealt, &src);
    let soaked = taken.min(m.absorption.max(0.0));
    m.absorption -= soaked;
    taken -= soaked;
    wound.lost = m.health.min(taken);
    let cracks = m.golem_cracks();
    m.health = (m.health - taken).max(0.0);
    if m.health <= 0.0 {
        m.killing = Some(src);
    }
    // `IronGolem.hurtServer`: на теле прибавилось трещин.
    if m.golem_cracks() != cracks {
        m.out
            .push(goals::Out::Sound("minecraft:entity.iron_golem.damage", 1.0));
    }
    if dealt > 0.0 {
        // `Mob.playHurtSound` → `resetAmbientSoundTime`: таймер ambient
        // откатывается на `-getAmbientSoundInterval()`.
        m.ambient = -m.ambient_interval();
    }
    if m.species == Species::CopperGolem && dealt > 0.0 {
        // `CopperGolem.actuallyHurt`: урон сбрасывает задачу в IDLE.
        m.golem_state = GOLEM_STATE_IDLE;
    }
    if m.species == Species::Warden && dealt > 0.0 && !m.no_ai {
        // `Warden.hurtServer`: `ANGRY (80) + 20` обидчику; при прямом ударе
        // или ближе 5 блоков сразу ставит его целью (`setAttackTarget`).
        if let Some(attacker) = src.attacker {
            m.warden_increase_anger(attacker, 100);
            let direct = !src.projectile;
            let close = src.from.is_some_and(|f| dist2(f, m.pos) <= 25.0);
            if m.target.is_none() && (direct || close) {
                m.target = Some(attacker);
                m.sonic_cooldown = 200;
                m.warden_roar_target = None;
                m.warden_roar_remaining = 0;
                m.pose = POSE_STANDING;
            }
        }
    }
    // `Shulker.hurtServer`: ниже половины здоровья 1/4 ударов переносит моба.
    if m.species == Species::Shulker
        && dealt > 0.0
        && m.health < m.max_health() / 2.0
        && rand::random::<u32>().is_multiple_of(4)
    {
        m.shulker_teleport = true;
    } else if m.species == Species::Shulker
        && dealt > 0.0
        && m.shulker_peek > 0
        && src
            .direct
            .is_some_and(|d| d.1 == "minecraft:shulker_bullet")
    {
        // `Shulker.hurtServer`: иначе снаряд шалкера — `hitByShulkerBullet`.
        m.shulker_hit = true;
    }
    // `AbstractHorse.hurtServer`: каждый третий удар поднимает на дыбы.
    if m.species.is_horse_like() && rand::random::<u32>().is_multiple_of(3) {
        m.horse_rear();
    }
    // `Bat.hurtServer`: удар будит.
    if m.species == Species::Bat && m.bat_resting {
        m.bat_disturbed = true;
    }
    // `Silverfish.hurtServer` → `SilverfishWakeUpFriendsGoal.notifyHurt`.
    if m.species == Species::Silverfish && dealt > 0.0 {
        m.silverfish_wake = 20;
    }
    // `Camel.actuallyHurt` → `standUpInstantly`.
    if m.species.is_camel() && dealt > 0.0 {
        m.camel_stand_now();
    }
    // `Squid.hurtServer` отвечает «ударили», только если есть обидчик:
    // от падения и лавы `GlowSquid` не гаснет.
    if matches!(m.species, Species::Squid | Species::GlowSquid)
        && (src.attacker.is_some() || m.last_hurt_by.is_some())
    {
        if m.species == Species::GlowSquid {
            m.glow_dark = 100;
        }
        m.out.push(Out::Ink);
    }
    m.no_action = 0;
    m.last_damage_kind = src.kind;
    m.last_damage_source = Some((m.tick_count, src.from.is_some()));
    if let Some(a) = src.attacker {
        m.last_hurt_by = Some((a, m.tick_count));
        if is_strike(src.kind) {
            m.strikes.push((a, src.direct.is_none() && !src.projectile));
        }
        // `AbstractNautilus.hurtServer` → `NautilusAi.setAngerTarget`:
        // принятый урон живым обидчиком запоминается на 400 тиков (`ANGRY_AT`).
        if m.species.is_nautilus() && dealt > 0.0 && a != m.uuid && !(m.tamed && m.owner == Some(a))
        {
            m.nautilus_angry_at = Some(a);
            m.nautilus_anger_ttl = 400;
        }
        // `Zombie.hurtServer`: на сложной сложности зомби может позвать
        // подкрепление; саму проверку уровня делает обработчик `Out`.
        if dealt > 0.0
            && matches!(
                m.species,
                Species::Zombie
                    | Species::Husk
                    | Species::Drowned
                    | Species::ZombieVillager
                    | Species::Frostbite
            )
            && rand::random::<f64>() < m.reinforcement_chance
        {
            m.out.push(Out::Reinforce { attacker: a });
        }
    }
    // `EnderDragon.knockback`: сидящего не отбросить.
    let rooted = m.species == Species::EnderDragon && dragon_sits(m.dragon_phase);
    if let Some(from) = src.from.filter(|_| !rooted) {
        knockback(m, knockback_power, from[0] - m.pos[0], from[2] - m.pos[2]);
    }
    if m.species == Species::EnderDragon && m.health > 0.0 {
        dragon_hurt(m, wound.lost);
    }
    if !src.asked && dealt > 0.0 && LOG_WOUNDS.load(std::sync::atomic::Ordering::Relaxed) {
        wound.knock = std::array::from_fn(|i| m.vel[i] - wound.knock[i]);
        m.wounds.push(wound);
    }
    if m.health <= 0.0 {
        // `EnderDragon.handleKillingBlow`: если не сидит (`isSitting`),
        // дракон остаётся с 1 HP и уходит в `DYING`, чтобы долететь до подиума.
        if m.species == Species::EnderDragon && !dragon_sits(m.dragon_phase) {
            m.health = 1.0;
            dragon_begin(m, DRAGON_DYING);
            return Some(false);
        }
        m.death_time = 1;
        m.just_died = 1;
        return Some(true);
    }
    Some(false)
}
