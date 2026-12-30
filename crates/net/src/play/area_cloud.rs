//! Облако оседающего зелья (`AreaEffectCloud`).
//!
//! При попадании `lingering_potion` создаётся облако радиусом 3 блока на
//! 600 тиков: 10 тиков ожидания, затем эффекты применяются каждые 5 тиков,
//! повторно одной сущности — не чаще раза в 20 тиков. Радиус плавно
//! уменьшается до 0.5 и облако исчезает.

use super::*;
use chunkwake_world::nbt::{Compound, Tag};
use play::Meta;

/// `AreaEffectCloud.DEFAULT_DURATION` / `DEFAULT_WAIT_TIME` для зелья.
const DURATION: i32 = 600;
const WAIT: i32 = 10;
/// `TIME_BETWEEN_APPLICATIONS`.
const APPLY_EVERY: i32 = 5;
/// `DEFAULT_REAPPLICATION_DELAY`.
const REAPPLY: i32 = 20;
const DEFAULT_RADIUS: f32 = 3.0;
const MINIMAL_RADIUS: f32 = 0.5;
const MAXIMAL_RADIUS: f32 = 32.0;
const HEIGHT: f64 = 0.5;
/// `ThrownLingeringPotion.onHitAsPotion`: `setRadiusOnUse(-0.5)`, каждое
/// срабатывание на сущности уменьшает облако.
const RADIUS_ON_USE: f32 = -0.5;
/// Конструктор `AreaEffectCloud`: у summoned-облака `duration = -1`,
/// `waitTime = 20`, `radiusPerTick = 0`, `radiusOnUse = 0`.
const SUMMON_DURATION: i32 = -1;
const SUMMON_WAIT: i32 = 20;
/// Индексы `SynchedEntityData` для `AreaEffectCloud`.
const META_RADIUS: u8 = 8;
const META_WAITING: u8 = 9;
const META_PARTICLE: u8 = 10;
/// Дыхание дракона (`DragonSittingFlamingPhase`): радиус 5 на 200 тиков.
const DRAGON_RADIUS: f32 = 5.0;
const DRAGON_DURATION: i32 = 200;
const DRAGON_WAIT: i32 = 10;
/// `Creeper.spawnLingeringCloud`: радиус 2.5, `radiusOnUse` -0.5,
/// `waitTime` 10, `duration` 300, `potionDurationScale` 0.25.
const CREEPER_RADIUS: f32 = 2.5;
const CREEPER_DURATION: i32 = 300;
const CREEPER_WAIT: i32 = 10;
const CREEPER_DURATION_SCALE: f32 = 0.25;

#[derive(Clone, Debug)]
pub(super) struct Cloud {
    pub pos: [f64; 3],
    pub effects: Vec<survival::Effect>,
    pub radius: f32,
    pub radius_per_tick: f32,
    /// `AreaEffectCloud.duration`: `-1` без ограничения по возрасту.
    pub duration: i32,
    /// `AreaEffectCloud.waitTime`: сколько тиков облако ждёт.
    pub wait: i32,
    /// `AreaEffectCloud.reapplicationDelay`: пауза между эффектами.
    pub reapply: i32,
    pub radius_on_use: f32,
    pub duration_on_use: i32,
    pub age: i32,
    /// Ключ сущности (UUID игрока или ID моба) -> тик, до которого повторно
    /// эффект не накладывается.
    pub victims: HashMap<u128, i32>,
    /// `AreaEffectCloud.getOwner()` — дракон; по нему флакон забирает дыхание.
    pub owner_dragon: bool,
    /// Кто бросил зелье: виновник урона облака.
    pub owner: Option<u128>,
    /// `DATA_PARTICLE`: своя частица облака — номер вида и параметры; без неё
    /// облако цвета своих эффектов.
    pub particle: Option<Vec<u8>>,
}

#[chunkwake_units::own_unit]
impl Cloud {
    /// Облако оседающего зелья (`ThrownLingeringPotion.onHitAsPotion`).
    fn lingering(pos: [f64; 3], effects: Vec<survival::Effect>) -> Self {
        Self {
            pos,
            effects,
            radius: DEFAULT_RADIUS,
            radius_per_tick: -DEFAULT_RADIUS / DURATION as f32,
            duration: DURATION,
            wait: WAIT,
            reapply: REAPPLY,
            radius_on_use: RADIUS_ON_USE,
            duration_on_use: 0,
            age: 0,
            victims: HashMap::new(),
            owner_dragon: false,
            owner: None,
            particle: None,
        }
    }

    /// `/summon minecraft:area_effect_cloud`: ванильные значения конструктора.
    fn summoned(pos: [f64; 3]) -> Self {
        Self {
            pos,
            effects: Vec::new(),
            radius: DEFAULT_RADIUS,
            radius_per_tick: 0.0,
            duration: SUMMON_DURATION,
            wait: SUMMON_WAIT,
            reapply: REAPPLY,
            radius_on_use: 0.0,
            duration_on_use: 0,
            age: 0,
            victims: HashMap::new(),
            owner_dragon: false,
            owner: None,
            particle: None,
        }
    }

    /// `DragonSittingFlamingPhase`: облако дыхания дракона.
    fn dragon_breath(pos: [f64; 3], effect: Option<i32>, particle: Option<Vec<u8>>) -> Self {
        Self {
            pos,
            effects: effect
                .map(|id| survival::Effect::plain(id, 0, 1))
                .into_iter()
                .collect(),
            radius: DRAGON_RADIUS,
            radius_per_tick: -DRAGON_RADIUS / DRAGON_DURATION as f32,
            duration: DRAGON_DURATION,
            wait: DRAGON_WAIT,
            reapply: REAPPLY,
            radius_on_use: 0.0,
            duration_on_use: 0,
            age: 0,
            victims: HashMap::new(),
            owner_dragon: true,
            owner: None,
            particle,
        }
    }

    /// `DragonFireball.onHit`: радиус 3 → 7 за 600 тиков, урон II.
    fn fireball(pos: [f64; 3], effect: Option<i32>, particle: Option<Vec<u8>>) -> Self {
        Self {
            effects: effect
                .map(|id| survival::Effect::plain(id, 1, 1))
                .into_iter()
                .collect(),
            radius: 3.0,
            radius_per_tick: (7.0 - 3.0) / 600.0,
            duration: 600,
            wait: 20,
            ..Self::dragon_breath(pos, effect, particle)
        }
    }

    /// `Creeper.spawnLingeringCloud`: облако из активных эффектов крипера.
    fn creeper(pos: [f64; 3], effects: Vec<survival::Effect>) -> Self {
        Self {
            pos,
            effects: effects
                .into_iter()
                .map(|mut effect| {
                    effect.duration = scaled_duration(effect.duration, CREEPER_DURATION_SCALE);
                    effect
                })
                .collect(),
            radius: CREEPER_RADIUS,
            radius_per_tick: -CREEPER_RADIUS / CREEPER_DURATION as f32,
            duration: CREEPER_DURATION,
            wait: CREEPER_WAIT,
            reapply: REAPPLY,
            radius_on_use: RADIUS_ON_USE,
            duration_on_use: 0,
            age: 0,
            victims: HashMap::new(),
            owner_dragon: false,
            owner: None,
            particle: None,
        }
    }

    /// `AreaEffectCloud.isAlive`/`isWaiting` для флакона.
    fn alive(&self) -> bool {
        self.duration == -1 || self.age < self.wait.saturating_add(self.duration)
    }

    /// `Level.getEntitiesOfClass` по AABB облака плюс проверка
    /// `dx² + dz² <= radius²` (как в `serverTick`).
    fn contains(&self, feet: [f64; 3], size: (f64, f64)) -> bool {
        let r = f64::from(self.radius);
        let (dx, dz) = (feet[0] - self.pos[0], feet[2] - self.pos[2]);
        if dx.abs() > r + size.0 / 2.0 || dz.abs() > r + size.0 / 2.0 {
            return false;
        }
        if feet[1] >= self.pos[1] + HEIGHT || feet[1] + size.1 <= self.pos[1] {
            return false;
        }
        dx * dx + dz * dz <= r * r
    }
}

/// `MobEffectInstance.withScaledDuration`: `max(1, floor(d · scale))`,
/// у бесконечного эффекта (`-1`) длительность не трогается.
fn scaled_duration(duration: i32, scale: f32) -> i32 {
    if duration == -1 {
        return -1;
    }
    ((duration as f32 * scale).floor() as i32).max(1)
}

#[own_unit]
impl PlayPlan {
    /// `ThrownLingeringPotion.onHitAsPotion`: облако в точке попадания.
    pub(super) fn spawn_lingering(&self, extra: u32, pos: [f64; 3], owner: Option<Uuid>) {
        let effects = self.potion_effects(extra);
        if effects.is_empty() {
            return;
        }
        let id = self.next_entity_id.fetch_add(1, Ordering::Relaxed);
        if self.entity_cancelled(crate::live::Event::LingeringPotionSplash, || {
            let token = self.object_token(id, "minecraft:area_effect_cloud");
            format!("{token} {} {} {}", pos[0], pos[1], pos[2])
        }) {
            return;
        }
        let mut cloud = Cloud::lingering(pos, effects);
        cloud.owner = owner.map(|o| o.as_u128());
        self.spawn_cloud(id, cloud);
    }

    /// `Creeper.spawnLingeringCloud`: при наличии активных эффектов крипер
    /// оставляет в точке взрыва облако с их копиями.
    pub(super) fn spawn_creeper_cloud(&self, pos: [f64; 3], effects: Vec<survival::Effect>) {
        if effects.is_empty() {
            return;
        }
        let id = self.next_entity_id.fetch_add(1, Ordering::Relaxed);
        self.spawn_cloud(id, Cloud::creeper(pos, effects));
    }

    /// `DragonSittingFlamingPhase`: облако дыхания дракона на земле.
    pub(super) fn spawn_dragon_breath_cloud(&self, pos: [f64; 3]) -> i32 {
        let x = pos[0].floor() as i32;
        let z = pos[2].floor() as i32;
        // Вниз до опоры, а без неё — на высоте пасти.
        let start = pos[1].floor() as i32;
        let air = |y: i32| {
            self.block([x, y, z])
                .is_none_or(|s| self.state_name(s).ends_with("air"))
        };
        let y = (0..=start).rev().find(|&y| !air(y)).unwrap_or(start) + 1;
        let at = [pos[0], f64::from(y), pos[2]];
        let effect = self
            .survival
            .effects
            .get("minecraft:instant_damage")
            .copied();
        let particle = self.breath_particle();
        let id = self.next_entity_id.fetch_add(1, Ordering::Relaxed);
        self.spawn_cloud(id, Cloud::dragon_breath(at, effect, particle));
        id
    }

    /// `PowerParticleOption(DRAGON_BREATH, 1.0)`.
    fn breath_particle(&self) -> Option<Vec<u8>> {
        let mut w = chunkwake_protocol::Writer::new();
        w.var_int(self.particle_id("minecraft:dragon_breath")?)
            .f32(1.0);
        Some(w.buf)
    }

    /// `DragonFireball.onHit`: радиус 3 → 7 за 600 тиков, урон II.
    pub(super) fn spawn_fireball_cloud(&self, pos: [f64; 3]) -> i32 {
        let effect = self
            .survival
            .effects
            .get("minecraft:instant_damage")
            .copied();
        let particle = self.breath_particle();
        let id = self.next_entity_id.fetch_add(1, Ordering::Relaxed);
        self.spawn_cloud(id, Cloud::fireball(pos, effect, particle));
        id
    }

    /// Убрать облако (отменённое плагином).
    pub(super) fn drop_cloud(&self, id: i32) {
        self.sim().clouds.lock().unwrap().remove(&id);
        self.hub.remove_tracked(&[id]);
    }

    /// `BottleItem.use`: флакон забирает дыхание дракона (`owner` — дракон).
    pub(super) fn bottle_dragon_breath(&self, uuid: Uuid) -> bool {
        let Some((feet, _, _)) = self.player_at(uuid) else {
            return false;
        };
        let mut clouds = self.sim().clouds.lock().unwrap();
        let Some(cloud) = clouds.values_mut().find(|c| c.owner_dragon && c.alive()) else {
            return false;
        };
        // `getEntitiesOfClass` по AABB игрока, расширенному на 2 блока.
        let r = f64::from(cloud.radius);
        if (feet[0] - cloud.pos[0]).abs() > r + 2.0 + 0.3
            || (feet[2] - cloud.pos[2]).abs() > r + 2.0 + 0.3
            || feet[1] > cloud.pos[1] + 0.5 + 2.0
            || feet[1] + crate::mobs::PLAYER_SIZE.1 < cloud.pos[1] - 2.0
        {
            return false;
        }
        cloud.radius = (cloud.radius - 0.5).clamp(0.0, MAXIMAL_RADIUS);
        true
    }

    /// `/summon minecraft:area_effect_cloud`: NBT как `AreaEffectCloud.load`.
    pub(super) fn summon_cloud(&self, pos: [f64; 3], nbt: Option<&Compound>) -> Option<i32> {
        let mut cloud = Cloud::summoned(pos);
        if let Some(nbt) = nbt {
            let number = crate::play::commands::snbt::number;
            if let Some(v) = nbt.get("Radius").and_then(number) {
                cloud.radius = (v as f32).clamp(0.0, MAXIMAL_RADIUS);
            }
            if let Some(v) = nbt.get("RadiusPerTick").and_then(number) {
                cloud.radius_per_tick = v as f32;
            }
            if let Some(v) = nbt.get("RadiusOnUse").and_then(number) {
                cloud.radius_on_use = v as f32;
            }
            if let Some(v) = nbt.get("Duration").and_then(number) {
                cloud.duration = v as i32;
            }
            if let Some(v) = nbt.get("WaitTime").and_then(number) {
                cloud.wait = v as i32;
            }
            if let Some(v) = nbt.get("ReapplicationDelay").and_then(number) {
                cloud.reapply = v as i32;
            }
            if let Some(v) = nbt.get("DurationOnUse").and_then(number) {
                cloud.duration_on_use = v as i32;
            }
            if let Some(v) = nbt.get("Age").and_then(number) {
                cloud.age = v as i32;
            }
            if let Some(contents) = nbt.get("potion_contents") {
                cloud.effects = self.cloud_effects(contents);
            }
            if let Some(Tag::Compound(own)) = nbt.get("custom_particle") {
                cloud.particle = crate::play::commands::particle::plain_particle(self, own);
            }
        }
        let id = self.next_entity_id.fetch_add(1, Ordering::Relaxed);
        self.spawn_cloud(id, cloud);
        Some(id)
    }

    /// `potion_contents` в SNBT: `potion` и `custom_effects`; длительности
    /// масштабируются `potion_duration_scale` (`PotionContents.forEachEffect`).
    fn cloud_effects(&self, tag: &Tag) -> Vec<survival::Effect> {
        let Tag::Compound(contents) = tag else {
            return Vec::new();
        };
        let scale = contents
            .get("potion_duration_scale")
            .and_then(crate::play::commands::snbt::number)
            .map_or(1.0, |v| v as f32);
        let mut effects = Vec::new();
        if let Some(Tag::String(name)) = contents.get("potion") {
            let name = name.strip_prefix("minecraft:").unwrap_or(name);
            for effect in crate::potions::effects(name) {
                let Some(&id) = self.survival.effects.get(effect.effect) else {
                    continue;
                };
                effects.push(survival::Effect::plain(
                    id,
                    effect.amplifier,
                    scaled_duration(effect.duration, scale),
                ));
            }
        }
        if let Some(Tag::List(list)) = contents.get("custom_effects") {
            for tag in list {
                let Tag::Compound(e) = tag else { continue };
                let Some(Tag::String(name)) = e.get("id") else {
                    continue;
                };
                let Some(&id) = self.survival.effects.get(name) else {
                    continue;
                };
                let amplifier = match e.get("amplifier") {
                    Some(Tag::Byte(v)) => *v as u8,
                    _ => 0,
                };
                let duration = match e.get("duration") {
                    Some(Tag::Int(v)) => *v,
                    _ => 0,
                };
                if duration == 0 {
                    continue;
                }
                effects.push(survival::Effect {
                    id,
                    amplifier,
                    duration: scaled_duration(duration, scale),
                    ambient: matches!(e.get("ambient"), Some(Tag::Byte(v)) if *v != 0),
                    particles: !matches!(e.get("show_particles"), Some(Tag::Byte(v)) if *v == 0),
                    show_icon: !matches!(e.get("show_icon"), Some(Tag::Byte(v)) if *v == 0),
                    age: 0,
                });
            }
        }
        effects
    }

    /// Обратное к [`Self::summon_cloud`]; длительности уже с множителем.
    pub(super) fn cloud_nbt(&self, id: i32, cloud: &Cloud) -> Compound {
        let mut c = shared::entity_head(
            "minecraft:area_effect_cloud",
            entity_uuid(id),
            cloud.pos,
            [0.0; 3],
            (0.0, 0.0),
        );
        c.insert("Age".into(), Tag::Int(cloud.age));
        c.insert("Duration".into(), Tag::Int(cloud.duration));
        c.insert("WaitTime".into(), Tag::Int(cloud.wait));
        c.insert("ReapplicationDelay".into(), Tag::Int(cloud.reapply));
        c.insert("DurationOnUse".into(), Tag::Int(cloud.duration_on_use));
        c.insert("Radius".into(), Tag::Float(cloud.radius));
        c.insert("RadiusOnUse".into(), Tag::Float(cloud.radius_on_use));
        c.insert("RadiusPerTick".into(), Tag::Float(cloud.radius_per_tick));
        let names = &self.survival.effects;
        let effects: Vec<Tag> = cloud
            .effects
            .iter()
            .filter_map(|e| {
                let name = names.iter().find(|(_, id)| **id == e.id)?.0;
                let mut t = Compound::new();
                t.insert("id".into(), Tag::String(name.clone()));
                t.insert("amplifier".into(), Tag::Byte(e.amplifier as i8));
                t.insert("duration".into(), Tag::Int(e.duration));
                t.insert("ambient".into(), Tag::Byte(i8::from(e.ambient)));
                t.insert("show_particles".into(), Tag::Byte(i8::from(e.particles)));
                t.insert("show_icon".into(), Tag::Byte(i8::from(e.show_icon)));
                Some(Tag::Compound(t))
            })
            .collect();
        if !effects.is_empty() {
            let mut contents = Compound::new();
            contents.insert("custom_effects".into(), Tag::List(effects));
            c.insert("potion_contents".into(), Tag::Compound(contents));
        }
        c
    }

    fn spawn_cloud(&self, id: i32, cloud: Cloud) {
        let pos = cloud.pos;
        let radius = cloud.radius;
        let waiting = cloud.age < cloud.wait;
        // `AreaEffectCloud.updateParticle`: своя частица либо цвет эффектов.
        let particle = cloud.particle.clone().or_else(|| {
            let id = self.particle_id("minecraft:entity_effect")?;
            let mut w = chunkwake_protocol::Writer::new();
            w.var_int(id).i32(self.effects_color(&cloud.effects));
            Some(w.buf)
        });
        self.sim().clouds.lock().unwrap().insert(id, cloud);
        self.mark_work();
        self.hub.send(
            None,
            play::add_entity_moving(
                self.ids.add_entity,
                id,
                Uuid::from_u128(rand::random()),
                self.survival.area_cloud_entity_type,
                pos,
                [0.0; 3],
                0.0,
                0.0,
                0,
            ),
        );
        let mut fields = vec![
            (META_RADIUS, Meta::Float(radius)),
            (META_WAITING, Meta::Bool(waiting)),
        ];
        fields.extend(particle.map(|body| (META_PARTICLE, Meta::Particle(body))));
        self.hub.send(
            None,
            play::entity_meta(self.ids.set_entity_data, id, &fields),
        );
    }

    /// `AreaEffectCloudApplyEvent`: по облаку — ключи целей, оставленных
    /// плагинами. Считается до основного прохода, без замка на ответе.
    fn cloud_apply_event(
        &self,
        players: &[(Uuid, [f64; 3])],
        mobs: &[(i32, [f64; 3], (f64, f64))],
    ) -> FxHashMap<i32, FxHashSet<u128>> {
        let mut allowed = FxHashMap::default();
        if !self.wants(crate::live::Event::AreaEffectCloudApply) {
            return allowed;
        }
        let tokens: FxHashMap<i32, String> = mobs
            .iter()
            .map(|&(id, ..)| (id, self.event_entity(id)))
            .collect();
        let mut asked = Vec::new();
        for (&id, cloud) in self.sim().clouds.lock().unwrap().iter() {
            let age = cloud.age + 1;
            if age < cloud.wait || age % APPLY_EVERY != 0 || cloud.effects.is_empty() {
                continue;
            }
            let free = |key: u128| cloud.victims.get(&key).is_none_or(|until| *until <= age);
            let mut inside: Vec<(u128, String)> = players
                .iter()
                .filter(|p| cloud.contains(p.1, crate::mobs::PLAYER_SIZE) && free(p.0.as_u128()))
                .map(|p| (p.0.as_u128(), format!("P:{}", p.0)))
                .collect();
            for &(mob, feet, size) in mobs {
                let key = mob as u128 | 1 << 127;
                if cloud.contains(feet, size) && free(key) {
                    inside.push((key, tokens[&mob].clone()));
                }
            }
            if !inside.is_empty() {
                asked.push((id, inside));
            }
        }
        for (id, inside) in asked {
            let reply = self.sync_event(crate::live::Event::AreaEffectCloudApply, || {
                let tokens: Vec<&str> = inside.iter().map(|t| t.1.as_str()).collect();
                format!(
                    "{}\n{}",
                    self.object_token(id, "minecraft:area_effect_cloud"),
                    tokens.join(" ")
                )
            });
            let Some(reply) = reply.filter(|r| !r.is_empty()) else {
                continue;
            };
            let kept: FxHashSet<&str> = reply.split(' ').skip(1).collect();
            let set = inside
                .iter()
                .filter(|t| reply != "c" && kept.contains(t.1.as_str()))
                .map(|t| t.0)
                .collect();
            allowed.insert(id, set);
        }
        allowed
    }

    pub(super) fn tick_area_clouds(&self) {
        if self.sim().clouds.lock().unwrap().is_empty() {
            return;
        }
        let players: Vec<(Uuid, [f64; 3])> = self
            .hub
            .players
            .lock()
            .unwrap()
            .values()
            .filter(|p| p.collects)
            .map(|p| (p.entry.uuid, p.pos))
            .collect();
        let mut mobs: Vec<(i32, [f64; 3], (f64, f64))> = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, e)| e.mob.alive())
            .map(|(&id, e)| (id, e.mob.pos, e.mob.size()))
            .collect();
        let villagers = self.villager_marks().into_iter();
        mobs.extend(villagers.map(|(_, feet, size, id)| (id, feet, size)));
        let allowed = self.cloud_apply_event(&players, &mobs);
        let mut meta = Vec::new();
        let mut gone = Vec::new();
        let newborn = self.newborn();
        type CloudHit<T> = (T, survival::Effect, Option<u128>, [f64; 3]);
        let mut player_hits: Vec<CloudHit<Uuid>> = Vec::new();
        let mut mob_hits: Vec<CloudHit<i32>> = Vec::new();
        let simulated = self.simulated_set();
        {
            let mut clouds = self.sim().clouds.lock().unwrap();
            for (&id, cloud) in clouds.iter_mut() {
                if id >= newborn || !self.mob_is_simulated(&simulated, cloud.pos) {
                    continue;
                }
                cloud.age += 1;
                // `tickCount >= waitTime + duration` (у summoned `duration = -1`).
                if cloud.age >= cloud.wait.saturating_add(cloud.duration) {
                    gone.push(id);
                    continue;
                }
                let waiting = cloud.age < cloud.wait;
                if cloud.age == cloud.wait {
                    meta.push(play::entity_meta(
                        self.ids.set_entity_data,
                        id,
                        &[(META_WAITING, Meta::Bool(false))],
                    ));
                }
                if waiting {
                    continue;
                }
                // `radiusPerTick`: без изменения радиуса и порог 0.5 не проверяется.
                if cloud.radius_per_tick != 0.0 {
                    cloud.radius =
                        (cloud.radius + cloud.radius_per_tick).clamp(0.0, MAXIMAL_RADIUS);
                    if cloud.radius < MINIMAL_RADIUS {
                        gone.push(id);
                        continue;
                    }
                    if cloud.age % 20 == 0 {
                        meta.push(play::entity_meta(
                            self.ids.set_entity_data,
                            id,
                            &[(META_RADIUS, Meta::Float(cloud.radius))],
                        ));
                    }
                }
                if cloud.age % APPLY_EVERY != 0 {
                    continue;
                }
                cloud.victims.retain(|_, until| *until > cloud.age);
                if cloud.effects.is_empty() {
                    continue;
                }
                let mut used = false;
                for &(uuid, feet) in &players {
                    if !cloud.contains(feet, crate::mobs::PLAYER_SIZE) {
                        continue;
                    }
                    let key = uuid.as_u128();
                    if cloud.victims.contains_key(&key)
                        || allowed.get(&id).is_some_and(|set| !set.contains(&key))
                    {
                        continue;
                    }
                    cloud.victims.insert(key, cloud.age + cloud.reapply);
                    for effect in &cloud.effects {
                        player_hits.push((uuid, *effect, cloud.owner, cloud.pos));
                    }
                    used = true;
                }
                for &(mob_id, feet, size) in &mobs {
                    if !cloud.contains(feet, size) {
                        continue;
                    }
                    // Мобы не имеют UUID игрока: старший бит отделяет ключи.
                    let key = mob_id as u128 | 1 << 127;
                    if cloud.victims.contains_key(&key)
                        || allowed.get(&id).is_some_and(|set| !set.contains(&key))
                    {
                        continue;
                    }
                    cloud.victims.insert(key, cloud.age + cloud.reapply);
                    for effect in &cloud.effects {
                        mob_hits.push((mob_id, *effect, cloud.owner, cloud.pos));
                    }
                    used = true;
                }
                // Радиус и срок меняются один раз за применение, а не на цель.
                if used {
                    if cloud.radius_on_use != 0.0 {
                        cloud.radius =
                            (cloud.radius + cloud.radius_on_use).clamp(0.0, MAXIMAL_RADIUS);
                        if cloud.radius < MINIMAL_RADIUS {
                            gone.push(id);
                            continue;
                        }
                    }
                    if cloud.duration_on_use != 0 && cloud.duration != -1 {
                        cloud.duration += cloud.duration_on_use;
                        if cloud.duration <= 0 {
                            gone.push(id);
                        }
                    }
                }
            }
        }
        for packet in meta {
            self.hub.send(None, packet);
        }
        if !gone.is_empty() {
            let mut clouds = self.sim().clouds.lock().unwrap();
            for id in &gone {
                clouds.remove(id);
            }
            drop(clouds);
            self.hub
                .send(None, play::remove_entities(self.ids.remove_entities, &gone));
        }
        for (uuid, effect, owner, at) in player_hits {
            let Some(name) = self.effect_name(effect.id) else {
                continue;
            };
            match survival::instant_effect(name, effect.amplifier) {
                survival::Instant::Heal(amount) => {
                    self.push_control(
                        uuid,
                        Control::Heal(crate::potions::splash_instant_amount(amount, 0.5)),
                    );
                }
                survival::Instant::Harm(amount) => {
                    self.push_control(
                        uuid,
                        Control::Hurt(
                            crate::potions::splash_instant_amount(amount, 0.5),
                            Cause::Typed("minecraft:indirect_magic"),
                            Some(at),
                            0.0,
                            0,
                            crate::survival::Blame::owner(owner),
                        ),
                    );
                }
                survival::Instant::Eat(..) => {}
                survival::Instant::None => {
                    // `AreaEffectCloud` накладывает эффект без порога длительности,
                    // в отличие от splash-зелья.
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
        }
        for (id, effect, owner, at) in mob_hits {
            let Some(name) = self.effect_name(effect.id) else {
                continue;
            };
            let instant = survival::instant_effect(name, effect.amplifier);
            self.mob_potion_effect(id, effect, instant, 0.5, owner, Some(at));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cloud_aabb_and_radius() {
        let mut cloud = Cloud::lingering([0.0, 64.0, 0.0], Vec::new());
        // Игрок 0.6×1.8 в центре и у края круга радиуса 3.
        assert!(cloud.contains([0.0, 64.0, 0.0], crate::mobs::PLAYER_SIZE));
        assert!(cloud.contains([2.9, 64.0, 0.0], crate::mobs::PLAYER_SIZE));
        // Угол AABB вне круга, как `dx² + dz² <= radius²`.
        assert!(!cloud.contains([2.9, 64.0, 2.9], crate::mobs::PLAYER_SIZE));
        assert!(!cloud.contains([3.2, 64.0, 0.0], crate::mobs::PLAYER_SIZE));
        // Высота облака 0.5: стоящий сверху уже не задет.
        assert!(!cloud.contains([0.0, 64.5, 0.0], crate::mobs::PLAYER_SIZE));
        // Радиус уменьшается на 3/600 за тик; порог 0.5 достигается раньше
        // срока, как `AreaEffectCloud.serverTick`.
        for _ in 0..600 {
            cloud.radius += cloud.radius_per_tick;
        }
        assert!(cloud.radius < MINIMAL_RADIUS);
        assert_eq!((DURATION, WAIT, REAPPLY), (600, 10, 20));
        assert_eq!(RADIUS_ON_USE, -0.5);
    }

    #[test]
    fn dragon_breath_cloud_matches_vanilla() {
        let cloud = Cloud::dragon_breath([0.0, 64.0, 0.0], Some(7), Some(vec![35]));
        assert_eq!((cloud.radius, cloud.duration, cloud.wait), (5.0, 200, 10));
        assert!((cloud.radius_per_tick + 0.025).abs() < 1e-6);
        assert!(cloud.owner_dragon);
        assert_eq!(cloud.particle, Some(vec![35]));
        assert_eq!(cloud.effects.len(), 1);
        assert_eq!((cloud.effects[0].id, cloud.effects[0].amplifier), (7, 0));
        assert!(cloud.alive());
    }

    #[test]
    fn summoned_cloud_uses_vanilla_defaults() {
        let cloud = Cloud::summoned([0.0, 64.0, 0.0]);
        assert_eq!((cloud.duration, cloud.wait), (SUMMON_DURATION, SUMMON_WAIT));
        assert_eq!((cloud.duration, cloud.wait), (-1, 20));
        assert_eq!(cloud.reapply, REAPPLY);
        assert_eq!((cloud.radius, cloud.radius_per_tick), (3.0, 0.0));
        assert_eq!((cloud.radius_on_use, cloud.duration_on_use), (0.0, 0));
        assert!(cloud.effects.is_empty());
        // Радиус 3: точка в круге, но за его пределами — уже нет.
        assert!(cloud.contains([2.6, 64.0, 0.0], crate::mobs::PLAYER_SIZE));
        assert!(!cloud.contains([3.2, 64.0, 0.0], crate::mobs::PLAYER_SIZE));
    }

    #[test]
    fn effect_durations_scale_like_vanilla() {
        assert_eq!(scaled_duration(200, 0.5), 100);
        assert_eq!(scaled_duration(1, 0.5), 1);
        assert_eq!(scaled_duration(-1, 0.5), -1);
        assert_eq!(scaled_duration(600, 1.0), 600);
    }

    /// `Creeper.spawnLingeringCloud`: 2.5/300/10, радиус убывает на -0.5 за
    /// использование, длительности эффектов урезаны вчетверо.
    #[test]
    fn creeper_cloud_matches_vanilla() {
        let mut effect = survival::Effect::plain(7, 1, 200);
        effect.ambient = true;
        let cloud = Cloud::creeper([0.0, 64.0, 0.0], vec![effect]);
        assert_eq!((cloud.radius, cloud.duration, cloud.wait), (2.5, 300, 10));
        assert!((cloud.radius_per_tick + 2.5 / 300.0).abs() < 1e-6);
        assert_eq!(cloud.radius_on_use, -0.5);
        assert_eq!(cloud.reapply, REAPPLY);
        assert_eq!(cloud.effects.len(), 1);
        assert_eq!(cloud.effects[0].duration, 50);
        assert_eq!(cloud.effects[0].amplifier, 1);
        assert!(cloud.effects[0].ambient);
        assert!(cloud.alive());
    }
}
