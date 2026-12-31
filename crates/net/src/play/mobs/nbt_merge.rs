//! `/data merge` и чтение NBT существующего моба.

use super::*;

/// Остальное состояние вида — те же ключи, что читает `mob_from_nbt`; нет
/// ключа — поле остаётся как было.
pub(super) fn merge_species_state(m: &mut Mob, nbt: &Compound) {
    let num = |k: &str| nbt.get(k).and_then(crate::play::commands::snbt::number);
    let int = |k: &str| num(k).map(|v| v as i32);
    let flag = |k: &str| num(k).map(|v| v != 0.0);
    if let Some(v) = num("AbsorptionAmount") {
        m.absorption = (v as f32).max(0.0);
    }
    if let Some(v) = flag("FromBucket") {
        m.from_bucket = v;
    }
    let tracker = match m.species {
        s if drowns(s) => Some(("InWaterTime", "DrownedConversionTime")),
        Species::Skeleton => Some(("FreezingTime", "StrayConversionTime")),
        _ => None,
    };
    if let Some((affliction, conversion)) = tracker {
        if let Some(v) = int(affliction) {
            m.husk_water_time = v;
        }
        if let Some(v) = int(conversion) {
            m.husk_conversion_time = v.max(-1);
        }
    }
    if freezes_over(m.species) {
        if let Some(v) = int("FreezingTime") {
            m.freezing_time = v;
        }
        if let Some(v) = int("FrostbiteConversionTime") {
            m.freezing_conversion = v.max(-1);
        }
    }
    match m.species {
        Species::EndCrystal => {
            if let Some(Tag::IntArray(p)) = nbt.get("beam_target") {
                m.crystal_beam = <[i32; 3]>::try_from(p.as_slice()).ok();
            }
            if let Some(v) = flag("ShowBottom") {
                m.crystal_no_bottom = !v;
            }
        }
        Species::Wither => {
            if let Some(v) = int("Invul") {
                m.wither_invul = v.max(0);
            }
        }
        Species::Bat => {
            if let Some(v) = int("BatFlags") {
                m.bat_resting = v & 1 != 0;
            }
        }
        Species::Vex => {
            if let Some(v) = int("life_ticks") {
                m.limited_life = v.max(1);
            }
        }
        Species::Dolphin => {
            if let Some(v) = int("GotFish") {
                m.got_fish = v != 0;
            }
            if let Some(v) = int("Moistness") {
                m.moistness = v;
            }
        }
        Species::Shulker => {
            if let Some(v) = int("AttachFace") {
                m.shulker_attach = v.clamp(0, 5) as u8;
            }
            if let Some(v) = int("Peek") {
                m.shulker_peek = v.clamp(0, 100) as u8;
            }
        }
        Species::Endermite => {
            if let Some(v) = int("Lifetime") {
                m.endermite_life = v.max(0);
            }
        }
        Species::Hoglin | Species::Piglin | Species::PiglinBrute => {
            if let Some(v) = int("TimeInOverworld") {
                m.hoglin_overworld_time = v.max(0);
            }
            if let Some(v) = flag("IsImmuneToZombification") {
                m.immune_to_zombification = v;
            }
        }
        Species::SnowGolem => {
            if let Some(v) = flag("Pumpkin") {
                m.has_pumpkin = v;
            }
        }
        Species::IronGolem => {
            if let Some(v) = flag("PlayerCreated") {
                m.player_created = v;
            }
        }
        Species::Evoker | Species::Illusioner => {
            if let Some(v) = int("SpellTicks") {
                m.spell_cast = v.max(0) as u32;
            }
        }
        _ => {}
    }
    if m.species.is_raider()
        && let Some(Tag::IntArray(t)) = nbt.get("patrol_target")
        && let [x, y, z] = t[..]
    {
        m.patrol_target = Some([x, y, z]);
    }
}

#[own_unit]
impl PlayPlan {
    /// Поля мобов из NBT: `/summon <entity> <pos> <nbt>` и
    /// `/data merge entity`. Повторяет `LivingEntity.readAdditionalSaveData`
    /// и `Mob.readAdditionalSaveData`: `Pos`/`Rotation` применяет вызывающий.
    /// Возвращает изменённые слоты снаряжения для `set_equipment`.
    pub(in crate::play) fn apply_mob_nbt(
        &self,
        m: &mut Mob,
        nbt: &Compound,
    ) -> Vec<(u8, Option<Stack>)> {
        if let Some(Tag::IntArray(u)) = nbt.get("UUID")
            && u.len() == 4
        {
            m.uuid = u.iter().fold(0u128, |acc, &w| acc << 32 | w as u32 as u128);
        }
        if m.species.is_cube()
            && let Some(Tag::Int(size)) = nbt.get("Size")
        {
            // `Slime.readAdditionalSaveData`: `setSize(Size + 1, false)`.
            m.set_size(size.saturating_add(1), false);
            if let Some(Tag::Byte(on_ground)) = nbt.get("wasOnGround") {
                m.was_on_ground = *on_ground != 0;
            }
        }
        // Атрибуты раньше здоровья: `Health` ограничен новым `max_health`.
        if matches!(nbt.get("attributes"), Some(Tag::List(_))) {
            load_mob_attributes(m, nbt);
        }
        if let Some(health) = nbt
            .get("Health")
            .and_then(crate::play::commands::snbt::number)
        {
            m.health = (health as f32).clamp(0.0, m.max_health());
        }
        if let Some(name) = nbt.get("CustomName") {
            m.custom_name = Some(custom_name_text(name));
        }
        if m.species == Species::Vindicator {
            if let Some(Tag::Byte(johnny)) = nbt.get("Johnny") {
                m.vindicator_johnny = *johnny != 0;
            }
            if m.custom_name.as_deref() == Some("Johnny") {
                m.vindicator_johnny = true;
            }
        }
        if m.species.has_baby_flag()
            && let Some(Tag::Byte(baby)) = nbt.get("IsBaby")
        {
            m.age = if *baby != 0 { mb::BABY_AGE } else { 0 };
        }
        if let Some(age) = nbt.get("Age").and_then(Tag::as_i64) {
            m.age = age as i32;
        }
        read_nautilus(m, nbt);
        read_home(m, nbt);
        if let Some(love) = nbt.get("InLove").and_then(Tag::as_i64) {
            m.love = love as i32;
        }
        if let Some(Tag::Byte(persistent)) = nbt.get("PersistenceRequired") {
            m.persistent = *persistent != 0;
        }
        if nbt.contains_key("DeathLootTable") {
            m.loot_table = loot_table_key(nbt);
        }
        if let Some(Tag::Byte(no_ai)) = nbt.get("NoAI")
            && m.mannequin.is_none()
        {
            m.no_ai = *no_ai != 0;
        }
        if let Some(Tag::Byte(no_gravity)) = nbt.get("NoGravity") {
            m.no_gravity = *no_gravity != 0;
        }
        if m.species == Species::Piglin
            && let Some(Tag::Byte(cannot_hunt)) = nbt.get("CannotHunt")
        {
            m.piglin_cannot_hunt = *cannot_hunt != 0;
        }
        if m.species == Species::Hoglin
            && let Some(Tag::Byte(cannot_be_hunted)) = nbt.get("CannotBeHunted")
        {
            m.hoglin_cannot_be_hunted = *cannot_be_hunted != 0;
        }
        if m.species == Species::Armadillo {
            if let Some(Tag::String(state)) = nbt.get("state") {
                m.armadillo_state = crate::mobs::armadillo_state_from_name(state);
            }
            if let Some(time) = nbt
                .get("scute_time")
                .and_then(crate::play::commands::snbt::number)
            {
                m.armadillo_scute_time = time as i32;
            }
        }
        if m.species == Species::Sheep {
            if let Some(Tag::Byte(color)) = nbt.get("Color") {
                m.color = (*color as u8) & 15;
            }
            if let Some(Tag::Byte(sheared)) = nbt.get("Sheared") {
                m.sheared = *sheared != 0;
            }
        }
        if m.species == Species::Phantom {
            phantom_merge_nbt(m, nbt);
        }
        if m.species == Species::EnderDragon
            && let Some(phase) = super::nbt::dragon_phase_of(nbt)
        {
            m.dragon_phase = phase;
        }
        if m.species == Species::Ravager {
            if let Some(v) = nbt
                .get("AttackTick")
                .and_then(crate::play::commands::snbt::number)
            {
                m.ravager_attack_tick = v as i32;
            }
            if let Some(v) = nbt
                .get("StunTick")
                .and_then(crate::play::commands::snbt::number)
            {
                m.ravager_stun_tick = v as i32;
            }
            if let Some(v) = nbt
                .get("RoarTick")
                .and_then(crate::play::commands::snbt::number)
            {
                m.ravager_roar_tick = v as i32;
            }
        }
        if m.species == Species::Ocelot
            && let Some(Tag::Byte(trusting)) = nbt.get("Trusting")
        {
            m.ocelot_trusting = *trusting != 0;
        }
        if m.species.is_camel() {
            if m.species == Species::CamelHusk {
                m.age = 0;
                m.love = 0;
            }
            m.camel_last_pose_tick = match nbt.get("LastPoseTick") {
                Some(Tag::Long(v)) => *v,
                Some(Tag::Int(v)) => i64::from(*v),
                _ => m.camel_last_pose_tick,
            };
        }
        if matches!(
            m.species,
            Species::Horse
                | Species::Donkey
                | Species::Mule
                | Species::SkeletonHorse
                | Species::Llama
                | Species::TraderLlama
        ) {
            if m.species == Species::Horse
                && let Some(Tag::Int(v)) = nbt.get("Variant")
            {
                m.horse_variant = (*v & 0xFF) as u8;
                m.horse_markings = ((*v >> 8) & 0xFF) as u8;
            }
            if matches!(m.species, Species::Llama | Species::TraderLlama) {
                if let Some(Tag::Int(v)) = nbt.get("Variant") {
                    m.llama_variant = (*v as u8).min(3);
                }
                if let Some(Tag::Int(v)) = nbt.get("Strength") {
                    m.llama_strength = (*v).clamp(1, 5) as u8;
                }
            }
            if let Some(t) = nbt.get("Temper").and_then(Tag::as_i64) {
                m.horse_temper = (t as i32).clamp(0, 100);
            }
            if let Some(Tag::Byte(bred)) = nbt.get("Bred") {
                m.horse_bred = *bred != 0;
            }
            if let Some(Tag::Byte(eating)) = nbt.get("EatingHaystack") {
                m.horse_eating = *eating != 0;
            }
            let mut attrs = false;
            if let Some(Tag::List(list)) = nbt.get("attributes") {
                for tag in list {
                    let Tag::Compound(a) = tag else { continue };
                    let (Some(Tag::String(id)), Some(base)) = (
                        a.get("id"),
                        a.get("base").and_then(crate::play::commands::snbt::number),
                    ) else {
                        continue;
                    };
                    match id.as_str() {
                        "minecraft:max_health" => {
                            m.horse_health = (base as f32).max(1.0);
                            attrs = true;
                        }
                        "minecraft:movement_speed" => {
                            m.horse_speed = base.max(0.0);
                            attrs = true;
                        }
                        "minecraft:jump_strength" => {
                            m.horse_jump = base.max(0.0);
                            attrs = true;
                        }
                        _ => {}
                    }
                }
            }
            if attrs {
                m.health = match nbt
                    .get("Health")
                    .and_then(crate::play::commands::snbt::number)
                {
                    Some(h) => (h as f32).clamp(0.0, m.max_health()),
                    None => m.max_health(),
                };
            }
        }
        if m.species == Species::SkeletonHorse {
            if let Some(Tag::Byte(trap)) = nbt.get("SkeletonTrap") {
                m.skeleton_trap = *trap != 0;
            }
            if let Some(t) = nbt.get("SkeletonTrapTime").and_then(Tag::as_i64) {
                m.skeleton_trap_time = t.max(0) as i32;
            }
        }
        if m.species == Species::TraderLlama
            && let Some(t) = nbt.get("DespawnDelay").and_then(Tag::as_i64)
        {
            m.trader_despawn_delay = t as i32;
        }
        if let Some(Tag::Byte(locked)) = nbt.get("AgeLocked") {
            m.age_locked = *locked != 0;
        }
        if m.species == Species::Allay {
            let cool = match nbt.get("DuplicationCooldown") {
                Some(Tag::Long(v)) => Some(*v),
                Some(Tag::Int(v)) => Some(i64::from(*v)),
                _ => None,
            };
            if let Some(cool) = cool {
                m.allay_duplication_cooldown = cool;
                m.allay_can_duplicate = cool <= 0;
            }
        }
        if m.species == Species::Turtle {
            if let Some(Tag::IntArray(a)) = nbt.get("home_pos")
                && a.len() == 3
            {
                m.turtle_home = Some([a[0], a[1], a[2]]);
            }
            if let Some(Tag::Byte(egg)) = nbt.get("has_egg") {
                m.turtle_has_egg = *egg != 0;
            }
        }
        if m.species == Species::Warden && nbt.get("anger").is_some() {
            m.warden_anger = warden_anger_from_nbt(nbt);
            m.warden_highest_anger = m.warden_anger.iter().map(|(_, a)| *a).max().unwrap_or(0);
        }
        if m.species == Species::Frog
            && let Some(Tag::String(variant)) = nbt.get("variant")
        {
            m.frog_variant = crate::mobs::frog_variant_from_name(variant);
        }
        if m.species == Species::Panda {
            if let Some(Tag::String(gene)) = nbt.get("MainGene") {
                m.panda_main_gene = crate::mobs::panda_gene_from_name(gene);
            }
            if let Some(Tag::String(gene)) = nbt.get("HiddenGene") {
                m.panda_hidden_gene = crate::mobs::panda_gene_from_name(gene);
            }
        }
        if m.species == Species::Goat {
            if let Some(Tag::Byte(on)) = nbt.get("IsScreamingGoat") {
                m.goat_screaming = *on != 0;
            }
            if let Some(Tag::Byte(on)) = nbt.get("HasLeftHorn") {
                m.goat_left_horn = *on != 0;
            }
            if let Some(Tag::Byte(on)) = nbt.get("HasRightHorn") {
                m.goat_right_horn = *on != 0;
            }
        }
        if m.species == Species::Fox {
            if let Some(Tag::String(kind)) = nbt.get("Type") {
                m.fox_variant = crate::mobs::fox_variant_from_name(kind);
            }
            if let Some(Tag::Byte(on)) = nbt.get("Sleeping") {
                m.set_fox_flag(crate::mobs::FOX_SLEEPING, *on != 0);
            }
            if let Some(Tag::Byte(on)) = nbt.get("Sitting") {
                m.set_fox_flag(crate::mobs::FOX_SITTING, *on != 0);
            }
            if let Some(Tag::Byte(on)) = nbt.get("Crouching") {
                m.set_fox_flag(crate::mobs::FOX_CROUCHING, *on != 0);
            }
            if let Some(Tag::List(list)) = nbt.get("Trusted") {
                m.fox_trusted = [None, None];
                for tag in list {
                    if let Tag::IntArray(a) = tag
                        && let Some(u) = ints_uuid(a)
                    {
                        m.fox_trust(u);
                    }
                }
            }
        }
        super::nbt::read_steering(m, nbt);
        if nbt
            .keys()
            .any(|k| k.starts_with("anger") || k == "angry_at" || k == "AngerTime")
        {
            super::nbt::read_anger(m, nbt);
        }
        if m.species == Species::Bee {
            if let Some(Tag::Byte(nectar)) = nbt.get("HasNectar") {
                m.has_nectar = *nectar != 0;
            }
            if let Some(Tag::Byte(stung)) = nbt.get("HasStung") {
                m.has_stung = *stung != 0;
            }
            if let Some(Tag::IntArray(a)) = nbt.get("HivePos")
                && a.len() == 3
            {
                m.hive_pos = Some([a[0], a[1], a[2]]);
            }
            if let Some(crops) = nbt.get("CropsGrownSincePollination").and_then(Tag::as_i64) {
                m.crops_grown = crops.clamp(0, 10) as u8;
            }
        }
        if m.species == Species::ZombieVillager {
            if let Some(Tag::Compound(data)) = nbt.get("VillagerData") {
                if let Some(Tag::String(kind)) = data.get("type") {
                    m.villager_kind.clone_from(kind);
                }
                if let Some(Tag::String(profession)) = data.get("profession") {
                    m.villager_profession.clone_from(profession);
                }
                if let Some(level) = data.get("level").and_then(Tag::as_i64) {
                    m.villager_level = (level as i32).clamp(1, 5);
                }
            }
            if let Some(xp) = nbt.get("Xp").and_then(Tag::as_i64) {
                m.villager_xp = xp.max(0) as i32;
            }
            m.villager_offers_nbt = nbt.get("Offers").cloned();
            m.villager_gossips_nbt = nbt.get("Gossips").cloned();
            if let Some(t) = nbt.get("ConversionTime").and_then(Tag::as_i64) {
                m.conversion_time = t.max(0) as i32;
                super::nbt::resume_cure(m, &self.survival.effects);
            }
            if let Some(Tag::IntArray(a)) = nbt.get("ConversionPlayer")
                && a.len() == 4
            {
                m.conversion_starter =
                    Some(a.iter().fold(0u128, |acc, &v| acc << 32 | v as u32 as u128));
            }
        }
        if m.species == Species::TropicalFish
            && let Some(variant) = nbt.get("Variant").and_then(Tag::as_i64)
        {
            m.tropical_variant = variant as i32;
        }
        if m.species == Species::CopperGolem {
            // `getLongOr`: принимаем любое число (`1`, `1L`, ...).
            if let Some(age) = nbt
                .get("next_weather_age")
                .and_then(crate::play::commands::snbt::number)
            {
                m.next_weather_age = age as i64;
            }
            if let Some(Tag::String(state)) = nbt.get("weather_state")
                && let Some(state) = crate::mobs::WeatherState::from_name(state)
            {
                m.weather_state = state;
            }
        }
        if let Some(Tag::Compound(l)) = nbt.get("leash")
            && let Some(leash) = crate::leash::from_nbt(l)
        {
            m.leash = Some(leash);
        }
        if let Some(Tag::Byte(tame)) = nbt.get("Tame") {
            m.tamed = *tame != 0;
        }
        if let Some(Tag::Byte(left)) = nbt.get("LeftHanded") {
            m.left_handed = *left != 0;
        }
        match m.species {
            Species::Rabbit => {
                if let Some(kind) = nbt.get("RabbitType").and_then(Tag::as_i64) {
                    m.set_rabbit_variant(mb::rabbit_variant_from_id(kind as i32));
                }
            }
            Species::Axolotl => {
                if let Some(kind) = nbt.get("Variant").and_then(Tag::as_i64) {
                    m.axolotl_variant = kind.clamp(0, 4) as u8;
                }
            }
            Species::Salmon => {
                if let Some(size) = nbt.get("type").and_then(Tag::as_str) {
                    m.salmon_size = mb::salmon_size_from_name(size);
                }
            }
            _ => {}
        }
        if m.species == Species::Rabbit
            && let Some(Tag::Int(v)) = nbt.get("MoreCarrotTicks")
        {
            m.more_carrot_ticks = *v;
        }
        if m.species == Species::Mooshroom {
            if let Some(Tag::String(kind)) = nbt.get("Type") {
                m.mooshroom_brown = kind == "brown";
            }
            // Пустой список убирает эффект.
            if let Some(Tag::List(list)) = nbt.get("stew_effects")
                && list.is_empty()
            {
                m.mooshroom_stew_effect = None;
            }
            if let Some(Tag::List(list)) = nbt.get("stew_effects")
                && let Some(Tag::Compound(e)) = list.first()
                && let Some(Tag::String(name)) = e.get("id")
                && let Some(&id) = self.survival.effects.get(name)
            {
                let duration = e
                    .get("duration")
                    .and_then(crate::play::commands::snbt::number)
                    .unwrap_or(160.0) as i32;
                m.mooshroom_stew_effect = Some((id, duration));
            }
        }
        if let Some(Tag::IntArray(a)) = nbt.get("Owner")
            && a.len() == 4
        {
            m.owner = Some(a.iter().fold(0u128, |acc, &v| acc << 32 | v as u32 as u128));
            // `TamableAnimal.readAdditionalSaveData`: с хозяином — ручной.
            m.tamed |= matches!(
                m.species,
                Species::Wolf
                    | Species::Cat
                    | Species::Parrot
                    | Species::Nautilus
                    | Species::ZombieNautilus
            );
        }
        if let Some(Tag::Byte(sitting)) = nbt.get("Sitting") {
            m.sitting = *sitting != 0;
        }
        if m.species == Species::Cat {
            if let Some(Tag::String(variant)) = nbt.get("variant")
                && let Some(id) = mb::cat_variant_from_name(variant)
            {
                m.cat_variant = id;
            }
            if let Some(Tag::String(variant)) = nbt.get("sound_variant")
                && let Some(id) = mb::cat_sound_variant_from_name(variant)
            {
                m.cat_sound_variant = id;
            }
            if let Some(collar) = nbt
                .get("CollarColor")
                .and_then(crate::play::commands::snbt::number)
            {
                m.cat_collar = collar.clamp(0.0, 15.0) as u8;
            }
        }
        if m.species == Species::Wolf {
            if let Some(Tag::String(variant)) = nbt.get("variant")
                && let Some(id) = mb::wolf_variant_from_name(variant)
            {
                m.wolf_variant = id;
            }
            if let Some(Tag::String(variant)) = nbt.get("sound_variant")
                && let Some(id) = mb::wolf_sound_variant_from_name(variant)
            {
                m.wolf_sound_variant = id;
            }
            if let Some(collar) = nbt
                .get("CollarColor")
                .and_then(crate::play::commands::snbt::number)
            {
                m.wolf_collar = collar.clamp(0.0, 15.0) as u8;
            }
        }
        if m.species == Species::Parrot
            && let Some(variant) = nbt
                .get("Variant")
                .and_then(crate::play::commands::snbt::number)
        {
            m.parrot_variant = mb::parrot_variant_by_id(variant as i32);
        }
        if m.species.is_raider() {
            if let Some(Tag::Int(wave)) = nbt.get("Wave") {
                m.raider_wave = *wave;
            }
            if let Some(Tag::Byte(can_join)) = nbt.get("CanJoinRaid") {
                m.raider_can_join = *can_join != 0;
            }
            if let Some(Tag::Int(raid_id)) = nbt.get("RaidId") {
                m.raider_raid_id = Some(*raid_id);
                self.keep_known_raid(m);
            }
            if let Some(Tag::Byte(patrolling)) = nbt.get("Patrolling") {
                m.patrolling = *patrolling != 0;
            }
            if let Some(Tag::Byte(leader)) = nbt.get("PatrolLeader") {
                m.patrol_leader = *leader != 0;
            }
        }
        if matches!(m.species, Species::Cow | Species::Pig | Species::Chicken) {
            if let Some(Tag::String(variant)) = nbt.get("variant") {
                match m.species {
                    Species::Cow => {
                        if let Some(id) = mb::cow_variant_from_name(variant) {
                            m.cow_variant = id;
                        }
                    }
                    Species::Pig => {
                        if let Some(id) = mb::pig_variant_from_name(variant) {
                            m.pig_variant = id;
                        }
                    }
                    _ => {
                        if let Some(id) = mb::chicken_variant_from_name(variant) {
                            m.chicken_variant = id;
                        }
                    }
                }
            }
            if let Some(Tag::String(sound)) = nbt.get("sound_variant") {
                match m.species {
                    Species::Cow => {
                        if let Some(id) = mb::cow_sound_variant_from_name(sound) {
                            m.cow_sound_variant = id;
                        }
                    }
                    Species::Pig => {
                        if let Some(id) = mb::pig_sound_variant_from_name(sound) {
                            m.pig_sound_variant = id;
                        }
                    }
                    _ => {
                        if let Some(id) = mb::chicken_sound_variant_from_name(sound) {
                            m.chicken_sound_variant = id;
                        }
                    }
                }
            }
        }
        if matches!(
            m.species,
            Species::Donkey | Species::Mule | Species::Llama | Species::TraderLlama
        ) && let Some(Tag::Byte(chest)) = nbt.get("ChestedHorse")
        {
            m.chested = *chest != 0;
        }
        if matches!(
            m.species,
            Species::Donkey | Species::Mule | Species::Llama | Species::TraderLlama
        ) && m.chested
            && let Some(Tag::List(list)) = nbt.get("Items")
        {
            for t in list {
                let Some(slot) = t.as_compound() else {
                    continue;
                };
                let index = slot.get("Slot").and_then(Tag::as_i64).unwrap_or(-1);
                if let Some(dst) = m
                    .chest_items
                    .get_mut(usize::try_from(index).unwrap_or(usize::MAX))
                {
                    *dst = crate::stack_nbt::from_nbt(slot, |n| self.item_id(n));
                }
            }
        }
        if matches!(
            m.species,
            Species::Zombie
                | Species::ZombieVillager
                | Species::Drowned
                | Species::Husk
                | Species::Frostbite
                | Species::ZombifiedPiglin
        ) && let Some(Tag::Byte(breaks)) = nbt.get("CanBreakDoors")
        {
            m.can_break_doors = *breaks != 0;
        }
        if m.species.is_zombie_like()
            && let Some(Tag::Byte(loot)) = nbt.get("CanPickUpLoot")
        {
            m.can_pick_up_loot = *loot != 0;
        }
        if m.species == Species::Chicken {
            if let Some(Tag::Byte(jockey)) = nbt.get("IsChickenJockey") {
                m.chicken_jockey = *jockey != 0;
            }
            if let Some(eggs) = nbt
                .get("EggLayTime")
                .and_then(crate::play::commands::snbt::number)
            {
                m.egg_time = eggs as i32;
            }
        }
        // `active_effects` заменяет список целиком (`readAdditionalSaveData`).
        if nbt.contains_key("active_effects") {
            m.effects.clear();
            for effect in effects_from_nbt(nbt, &self.survival.effects) {
                m.load_effect(effect);
            }
        }
        let mut changed = Vec::new();
        if let Some(Tag::Compound(eq)) = nbt.get("equipment") {
            for (i, (slot, id)) in mb::EQUIPMENT_SLOTS.iter().enumerate() {
                let Some(tag) = eq.get(*slot) else { continue };
                let stack = match tag {
                    Tag::Compound(c) if c.contains_key("id") => {
                        crate::stack_nbt::from_nbt(c, |n| self.item_id(n))
                    }
                    _ => None,
                };
                m.set_item(i, stack);
                changed.push((*id, m.item(i)));
            }
            // `EquipmentSlot.BODY` (id 6) - волчья/лошадиная броня.
            if let Some(tag) = eq.get("body") {
                m.body_armor = match tag {
                    Tag::Compound(c) if c.contains_key("id") => {
                        crate::stack_nbt::from_nbt(c, |n| self.item_id(n))
                    }
                    _ => None,
                };
                changed.push((6, m.body_armor));
            }
            // `EquipmentSlot.SADDLE` (id 7).
            // Запись без седла снимает его.
            if let Some(tag) = eq
                .get("saddle")
                .filter(|_| m.species == Species::CopperGolem)
            {
                m.antenna = tag
                    .as_compound()
                    .and_then(|c| crate::stack_nbt::from_nbt(c, |n| self.item_id(n)));
                changed.push((7, m.antenna));
            } else if let Some(tag) = eq.get("saddle") {
                m.horse_saddle = tag
                    .as_compound()
                    .and_then(|c| c.get("id"))
                    .is_some_and(|id| id == &Tag::String("minecraft:saddle".into()));
                if let Some(saddle) = self.item_id("minecraft:saddle") {
                    changed.push((7, m.horse_saddle.then(|| Stack::new(saddle, 1))));
                }
            }
        }
        if let Some(Tag::Compound(chances)) = nbt.get("drop_chances") {
            for (i, (slot, _)) in mb::EQUIPMENT_SLOTS.iter().enumerate() {
                match chances.get(*slot) {
                    Some(Tag::Float(v)) => m.drop_chances[i] = (*v).max(0.0),
                    Some(Tag::Double(v)) => m.drop_chances[i] = (*v as f32).max(0.0),
                    _ => {}
                }
            }
        }
        if m.species == Species::Creeper {
            Self::creeper_from_nbt(m, nbt);
        }
        merge_species_state(m, nbt);
        if m.species == Species::Enderman
            && let Some((name, _)) = nbt.get("carriedBlockState").and_then(falling::state_parts)
        {
            m.carried_block = self
                .survival
                .block_defaults
                .get(name)
                .map(|state| *state as i32);
        }
        mb::read_mannequin(m, nbt);
        changed
    }
}
