//! Живые мобы в `PlayPlan`: появление у клиентов, тик, удар игрока, смерть с лутом.
//! Логика самих мобов — в [`crate::mobs`].

use super::*;
use crate::mobs::{self as mb, Mob, Species};

mod nautilus;

/// `HuskGroupData.triedToSpawnCamelHusk`: тесное место не расходует попытку.
fn camel_husk_attempt(
    tried: &mut bool,
    clear: impl FnOnce() -> bool,
    roll: impl FnOnce() -> f32,
) -> bool {
    if *tried || !clear() {
        return false;
    }
    *tried = true;
    roll() < 0.1
}

pub(super) type LoadedMob = (MobEntry, Vec<MobEntry>);

fn register_queued_mobs(known: &mut std::collections::HashSet<u128>, queued: &[LoadedMob]) {
    for (mount, passengers) in queued {
        known.insert(mount.mob.uuid);
        for rider in passengers {
            known.insert(rider.mob.uuid);
        }
    }
}

/// Чанк сущности по `Pos` из NBT (`floor(x) >> 4`, `floor(z) >> 4`).
fn structure_entity_chunk(nbt: &Compound) -> Option<(i32, i32)> {
    let Some(Tag::List(pos)) = nbt.get("Pos") else {
        return None;
    };
    let num = |t: &Tag| match t {
        Tag::Double(v) => Some(*v),
        Tag::Float(v) => Some(f64::from(*v)),
        Tag::Int(v) => Some(f64::from(*v)),
        Tag::Long(v) => Some(*v as f64),
        _ => None,
    };
    let x = num(pos.first()?)?.floor() as i32;
    let z = num(pos.get(2)?)?.floor() as i32;
    Some((x >> 4, z >> 4))
}

fn jockey_pair(mount: Species, rider: &Mob) -> bool {
    match mount {
        Species::ZombieNautilus => rider.species == Species::Drowned,
        Species::CamelHusk => matches!(rider.species, Species::Husk | Species::Parched),
        Species::Chicken => rider.species.is_zombie_like() && rider.is_baby(),
        _ => false,
    }
}

fn saved_jockeys(
    mount: Species,
    nbt: &Compound,
    decode: impl Fn(&Compound) -> Option<Mob>,
    mut register: impl FnMut(u128) -> bool,
) -> Vec<MobEntry> {
    let Some(list) = nbt.get("Passengers").and_then(Tag::as_list) else {
        return Vec::new();
    };
    let capacity = if mount == Species::CamelHusk { 2 } else { 1 };
    list.iter()
        .take(if capacity == 1 { 1 } else { list.len() })
        .filter_map(|item| {
            let tag = item.as_compound()?;
            let rider = decode(tag)?;
            (jockey_pair(mount, &rider) && register(rider.uuid))
                .then(|| MobEntry::saved(rider, tag))
        })
        .take(capacity)
        .collect()
}

fn sort_jockeys(mobs: &FastMap<i32, MobEntry>, ids: &mut [i32]) {
    ids.sort_unstable_by_key(|id| (mobs[id].vehicle_seat, *id));
}

/// `Entity.addPassenger`: игрок занимает переднее место перед мобом.
/// Перенумеровываем и после высадки, чтобы единственный пассажир сидел спереди.
fn reseat(mobs: &mut FastMap<i32, MobEntry>, vehicle: i32) -> Vec<i32> {
    let mount = &mobs[&vehicle];
    let mut ids: Vec<_> = [mount.rider, mount.rear_rider]
        .into_iter()
        .flatten()
        .map(|r| r.1)
        .collect();
    let mut riders: Vec<_> = mobs
        .iter()
        .filter_map(|(&id, e)| (e.vehicle == Some(vehicle)).then_some(id))
        .collect();
    sort_jockeys(mobs, &mut riders);
    for id in riders {
        mobs.get_mut(&id).unwrap().vehicle_seat = ids.len() as u8;
        ids.push(id);
    }
    ids
}

fn detach_riders(mobs: &mut FastMap<i32, MobEntry>, vehicle: i32) {
    for rider in mobs.values_mut().filter(|e| e.vehicle == Some(vehicle)) {
        rider.set_vehicle(None);
    }
}

fn camel_seat_pos(mut pos: [f64; 3], yaw: f32, seat: u8) -> [f64; 3] {
    let (sin, cos) = f64::from(yaw).to_radians().sin_cos();
    let offset = if seat == 0 { 0.5 } else { -0.7 };
    pos[0] -= offset * sin;
    pos[2] += offset * cos;
    pos
}

const FREQUENT_DROWNED: &str = "minecraft:more_frequent_drowned_spawns";

/// `Drowned.finalizeSpawn` после `Zombie.finalizeSpawn`. Проверка биома
/// отложена до успешного броска; курица у детёныша остаётся его транспортом.
fn finalize_drowned(
    m: &mut Mob,
    reason: Option<&str>,
    item: impl Fn(&str) -> Option<i32>,
    mut roll: impl FnMut() -> f32,
    frequent: impl FnOnce() -> bool,
) -> bool {
    if reason == Some("CONVERSION") {
        return false;
    }
    if m.item(1).is_none()
        && roll() < 0.03
        && let Some(shell) = item("minecraft:nautilus_shell")
    {
        m.set_item(1, Some(Stack::new(shell, 1)));
        m.drop_chances[1] = 2.0;
    }
    matches!(reason, Some("NATURAL" | "STRUCTURE"))
        && m.item(0)
            .is_some_and(|s| Some(s.item) == item("minecraft:trident"))
        && roll() < 0.5
        && !m.is_baby()
        && !frequent()
}

fn nautilus_spawn_height(y: i32, sea: i32) -> bool {
    (sea - 25..=sea - 5).contains(&y)
}

fn drowned_spawn_roll(y: i32, sea: i32, frequent: bool, roll: impl FnOnce(i32) -> i32) -> bool {
    if frequent {
        roll(15) == 0
    } else {
        roll(40) == 0 && y < sea - 5
    }
}

fn read_nautilus(m: &mut Mob, nbt: &Compound) {
    if let Some(Tag::Compound(brain)) = nbt.get("Brain")
        && let Some(Tag::Compound(memories)) = brain.get("memories")
    {
        if let Some(Tag::Compound(ev)) = memories.get("minecraft:angry_at")
            && let Some(Tag::IntArray(a)) = ev.get("value")
            && let Some(uuid) = ints_uuid(a)
        {
            m.nautilus_angry_at = Some(uuid);
            m.nautilus_anger_ttl = match ev.get("ttl") {
                Some(Tag::Long(v)) => (*v).clamp(0, i64::from(u32::MAX)) as u32,
                _ => u32::MAX,
            };
        }
        if let Some(Tag::Compound(ev)) = memories.get("minecraft:attack_target_cooldown")
            && let Some(Tag::Int(v)) = ev.get("value")
        {
            m.nautilus_hunt_cooldown = Some(*v);
        }
        if let Some(Tag::Compound(ev)) = memories.get("minecraft:charge_cooldown_ticks")
            && let Some(Tag::Int(v)) = ev.get("value")
        {
            m.nautilus_charge_cooldown = Some(*v);
        }
    }
    if m.species == Species::ZombieNautilus {
        m.age = m.age.max(0);
        if let Some(Tag::String(name)) = nbt.get("variant") {
            match name.strip_prefix("minecraft:").unwrap_or(name) {
                "warm" => m.nautilus_warm = true,
                "temperate" => m.nautilus_warm = false,
                _ => {}
            }
        }
    } else if m.species == Species::Nautilus
        && let Some(air) = nbt.get("Air").and_then(Tag::as_i64)
    {
        m.nautilus_air = air.clamp(-20, 300) as i32;
    }
}

/// `Nautilus.handleAirSupply`: сухость бьёт раз в 20 тиков после запаса воздуха.
fn nautilus_dry_out(m: &mut Mob, water: bool) -> bool {
    if water {
        m.nautilus_air = crate::environment::MAX_AIR;
    } else {
        m.nautilus_air -= 1;
        if m.nautilus_air <= -20 {
            m.nautilus_air = 0;
            return true;
        }
    }
    false
}

/// Группа спавна: вид, вес, минимум и максимум.
type SpawnEntry = (Option<Species>, u32, u32, u32);
/// Игрок для тика мобов: ноги, имена предметов в руках (основная и вторая), UUID.
type Hands<'a> = ([f64; 3], [Option<&'a str>; 2], u128, bool, f32, f32, bool);
/// Жители до тика мобов: точки и обидчики странствующих торговцев.
type VillagerSnapshot = (Vec<(u128, [f64; 3])>, Vec<(u128, u128, i64)>);

/// Параметры удара `ChargeAttack` (`dealDamageToTarget`/`dealKnockBack`).
struct NautilusHit {
    attacker: u128,
    victim: u128,
    species: Species,
    from: [f64; 3],
    yaw: f32,
    attack: f32,
    power: f32,
}

/// Предел детей одного деления. Плагин через `SlimeSplitEvent` не должен
/// заставлять сервер крутить цикл на произвольное число сущностей.
const MAX_SLIME_SPLIT: i32 = 128;

/// `Raid.getOminousBannerInstance`: белое знамя с именем
/// `block.minecraft.ominous_banner` (сравнение по компоненту имени).
fn ominous_banner_stack(stack: &Stack) -> bool {
    chunkwake_protocol::components::get(stack.extra)
        .custom_name
        .as_deref()
        .is_some_and(|name| name.contains("block.minecraft.ominous_banner"))
}

/// `ConversionType.convertCommon` (`SINGLE`): что новый моб берёт у старого —
/// имя, `persistenceRequired`, `NoAI`, `NoGravity`, скорость и эффекты.
fn copy_conversion(old: &Mob, m: &mut Mob) {
    m.custom_name.clone_from(&old.custom_name);
    m.persistent = old.persistent;
    m.no_ai = old.no_ai;
    m.no_gravity = old.no_gravity;
    m.vel = old.vel;
    m.effects.clone_from(&old.effects);
    m.can_pick_up_loot = old.can_pick_up_loot;
    m.can_break_doors = old.can_break_doors;
}

/// `Spider.finalizeSpawn`: `nextInt(100) == 0` — скелет-наездник.
fn spider_jockey(roll: u32) -> bool {
    roll.is_multiple_of(100)
}

/// `Zombie.getSpawnAsBabyOdds`: `nextFloat() < 0.05`.
fn zombie_spawn_baby(roll: f32) -> bool {
    roll < 0.05
}

/// `Zombie.finalizeSpawn`: `nextFloat() < 0.55 * specialMultiplier`.
fn zombie_spawn_can_pick_up_loot(roll: f32, special: f32) -> bool {
    roll < 0.55 * special
}

/// `Zombie.finalizeSpawn`: `nextFloat() < specialMultiplier * 0.1`.
fn zombie_spawn_can_break_doors(roll: f32, special: f32) -> bool {
    roll < special * 0.1
}

/// `Zombie.finalizeSpawn`: шанс 0.05 — занять существующую курицу.
fn chicken_jockey_existing_roll(roll: f32) -> bool {
    roll < 0.05
}

/// `Zombie.finalizeSpawn`: шанс 0.05 (если первая проверка не прошла) —
/// создать новую курицу-наездника (`EntitySpawnReason.JOCKEY`).
fn chicken_jockey_new_roll(roll: f32) -> bool {
    roll < 0.05
}

/// Пересечение `zombie.getBoundingBox().inflate(5, 3, 5)` с рамкой курицы.
fn zombie_reaches_chicken(
    zombie_pos: [f64; 3],
    zombie_size: (f64, f64),
    chicken_pos: [f64; 3],
    chicken_size: (f64, f64),
) -> bool {
    let (zw, zh) = zombie_size;
    let (cw, ch) = chicken_size;
    let zx = (
        zombie_pos[0] - zw / 2.0 - 5.0,
        zombie_pos[0] + zw / 2.0 + 5.0,
    );
    let zy = (zombie_pos[1] - 3.0, zombie_pos[1] + zh + 3.0);
    let zz = (
        zombie_pos[2] - zw / 2.0 - 5.0,
        zombie_pos[2] + zw / 2.0 + 5.0,
    );
    let cx = (chicken_pos[0] - cw / 2.0, chicken_pos[0] + cw / 2.0);
    let cy = (chicken_pos[1], chicken_pos[1] + ch);
    let cz = (chicken_pos[2] - cw / 2.0, chicken_pos[2] + cw / 2.0);
    zx.0 < cx.1 && zx.1 > cx.0 && zy.0 < cy.1 && zy.1 > cy.0 && zz.0 < cz.1 && zz.1 > cz.0
}

/// `Mob.getEquipmentSlotForItem`: слот для поднятого предмета.
fn pickup_slot(equip: Option<&str>, attack: f32) -> Option<usize> {
    // Индексы — позиции `EQUIPMENT_SLOTS`, а не сетевые id: 0 mainhand,
    // 1 offhand, 2 feet, 3 legs, 4 chest, 5 head.
    match equip {
        Some("head") => Some(5),
        Some("chest") => Some(4),
        Some("legs") => Some(3),
        Some("feet") => Some(2),
        Some("offhand") => Some(1),
        Some("mainhand") => Some(0),
        _ if attack > 1.0 => Some(0),
        _ => None,
    }
}

/// `Mob.isBetterEquipment`: броня по armor/toughness, оружие по урону.
fn pickup_better(slot: usize, new: (f32, f32, f32), old: Option<(f32, f32, f32)>) -> bool {
    let Some(old) = old else {
        return true;
    };
    if slot == 0 {
        new.0 > old.0
    } else {
        (new.1, new.2) > (old.1, old.2)
    }
}

/// `Zombie.registerGoals`: дополнительные цели-мобы.
fn zombie_prey_target(species: Species) -> bool {
    species == Species::IronGolem
}

/// `Turtle.BABY_ON_LAND_SELECTOR`: детёныш черепахи не в воде.
fn turtle_baby_on_land(m: &Mob) -> bool {
    m.species == Species::Turtle && m.is_baby() && !m.in_water
}

/// `Spider.SpiderEffectsGroupData.setRandomEffect`: `nextInt(5)`, 0–1 speed.
fn spider_effect(roll: u32) -> &'static str {
    match roll % 5 {
        0 | 1 => "minecraft:speed",
        2 => "minecraft:strength",
        3 => "minecraft:regeneration",
        _ => "minecraft:invisibility",
    }
}

/// `Zombie.hurtServer`: смещение подкрепления — 7..40 блоков со знаком
/// `nextInt(-1, 1)`.
fn reinforcement_offset(roll: u32, sign: u32) -> i32 {
    (7 + (roll % 34) as i32) * ((sign % 3) as i32 - 1)
}

/// `reinforcement_caller_charge`/`reinforcement_callee_charge`: −0.05.
fn reinforcement_chance_after_spawn(chance: f64) -> f64 {
    (chance - 0.05).max(0.0)
}

/// `Mob.burnUndead`: шлем в слоте головы теряет `wear` прочности.
/// `None` — шлема нет или он не дамагабельный; `Some(broken)` — износ прошёл.
fn wear_sun_helmet(m: &mut Mob, wear: i32, max: i32) -> Option<bool> {
    let slot = if m.species == Species::ZombieNautilus {
        &mut m.body_armor
    } else {
        &mut m.equipment[5]
    };
    let helmet = (*slot)?;
    if max <= 0 || wear <= 0 {
        return None;
    }
    let mut worn = helmet;
    worn.damage += wear;
    let broken = worn.damage >= max;
    *slot = (!broken).then_some(worn);
    Some(broken)
}

/// `Bucketable`: ведро моба (`getBucketItemStack`) и звук поимки
/// (`getPickupSound`). У серного куба ведро пустое: воду оно не ставит.
fn bucket_of(species: Species) -> Option<(&'static str, &'static str)> {
    const FISH: &str = "minecraft:item.bucket.fill_fish";
    Some(match species {
        Species::Cod => ("minecraft:cod_bucket", FISH),
        Species::Salmon => ("minecraft:salmon_bucket", FISH),
        Species::Pufferfish => ("minecraft:pufferfish_bucket", FISH),
        Species::TropicalFish => ("minecraft:tropical_fish_bucket", FISH),
        Species::Axolotl => (
            "minecraft:axolotl_bucket",
            "minecraft:item.bucket.fill_axolotl",
        ),
        Species::Tadpole => (
            "minecraft:tadpole_bucket",
            "minecraft:item.bucket.fill_tadpole",
        ),
        Species::SulfurCube => (
            "minecraft:sulfur_cube_bucket",
            "minecraft:item.bucket.fill_sulfur_cube",
        ),
        _ => return None,
    })
}

/// `ZombieVillager.startConverting`: 3600 + nextInt(2401) тиков.
fn zombie_villager_conversion_time(roll: i32) -> i32 {
    3600 + roll.rem_euclid(2401)
}

/// `PathResult`: `next reached count`, затем узлы `x y z` по строке.
fn mob_path_reply(path: &crate::mobs::path::Path) -> String {
    let mut out = format!(
        "{} {} {}\n",
        path.next,
        u8::from(path.reached),
        path.nodes.len()
    );
    for (node, _) in &path.nodes {
        out.push_str(&format!("{} {} {}\n", node[0], node[1], node[2]));
    }
    out
}

/// Обход быстрого пути эффектов: `CHUNKWAKE_NO_FX_FASTPATH=1` — A/B.
///
/// Спрашивается один раз: условие стоит в теле цикла по мобам, а `env::var`
/// — это скан окружения и аллокация `String` на каждого моба каждый тик.
fn no_fx_fastpath() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("CHUNKWAKE_NO_FX_FASTPATH").as_deref() == Ok("1"))
}

/// Моб и то, что о нём уже знают клиенты.
pub(super) struct MobEntry {
    pub mob: Mob,
    /// Последние `DATA_EFFECT_PARTICLES`/`DATA_EFFECT_AMBIENCE_ID`.
    effect_meta: (Vec<i32>, bool),
    /// Разосланные активные эффекты `(id, amplifier, flags)`.
    sent_effects: Vec<(i32, u8, u8)>,
    /// Последняя разосланная позиция (квантованная) и повороты.
    sent: [i64; 3],
    sent_rot: (f32, f32, f32),
    moves: u32,
    /// Убит игроком: лут с `killed_by_player` и опыт.
    /// Тип урона добивающего удара (`minecraft:arrow`, `minecraft:trident`, ...).
    killer_damage: Option<&'static str>,
    killer: Option<(Uuid, i32)>,
    /// Убит взрывом заряженного крипера: при дропе `charged_creeper/*`
    /// выдаётся голова вида.
    pub(super) charged_creeper_kill: bool,
    pub(super) environment: crate::environment::State,
    /// Транспорт моба (лодка): позицию и поворот задаёт он (`rideTick`).
    pub(super) vehicle: Option<i32>,
    /// Порядок в `Passengers` не зависит от порядка обхода хеш-таблицы.
    vehicle_seat: u8,
    /// Игрок-наездник на этом мобе (`rideTick`); для верблюда это переднее место.
    pub(super) rider: Option<(Uuid, i32)>,
    /// `Camel.getMaxPassengers` = 2: задний пассажир. У остальных мобов пусто.
    pub(super) rear_rider: Option<(Uuid, i32)>,
    fall: f64,
    /// Клиентам разослан флаг «агрессивен» (зомби с поднятыми руками).
    aggressive: bool,
    /// Разосланные поля вида: набухание крипера, лазание паука, лук скелета.
    meta: MobMeta,
    /// scoreboard-теги (`Tags`).
    pub(super) tags: Vec<String>,
    /// PersistentDataContainer (`BukkitValues`).
    pub(super) pdc: Option<chunkwake_world::nbt::Compound>,
}

/// Синхронизируемые поля вида (`SynchedEntityData`), которые меняет тик.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MobMeta {
    /// `MushroomCow.DATA_TYPE`: 1 — brown.
    mooshroom_brown: bool,
    swell_dir: i32,
    powered: bool,
    ignited: bool,
    climbing: bool,
    using_item: bool,
    cube_size: i32,
    /// `CopperGolem` `DATA_WEATHER_STATE` (id состояния окисления).
    weather: i32,
    /// `CopperGolem` `DATA_COPPER_GOLEM_STATE` (задача, пока всегда IDLE).
    golem: i32,
    /// `Pufferfish.PUFF_STATE`.
    puff: i32,
    /// `TropicalFish.DATA_ID_TYPE_VARIANT`.
    tropical: i32,
    /// `EnderDragon.DATA_PHASE` (индекс 16).
    dragon_phase: u8,
    /// `Axolotl.DATA_PLAYING_DEAD` (индекс 19).
    axolotl_dead: bool,
    /// `AbstractChestedHorse.DATA_ID_CHEST` (индекс 19).
    donkey_chested: bool,
    /// `Blaze.DATA_FLAGS_ID` (индекс 16, бит 1 — заряд).
    blaze_charged: bool,
    /// `Guardian.DATA_ID_ATTACK_TARGET` (индекс 17).
    guardian_target: i32,
    /// `TamableAnimal.DATA_FLAGS_ID`: 1 — сидит, 4 — приручён.
    tame_flags: u8,
    /// `Enderman.DATA_CARRY_STATE`.
    carried_block: Option<i32>,
    /// `Ghast.DATA_IS_CHARGING`.
    ghast_charging: bool,
    /// `Phantom.DATA_SIZE` (`ID_SIZE`, индекс 16).
    phantom_size: i32,
    /// `Shulker.DATA_ATTACH_FACE_ID`/`DATA_PEEK_ID`/`DATA_COLOR_ID`.
    shulker_attach: u8,
    shulker_peek: u8,
    shulker_color: u8,
    /// `Creaking.CAN_MOVE`/`IS_ACTIVE`.
    creaking_can_move: bool,
    creaking_active: bool,
    /// `Bogged.DATA_SHEARED`.
    sheared: bool,
    /// `SnowGolem.DATA_PUMPKIN_ID` (16, BYTE, бит 16).
    snow_pumpkin: bool,
    /// `IronGolem.DATA_FLAGS_ID` (16, BYTE, бит 1 — создан игроком).
    iron_golem_created: bool,
    /// `Raider.IS_CELEBRATING` (16, BOOLEAN).
    raider_celebrating: bool,
    /// `SpellcasterIllager.DATA_SPELL_CASTING_ID` (17, BYTE): id заклинания.
    spell_casting: u8,
    /// `Witch.DATA_USING_ITEM` (17 после флага Raider — пьёт зелье).
    witch_using_item: bool,
    /// `Skeleton.DATA_STRAY_CONVERSION_ID` (16): идёт превращение в зимогора.
    stray_converting: bool,
    /// `Zombie.DATA_DROWNED_CONVERSION_ID` (18): идёт превращение в утопленника.
    drowned_converting: bool,
    /// `Entity.DATA_POSE` (Breeze).
    pose: u8,
    /// `PolarBear.DATA_STANDING_ID`: встаёт на задние лапы с целью.
    polar_bear_standing: bool,
    /// `Armadillo.ARMADILLO_STATE`.
    armadillo_state: u8,
    /// `Ocelot.DATA_TRUSTING`.
    ocelot_trusting: bool,
    /// `Fox.DATA_TYPE_ID`/`DATA_FLAGS_ID`/`DATA_TRUSTED_ID_0/1`.
    fox_variant: u8,
    fox_flags: u8,
    fox_trusted: [Option<u128>; 2],
    /// `Goat.DATA_IS_SCREAMING_GOAT`/`DATA_HAS_LEFT_HORN`/`DATA_HAS_RIGHT_HORN`.
    goat_screaming: bool,
    goat_left_horn: bool,
    goat_right_horn: bool,
    /// `Panda`: счётчики, гены и флаги.
    panda_unhappy: i32,
    panda_sneeze: i32,
    panda_eat: i32,
    panda_main_gene: u8,
    panda_hidden_gene: u8,
    panda_flags: u8,
    /// `Frog`: вариант и цель языка.
    frog_variant: u8,
    frog_tongue_target: i32,
    /// `Sniffer`: состояние и тик дропа семени.
    sniffer_state: u8,
    sniffer_seed_tick: i32,
    /// `Strider`: ускорение и удушье.
    strider_boost: i32,
    strider_suffocating: bool,
    /// `Turtle.HAS_EGG`/`LAYING_EGG`.
    turtle_has_egg: bool,
    turtle_laying: bool,
    /// `Allay.DATA_DANCING`/`DATA_CAN_DUPLICATE`.
    allay_dancing: bool,
    allay_can_duplicate: bool,
    /// `Tadpole.AGE_LOCKED`.
    age_locked: bool,
    /// `Camel.DASH`/`LAST_POSE_CHANGE_TICK`.
    camel_dash: bool,
    camel_last_pose_tick: i64,
    /// `AbstractHorse.DATA_ID_FLAGS` (18) и `Horse.DATA_ID_TYPE_VARIANT` (19).
    horse_flags: u8,
    horse_variant: i32,
    /// `Llama.DATA_STRENGTH_ID` (20) и `DATA_VARIANT_ID` (21).
    llama_strength: u8,
    llama_variant: u8,
    /// `Cat.DATA_VARIANT_ID` (20), `IS_LYING` (21), `RELAX_STATE_ONE` (22),
    /// `DATA_COLLAR_COLOR` (23), `DATA_SOUND_VARIANT_ID` (24).
    cat_variant: u8,
    cat_sound_variant: u8,
    cat_collar: u8,
    cat_lying: bool,
    cat_relaxed: bool,
    /// `Wolf.DATA_COLLAR_COLOR` (21), `DATA_VARIANT_ID` (23),
    /// `DATA_SOUND_VARIANT_ID` (24).
    wolf_collar: u8,
    wolf_variant: u8,
    nautilus_warm: bool,
    nautilus_dash: bool,
    wolf_sound_variant: u8,
    /// `Parrot.DATA_VARIANT_ID` (20, INT).
    parrot_variant: u8,
    /// `Cow.DATA_VARIANT_ID`/`DATA_SOUND_VARIANT_ID` (18/19).
    cow_variant: u8,
    cow_sound_variant: u8,
    /// `Pig.DATA_VARIANT_ID`/`DATA_SOUND_VARIANT_ID` (19/20).
    pig_variant: u8,
    pig_sound_variant: u8,
    /// `Warden.CLIENT_ANGER_LEVEL` (16, INT).
    warden_anger: i32,
    /// `Chicken.DATA_VARIANT_ID`/`DATA_SOUND_VARIANT_ID` (18/19).
    chicken_variant: u8,
    chicken_sound_variant: u8,
    /// `SulfurCube.MAX_FUSE` (19): длина фитиля, `-1` — не взведён.
    sulfur_fuse: i32,
    /// `SulfurCube.FROM_BUCKET` (20).
    sulfur_bucket: bool,
}

impl Default for MobMeta {
    fn default() -> Self {
        // Клиентский `DATA_PHASE` тоже стартует с `HOVERING`.
        Self {
            mooshroom_brown: false,
            swell_dir: 0,
            powered: false,
            ignited: false,
            climbing: false,
            using_item: false,
            cube_size: 0,
            weather: 0,
            golem: 0,
            puff: 0,
            tropical: 0,
            dragon_phase: crate::mobs::DRAGON_HOVERING,
            axolotl_dead: false,
            donkey_chested: false,
            blaze_charged: false,
            guardian_target: 0,
            tame_flags: 0,
            carried_block: None,
            ghast_charging: false,
            phantom_size: 0,
            shulker_attach: 0,
            shulker_peek: 0,
            shulker_color: 16,
            creaking_can_move: true,
            creaking_active: false,
            sheared: false,
            snow_pumpkin: true,
            iron_golem_created: false,
            raider_celebrating: false,
            spell_casting: 0,
            witch_using_item: false,
            stray_converting: false,
            drowned_converting: false,
            pose: 0,
            polar_bear_standing: false,
            armadillo_state: crate::mobs::ARMADILLO_IDLE,
            ocelot_trusting: false,
            fox_variant: crate::mobs::FOX_RED,
            fox_flags: 0,
            fox_trusted: [None, None],
            goat_screaming: false,
            goat_left_horn: true,
            goat_right_horn: true,
            panda_unhappy: 0,
            panda_sneeze: 0,
            panda_eat: 0,
            panda_main_gene: crate::mobs::PANDA_NORMAL,
            panda_hidden_gene: crate::mobs::PANDA_NORMAL,
            panda_flags: 0,
            frog_variant: crate::mobs::FROG_TEMPERATE,
            frog_tongue_target: -1,
            sniffer_state: crate::mobs::SNIFFER_IDLING,
            sniffer_seed_tick: 0,
            strider_boost: 0,
            strider_suffocating: false,
            turtle_has_egg: false,
            turtle_laying: false,
            allay_dancing: false,
            allay_can_duplicate: true,
            age_locked: false,
            camel_dash: false,
            camel_last_pose_tick: 0,
            horse_flags: 0,
            horse_variant: 0,
            llama_strength: 0,
            llama_variant: 0,
            cat_variant: crate::mobs::CAT_VARIANT_BLACK,
            cat_sound_variant: crate::mobs::CAT_SOUND_CLASSIC,
            cat_collar: 14,
            cat_lying: false,
            cat_relaxed: false,
            wolf_collar: 14,
            wolf_variant: crate::mobs::WOLF_VARIANT_PALE,
            nautilus_warm: false,
            nautilus_dash: false,
            wolf_sound_variant: crate::mobs::WOLF_SOUND_CLASSIC,
            parrot_variant: crate::mobs::PARROT_VARIANT_RED_BLUE,
            cow_variant: crate::mobs::COW_VARIANT_TEMPERATE,
            cow_sound_variant: crate::mobs::COW_SOUND_CLASSIC,
            pig_variant: crate::mobs::PIG_VARIANT_TEMPERATE,
            pig_sound_variant: crate::mobs::PIG_SOUND_CLASSIC,
            chicken_variant: crate::mobs::CHICKEN_VARIANT_TEMPERATE,
            chicken_sound_variant: crate::mobs::CHICKEN_SOUND_CLASSIC,
            warden_anger: 0,
            sulfur_fuse: -1,
            sulfur_bucket: false,
        }
    }
}

impl MobMeta {
    fn of(m: &Mob) -> Self {
        Self {
            mooshroom_brown: m.mooshroom_brown,
            swell_dir: m.swell_dir,
            powered: m.powered,
            ignited: m.ignited,
            climbing: m.climbing,
            using_item: m.using_item.is_some(),
            cube_size: m.cube_size,
            weather: m.weather_state.id(),
            golem: i32::from(m.golem_state),
            puff: i32::from(m.puff_state),
            tropical: m.tropical_variant,
            dragon_phase: m.dragon_phase,
            axolotl_dead: m.axolotl_play_dead > 0,
            donkey_chested: m.chested,
            blaze_charged: m.blaze_charged,
            guardian_target: m.guardian_target_id,
            tame_flags: u8::from(m.sitting) | (u8::from(m.tamed) << 2),
            carried_block: m.carried_block,
            ghast_charging: m.ghast_charging,
            phantom_size: m.phantom_size,
            shulker_attach: m.shulker_attach,
            shulker_peek: m.shulker_peek,
            shulker_color: m.shulker_color,
            creaking_can_move: !m.creaking_observed,
            creaking_active: m.target.is_some(),
            sheared: m.sheared,
            snow_pumpkin: m.has_pumpkin,
            iron_golem_created: m.player_created,
            raider_celebrating: m.raider_celebrating,
            spell_casting: if matches!(m.species, Species::Evoker | Species::Illusioner)
                && m.spell_cast > 0
            {
                m.evoker_spell
            } else {
                0
            },
            witch_using_item: m.witch_drink_time > 0,
            stray_converting: m.husk_conversion_time >= 0,
            drowned_converting: m.husk_conversion_time >= 0,
            pose: m.pose,
            polar_bear_standing: m.target.is_some(),
            armadillo_state: m.armadillo_state,
            ocelot_trusting: m.ocelot_trusting,
            fox_variant: m.fox_variant,
            fox_flags: m.fox_flags,
            fox_trusted: m.fox_trusted,
            goat_screaming: m.goat_screaming,
            goat_left_horn: m.goat_left_horn,
            goat_right_horn: m.goat_right_horn,
            panda_unhappy: m.panda_unhappy,
            panda_sneeze: m.panda_sneeze,
            panda_eat: m.panda_eat,
            panda_main_gene: m.panda_main_gene,
            panda_hidden_gene: m.panda_hidden_gene,
            panda_flags: m.panda_flags,
            frog_variant: m.frog_variant,
            frog_tongue_target: m.frog_tongue_target,
            sniffer_state: m.sniffer_state,
            sniffer_seed_tick: m.sniffer_seed_tick,
            strider_boost: m.strider_boost,
            strider_suffocating: m.strider_suffocating,
            turtle_has_egg: m.turtle_has_egg,
            turtle_laying: m.turtle_laying,
            allay_dancing: m.allay_dancing,
            allay_can_duplicate: m.allay_can_duplicate,
            age_locked: m.age_locked,
            camel_dash: m.camel_dash,
            camel_last_pose_tick: m.camel_last_pose_tick,
            horse_flags: (u8::from(m.tamed) * 2)
                | (u8::from(m.horse_bred) * 8)
                | (u8::from(m.horse_eating) * 16)
                | (u8::from(m.horse_standing) * 32),
            horse_variant: i32::from(m.horse_variant) | (i32::from(m.horse_markings) << 8),
            llama_strength: m.llama_strength,
            llama_variant: m.llama_variant,
            cat_variant: m.cat_variant,
            cat_sound_variant: m.cat_sound_variant,
            cat_collar: m.cat_collar,
            cat_lying: m.cat_lying,
            cat_relaxed: m.cat_relaxed,
            wolf_collar: m.wolf_collar,
            wolf_variant: m.wolf_variant,
            nautilus_warm: m.nautilus_warm,
            // `AbstractNautilus.tick` снимает DASH при cooldown < 35 до декремента.
            nautilus_dash: m.nautilus_dash_cooldown >= 34,
            wolf_sound_variant: m.wolf_sound_variant,
            parrot_variant: m.parrot_variant,
            cow_variant: m.cow_variant,
            cow_sound_variant: m.cow_sound_variant,
            pig_variant: m.pig_variant,
            pig_sound_variant: m.pig_sound_variant,
            chicken_variant: m.chicken_variant,
            chicken_sound_variant: m.chicken_sound_variant,
            warden_anger: m.warden_client_anger,
            sulfur_fuse: m.sulfur.max_fuse,
            sulfur_bucket: m.sulfur.from_bucket,
        }
    }

    /// Поля, отличные от `old` (`None` — все значимые для вида).
    fn fields(self, species: Species, old: Option<Self>) -> Vec<(u8, play::Meta)> {
        use play::Meta;
        let mut out = Vec::new();
        let changed = |f: fn(&Self) -> bool| old.is_none_or(|o| f(&o) != f(&self));
        // `Raider.IS_CELEBRATING`: 16 после полей `Mob`/`LivingEntity`.
        if species.is_raider()
            && old.is_none_or(|m| m.raider_celebrating != self.raider_celebrating)
        {
            out.push((16, Meta::Bool(self.raider_celebrating)));
        }
        // `SpellcasterIllager.DATA_SPELL_CASTING_ID`: 17 сразу после флага Raider.
        if matches!(species, Species::Evoker | Species::Illusioner)
            && old.is_none_or(|m| m.spell_casting != self.spell_casting)
        {
            out.push((17, Meta::Byte(self.spell_casting)));
        }
        // `AgeableMob.AGE_LOCKED`: 17 сразу после `DATA_BABY_ID` (16).
        if species.is_ageable() && old.is_none_or(|m| m.age_locked != self.age_locked) {
            out.push((17, Meta::Bool(self.age_locked)));
        }
        match species {
            // `MushroomCow.DATA_TYPE` после полей `AgeableMob` (16, 17): 18.
            Species::Mooshroom if old.is_none_or(|o| o.mooshroom_brown != self.mooshroom_brown) => {
                out.push((18, Meta::Int(i32::from(self.mooshroom_brown))));
            }
            // `Creeper.DATA_SWELL_DIR`, `DATA_IS_POWERED`, `DATA_IS_IGNITED`.
            Species::Creeper => {
                if old.is_none_or(|o| o.swell_dir != self.swell_dir) {
                    out.push((16, Meta::Int(self.swell_dir)));
                }
                if changed(|m| m.powered) {
                    out.push((17, Meta::Bool(self.powered)));
                }
                if changed(|m| m.ignited) {
                    out.push((18, Meta::Bool(self.ignited)));
                }
            }
            // `Spider.DATA_FLAGS_ID`: бит 1 — лезет.
            Species::Spider if changed(|m| m.climbing) => {
                out.push((16, Meta::Byte(u8::from(self.climbing))));
            }
            // `AbstractCubeMob.ID_SIZE` (после полей `AgeableMob` на 16 и 17).
            Species::Slime | Species::MagmaCube
                if old.is_none_or(|o| o.cube_size != self.cube_size) =>
            {
                out.push((18, Meta::Int(self.cube_size)));
            }
            // `SulfurCube`: размер 18, `MAX_FUSE` 19, `FROM_BUCKET` 20.
            Species::SulfurCube => {
                if old.is_none_or(|o| o.cube_size != self.cube_size) {
                    out.push((18, Meta::Int(self.cube_size)));
                }
                if old.is_none_or(|o| o.sulfur_fuse != self.sulfur_fuse) {
                    out.push((19, Meta::Int(self.sulfur_fuse)));
                }
                if old.is_none_or(|o| o.sulfur_bucket != self.sulfur_bucket) {
                    out.push((20, Meta::Bool(self.sulfur_bucket)));
                }
            }
            // `Zombie.DATA_DROWNED_CONVERSION_ID` (18).
            Species::Zombie | Species::Husk
                if old.is_none_or(|m| m.drowned_converting != self.drowned_converting) =>
            {
                out.push((18, Meta::Bool(self.drowned_converting)));
            }
            // `Skeleton.DATA_STRAY_CONVERSION_ID` (16) и
            // `LivingEntity.DATA_LIVING_ENTITY_FLAGS`: 1 — тянет предмет.
            Species::Skeleton => {
                if changed(|m| m.using_item) {
                    out.push((8, Meta::Byte(u8::from(self.using_item))));
                }
                if old.is_none_or(|m| m.stray_converting != self.stray_converting) {
                    out.push((16, Meta::Bool(self.stray_converting)));
                }
            }
            // `CopperGolem.DATA_WEATHER_STATE`/`DATA_COPPER_GOLEM_STATE`.
            Species::CopperGolem => {
                if old.is_none_or(|m| m.weather != self.weather) {
                    out.push((16, Meta::WeatheringState(self.weather)));
                }
                if old.is_none_or(|m| m.golem != self.golem) {
                    out.push((17, Meta::GolemState(self.golem)));
                }
            }
            // `Pufferfish.PUFF_STATE` после полей `AgeableMob` и
            // `AbstractFish` (18): 19.
            Species::Pufferfish if old.is_none_or(|m| m.puff != self.puff) => {
                out.push((19, Meta::Int(self.puff)));
            }
            // `TropicalFish.DATA_ID_TYPE_VARIANT`: тот же 19 в своей иерархии.
            Species::TropicalFish if old.is_none_or(|m| m.tropical != self.tropical) => {
                out.push((19, Meta::Int(self.tropical)));
            }
            // `EnderDragon.DATA_PHASE`: 16 после полей `Mob`.
            Species::EnderDragon if old.is_none_or(|m| m.dragon_phase != self.dragon_phase) => {
                out.push((16, Meta::Int(i32::from(self.dragon_phase))));
            }
            // `Axolotl.DATA_PLAYING_DEAD`: 19 после `AgeableMob` (16–17) и
            // `DATA_VARIANT` (18).
            Species::Axolotl if old.is_none_or(|m| m.axolotl_dead != self.axolotl_dead) => {
                out.push((19, Meta::Bool(self.axolotl_dead)));
            }
            // `Blaze.DATA_FLAGS_ID`: 16, байт 1 — `isCharged`.
            Species::Blaze if old.is_none_or(|m| m.blaze_charged != self.blaze_charged) => {
                out.push((16, Meta::Byte(u8::from(self.blaze_charged))));
            }
            // `Guardian.DATA_ID_ATTACK_TARGET`: 17.
            Species::Guardian if old.is_none_or(|m| m.guardian_target != self.guardian_target) => {
                out.push((17, Meta::Int(self.guardian_target)));
            }
            // `TamableAnimal.DATA_FLAGS_ID`: 18, бит 1 — сидит, бит 4 — приручён.
            Species::Cat => {
                if old.is_none_or(|m| m.tame_flags != self.tame_flags) {
                    out.push((18, Meta::Byte(self.tame_flags)));
                }
                if old.is_none_or(|m| m.cat_variant != self.cat_variant) {
                    out.push((20, Meta::CatVariant(self.cat_variant)));
                }
                if old.is_none_or(|m| m.cat_lying != self.cat_lying) {
                    out.push((21, Meta::Bool(self.cat_lying)));
                }
                if old.is_none_or(|m| m.cat_relaxed != self.cat_relaxed) {
                    out.push((22, Meta::Bool(self.cat_relaxed)));
                }
                if old.is_none_or(|m| m.cat_collar != self.cat_collar) {
                    out.push((23, Meta::Int(i32::from(self.cat_collar))));
                }
                if old.is_none_or(|m| m.cat_sound_variant != self.cat_sound_variant) {
                    out.push((24, Meta::CatSoundVariant(self.cat_sound_variant)));
                }
            }
            Species::Wolf => {
                if old.is_none_or(|m| m.tame_flags != self.tame_flags) {
                    out.push((18, Meta::Byte(self.tame_flags)));
                }
                if old.is_none_or(|m| m.wolf_collar != self.wolf_collar) {
                    out.push((21, Meta::Int(i32::from(self.wolf_collar))));
                }
                if old.is_none_or(|m| m.wolf_variant != self.wolf_variant) {
                    out.push((23, Meta::WolfVariant(self.wolf_variant)));
                }
                if old.is_none_or(|m| m.wolf_sound_variant != self.wolf_sound_variant) {
                    out.push((24, Meta::WolfSoundVariant(self.wolf_sound_variant)));
                }
            }
            Species::Nautilus | Species::ZombieNautilus => {
                if old.is_none_or(|m| m.tame_flags != self.tame_flags) {
                    out.push((18, Meta::Byte(self.tame_flags)));
                }
                // TamableAnimal: 18/19, AbstractNautilus.DASH: 20.
                if changed(|m| m.nautilus_dash) {
                    out.push((20, Meta::Bool(self.nautilus_dash)));
                }
                if species == Species::ZombieNautilus && changed(|m| m.nautilus_warm) {
                    out.push((
                        21,
                        Meta::ZombieNautilusVariant(u8::from(self.nautilus_warm)),
                    ));
                }
            }
            Species::Parrot => {
                if old.is_none_or(|m| m.tame_flags != self.tame_flags) {
                    out.push((18, Meta::Byte(self.tame_flags)));
                }
                if old.is_none_or(|m| m.parrot_variant != self.parrot_variant) {
                    out.push((20, Meta::Int(i32::from(self.parrot_variant))));
                }
            }
            // `Cow`: вариант (18, COW_VARIANT/23), звуковой вариант
            // (19, COW_SOUND_VARIANT/24).
            Species::Cow => {
                if old.is_none_or(|m| m.cow_variant != self.cow_variant) {
                    out.push((18, Meta::CowVariant(self.cow_variant)));
                }
                if old.is_none_or(|m| m.cow_sound_variant != self.cow_sound_variant) {
                    out.push((19, Meta::CowSoundVariant(self.cow_sound_variant)));
                }
            }
            // `Pig`: DATA_BOOST_TIME (18) не синхронизируется, вариант —
            // 19 (PIG_VARIANT/28), звуковой вариант — 20 (PIG_SOUND_VARIANT/29).
            Species::Pig => {
                if old.is_none_or(|m| m.pig_variant != self.pig_variant) {
                    out.push((19, Meta::PigVariant(self.pig_variant)));
                }
                if old.is_none_or(|m| m.pig_sound_variant != self.pig_sound_variant) {
                    out.push((20, Meta::PigSoundVariant(self.pig_sound_variant)));
                }
            }
            // `Chicken`: вариант (18, CHICKEN_VARIANT/30), звуковой вариант
            // (19, CHICKEN_SOUND_VARIANT/31).
            Species::Chicken => {
                if old.is_none_or(|m| m.chicken_variant != self.chicken_variant) {
                    out.push((18, Meta::ChickenVariant(self.chicken_variant)));
                }
                if old.is_none_or(|m| m.chicken_sound_variant != self.chicken_sound_variant) {
                    out.push((19, Meta::ChickenSoundVariant(self.chicken_sound_variant)));
                }
            }
            // `Enderman.DATA_CARRY_STATE`: 16 после полей `Mob`.
            Species::Enderman if old.is_none_or(|m| m.carried_block != self.carried_block) => {
                out.push((16, Meta::OptBlockState(self.carried_block)));
            }
            // `Ghast.DATA_IS_CHARGING`: 16 после полей `Mob`.
            Species::Ghast if old.is_none_or(|m| m.ghast_charging != self.ghast_charging) => {
                out.push((16, Meta::Bool(self.ghast_charging)));
            }
            // `Phantom.ID_SIZE`: 16 после полей `Mob`, INT.
            Species::Phantom if old.is_none_or(|m| m.phantom_size != self.phantom_size) => {
                out.push((16, Meta::Int(self.phantom_size)));
            }
            // `Entity.DATA_POSE` (6) — позы Breeze, рык Warden и `LONG_JUMPING` козы.
            Species::Breeze | Species::Goat | Species::Warden
                if old.is_none_or(|m| m.pose != self.pose) =>
            {
                out.push((6, Meta::Pose(self.pose)));
            }
            // `Bogged.DATA_SHEARED`: 16 после полей `AbstractSkeleton`.
            Species::Bogged if old.is_none_or(|m| m.sheared != self.sheared) => {
                out.push((16, Meta::Bool(self.sheared)));
            }
            // `SnowGolem.DATA_PUMPKIN_ID`: индекс 16, BYTE, бит 0x10.
            Species::SnowGolem if old.is_none_or(|m| m.snow_pumpkin != self.snow_pumpkin) => {
                out.push((16, Meta::Byte(if self.snow_pumpkin { 16 } else { 0 })));
            }
            Species::IronGolem
                if old.is_none_or(|m| m.iron_golem_created != self.iron_golem_created) =>
            {
                out.push((16, Meta::Byte(u8::from(self.iron_golem_created))));
            }
            // `Witch.DATA_USING_ITEM`: 17 после флага Raider (16).
            Species::Witch if old.is_none_or(|m| m.witch_using_item != self.witch_using_item) => {
                out.push((17, Meta::Bool(self.witch_using_item)));
            }
            // `PolarBear.DATA_STANDING_ID`: 18 после полей `AgeableMob` (16–17).
            Species::PolarBear
                if old.is_none_or(|m| m.polar_bear_standing != self.polar_bear_standing) =>
            {
                out.push((18, Meta::Bool(self.polar_bear_standing)));
            }
            // `Armadillo.ARMADILLO_STATE`: 18 после полей `AgeableMob` (16–17),
            // сериализатор 36 (`EntityDataSerializers.ARMADILLO_STATE`).
            Species::Armadillo if old.is_none_or(|m| m.armadillo_state != self.armadillo_state) => {
                out.push((18, Meta::ArmadilloState(self.armadillo_state)));
            }
            // `Ocelot.DATA_TRUSTING`: 18 после полей `Animal`/`AgeableMob`.
            Species::Ocelot if changed(|m| m.ocelot_trusting) => {
                out.push((18, Meta::Bool(self.ocelot_trusting)));
            }
            // `Fox`: тип (18, INT), флаги (19, BYTE), доверенные (20/21).
            Species::Fox => {
                if old.is_none_or(|m| m.fox_variant != self.fox_variant) {
                    out.push((18, Meta::Int(i32::from(self.fox_variant))));
                }
                if old.is_none_or(|m| m.fox_flags != self.fox_flags) {
                    out.push((19, Meta::Byte(self.fox_flags)));
                }
                if old.is_none_or(|m| m.fox_trusted[0] != self.fox_trusted[0]) {
                    out.push((20, Meta::OptUuid(self.fox_trusted[0])));
                }
                if old.is_none_or(|m| m.fox_trusted[1] != self.fox_trusted[1]) {
                    out.push((21, Meta::OptUuid(self.fox_trusted[1])));
                }
            }
            // `Goat`: 18/19/20 — крик, левый и правый рог.
            Species::Goat => {
                if changed(|m| m.goat_screaming) {
                    out.push((18, Meta::Bool(self.goat_screaming)));
                }
                if changed(|m| m.goat_left_horn) {
                    out.push((19, Meta::Bool(self.goat_left_horn)));
                }
                if changed(|m| m.goat_right_horn) {
                    out.push((20, Meta::Bool(self.goat_right_horn)));
                }
            }
            // `Panda`: 18/19/20 — счётчики (INT), 21/22 — гены (BYTE),
            // 23 — флаги (BYTE).
            Species::Panda => {
                if old.is_none_or(|m| m.panda_unhappy != self.panda_unhappy) {
                    out.push((18, Meta::Int(self.panda_unhappy)));
                }
                if old.is_none_or(|m| m.panda_sneeze != self.panda_sneeze) {
                    out.push((19, Meta::Int(self.panda_sneeze)));
                }
                if old.is_none_or(|m| m.panda_eat != self.panda_eat) {
                    out.push((20, Meta::Int(self.panda_eat)));
                }
                if old.is_none_or(|m| m.panda_main_gene != self.panda_main_gene) {
                    out.push((21, Meta::Byte(self.panda_main_gene)));
                }
                if old.is_none_or(|m| m.panda_hidden_gene != self.panda_hidden_gene) {
                    out.push((22, Meta::Byte(self.panda_hidden_gene)));
                }
                if old.is_none_or(|m| m.panda_flags != self.panda_flags) {
                    out.push((23, Meta::Byte(self.panda_flags)));
                }
            }
            // `Frog`: вариант (18, FROG_VARIANT/29) и цель языка
            // (19, OPTIONAL_UNSIGNED_INT/19: 0 — нет, иначе id+1).
            Species::Frog => {
                if old.is_none_or(|m| m.frog_variant != self.frog_variant) {
                    out.push((18, Meta::FrogVariant(self.frog_variant)));
                }
                if old.is_none_or(|m| m.frog_tongue_target != self.frog_tongue_target) {
                    out.push((
                        19,
                        Meta::OptInt(
                            (self.frog_tongue_target >= 0).then_some(self.frog_tongue_target),
                        ),
                    ));
                }
            }
            // `Sniffer`: 18 — состояние (SNIFFER_STATE/35), 19 — тик семени.
            Species::Sniffer => {
                if old.is_none_or(|m| m.sniffer_state != self.sniffer_state) {
                    out.push((18, Meta::SnifferState(self.sniffer_state)));
                }
                if old.is_none_or(|m| m.sniffer_seed_tick != self.sniffer_seed_tick) {
                    out.push((19, Meta::Int(self.sniffer_seed_tick)));
                }
            }
            // `Strider`: 18 — boost time (INT), 19 — suffocating (BOOLEAN).
            Species::Strider => {
                if old.is_none_or(|m| m.strider_boost != self.strider_boost) {
                    out.push((18, Meta::Int(self.strider_boost)));
                }
                if changed(|m| m.strider_suffocating) {
                    out.push((19, Meta::Bool(self.strider_suffocating)));
                }
            }
            // `Turtle`: 18 — HAS_EGG, 19 — LAYING_EGG.
            Species::Turtle => {
                if changed(|m| m.turtle_has_egg) {
                    out.push((18, Meta::Bool(self.turtle_has_egg)));
                }
                if changed(|m| m.turtle_laying) {
                    out.push((19, Meta::Bool(self.turtle_laying)));
                }
            }
            // `Warden.CLIENT_ANGER_LEVEL`: 16 после полей `Mob` (INT, 0..150).
            Species::Warden if old.is_none_or(|m| m.warden_anger != self.warden_anger) => {
                out.push((16, Meta::Int(self.warden_anger)));
            }
            // `Allay`: 16 — DATA_DANCING, 17 — DATA_CAN_DUPLICATE.
            Species::Allay => {
                if changed(|m| m.allay_dancing) {
                    out.push((16, Meta::Bool(self.allay_dancing)));
                }
                if changed(|m| m.allay_can_duplicate) {
                    out.push((17, Meta::Bool(self.allay_can_duplicate)));
                }
            }
            // `Tadpole.AGE_LOCKED`: 16 после полей `Mob`.
            Species::Tadpole if changed(|m| m.age_locked) => {
                out.push((16, Meta::Bool(self.age_locked)));
            }
            // `Camel`: 19 — DASH, 20 — LAST_POSE_CHANGE_TICK.
            Species::Camel | Species::CamelHusk => {
                if changed(|m| m.camel_dash) {
                    out.push((19, Meta::Bool(self.camel_dash)));
                }
                if old.is_none_or(|m| m.camel_last_pose_tick != self.camel_last_pose_tick) {
                    out.push((20, Meta::VarLong(self.camel_last_pose_tick)));
                }
            }
            // `AbstractHorse.DATA_ID_FLAGS` (18) и
            // `Horse.DATA_ID_TYPE_VARIANT` (19); у осла/мула на 19 — сундук.
            Species::Horse | Species::Donkey | Species::Mule | Species::SkeletonHorse => {
                if old.is_none_or(|m| m.horse_flags != self.horse_flags) {
                    out.push((18, Meta::Byte(self.horse_flags)));
                }
                if species == Species::Horse
                    && old.is_none_or(|m| m.horse_variant != self.horse_variant)
                {
                    out.push((19, Meta::Int(self.horse_variant)));
                }
                if matches!(species, Species::Donkey | Species::Mule)
                    && old.is_none_or(|m| m.donkey_chested != self.donkey_chested)
                {
                    out.push((19, Meta::Bool(self.donkey_chested)));
                }
            }
            // `Llama`: сундук 19, `DATA_STRENGTH_ID` 20, `DATA_VARIANT_ID` 21.
            Species::Llama | Species::TraderLlama => {
                if old.is_none_or(|m| m.horse_flags != self.horse_flags) {
                    out.push((18, Meta::Byte(self.horse_flags)));
                }
                if old.is_none_or(|m| m.donkey_chested != self.donkey_chested) {
                    out.push((19, Meta::Bool(self.donkey_chested)));
                }
                if old.is_none_or(|m| m.llama_strength != self.llama_strength) {
                    out.push((20, Meta::Int(i32::from(self.llama_strength))));
                }
                if old.is_none_or(|m| m.llama_variant != self.llama_variant) {
                    out.push((21, Meta::Int(i32::from(self.llama_variant))));
                }
            }
            // `Creaking.CAN_MOVE` (16) и `IS_ACTIVE` (17).
            Species::Creaking => {
                if old.is_none_or(|m| m.creaking_can_move != self.creaking_can_move) {
                    out.push((16, Meta::Bool(self.creaking_can_move)));
                }
                if old.is_none_or(|m| m.creaking_active != self.creaking_active) {
                    out.push((17, Meta::Bool(self.creaking_active)));
                }
            }
            // `Shulker`: сторона крепления (16), крышка (17), цвет (18).
            Species::Shulker => {
                if old.is_none_or(|m| m.shulker_attach != self.shulker_attach) {
                    out.push((16, Meta::Direction(self.shulker_attach)));
                }
                if old.is_none_or(|m| m.shulker_peek != self.shulker_peek) {
                    out.push((17, Meta::Byte(self.shulker_peek)));
                }
                if old.is_none_or(|m| m.shulker_color != self.shulker_color) {
                    out.push((18, Meta::Byte(self.shulker_color)));
                }
            }
            _ => {}
        }
        out
    }
}

impl MobEntry {
    pub(super) fn set_vehicle(&mut self, vehicle: Option<i32>) {
        self.vehicle = vehicle;
        self.vehicle_seat = 0;
        self.mob.passenger = vehicle.is_some();
    }

    fn player_seat(&self, mobs: &FastMap<i32, MobEntry>, id: i32) -> Option<usize> {
        let species = self.mob.species;
        let seat = mb::ride_seat(species, self.rider.is_some(), self.rear_rider.is_some())?;
        if species.is_nautilus() || species == Species::CamelHusk {
            let capacity = if species == Species::CamelHusk { 2 } else { 1 };
            let occupied = mobs
                .values()
                .filter(|r| r.vehicle == Some(id) && r.mob.alive())
                .count();
            if occupied + seat >= capacity {
                return None;
            }
        }
        Some(seat)
    }

    fn saved(mob: Mob, c: &Compound) -> Self {
        let mut entry = Self::new(mob);
        entry.tags = c
            .get("Tags")
            .and_then(Tag::as_list)
            .map(|l| {
                l.iter()
                    .filter_map(Tag::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        entry.pdc = c.get("BukkitValues").and_then(Tag::as_compound).cloned();
        entry
    }

    fn new(mob: Mob) -> Self {
        let sent_effects = mob
            .effects
            .iter()
            .map(|fx| (fx.id, fx.amplifier, fx.flags()))
            .collect();
        Self {
            meta: MobMeta::of(&mob),
            sent: play::quantize(mob.pos),
            sent_rot: (mob.yaw, mob.pitch, mob.head_yaw),
            mob,
            moves: 0,
            killer: None,
            killer_damage: None,
            charged_creeper_kill: false,
            environment: Default::default(),
            vehicle: None,
            vehicle_seat: 0,
            rider: None,
            rear_rider: None,
            fall: 0.0,
            aggressive: false,
            effect_meta: (Vec::new(), false),
            sent_effects,
            tags: Vec::new(),
            pdc: None,
        }
    }

    /// `Entity.positionRider` для моба: позиция и поворот из лодки.
    /// `true` — клиентам нужен новый `teleport_entity`.
    pub(super) fn ride_to(&mut self, pos: [f64; 3], yaw: f32) -> bool {
        self.mob.pos = pos;
        self.mob.vel = [0.0; 3];
        self.mob.on_ground = true;
        self.mob.yaw = yaw;
        self.mob.head_yaw = yaw;
        self.mob.pitch = 0.0;
        let q = play::quantize(pos);
        let changed = q != self.sent || (yaw - self.sent_rot.0).abs() > 0.5;
        self.sent = q;
        self.sent_rot = (yaw, 0.0, yaw);
        changed
    }
}

/// `Player.attack`: сила удара по заряду и признак крита.
#[derive(Clone, Copy, Debug)]
pub(super) struct MeleeHit {
    pub scale: f32,
    pub crit: bool,
    /// `LivingEntity.isFallFlying`: ломает smash-атаку булавы.
    pub gliding: bool,
}

/// `Player.doSweepAttack`: база урона, заряд и Sweeping Edge.
#[derive(Clone, Copy, Debug)]
pub(super) struct SweepHit {
    pub scale: f32,
    pub slot: usize,
    /// Урон предмета без чар (`1 + attack_damage`).
    pub item_damage: f32,
    /// Бонус Остроты (`getEnchantedDamage`).
    pub sharpness: f32,
    pub sweeping: i32,
    /// Уровень `minecraft:breach` у меча (обычно 0 — Breach только на булаве).
    pub breach: i32,
}

/// Экипировка сущности для триггеров: слот, имя предмета, прочность.
pub(super) type MobEquipment = Vec<(&'static str, String, i32)>;

impl PlayPlan {
    /// `/summon minecraft:item <pos> {Item:{...}}`: `ItemEntity` с готовой
    /// стопкой, как `SummonCommand.createEntity`.
    pub(super) fn summon_item_nbt(&self, pos: [f64; 3], nbt: Option<&Compound>) -> Option<i32> {
        let stack = nbt
            .and_then(|n| n.get("Item").and_then(Tag::as_compound))
            .and_then(|c| crate::stack_nbt::from_nbt(c, |name| self.item_id(name)))
            .or_else(|| self.item_id("minecraft:stone").map(|i| Stack::new(i, 1)))?;
        Some(self.drop_item(pos, [0.0; 3], stack, std::time::Duration::ZERO))
    }

    /// Пометить убийцу для добычи/статистики (стрелы, трезубец, riptide).
    pub(super) fn set_mob_killer(
        &self,
        id: i32,
        uuid: Uuid,
        slot: i32,
        damage: Option<&'static str>,
    ) {
        if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&id) {
            e.killer = Some((uuid, slot));
            e.killer_damage = damage;
        }
    }

    /// `Player.startAutoSpinAttack`: урон по мобам вокруг и пометка убийцы.
    pub(super) fn riptide_spin(&self, uuid: Uuid, feet: [f64; 3], level: i32) {
        let radius = 3.0 + 0.5 * f64::from(level);
        let mut hits = Vec::new();
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            for (&id, e) in mobs.iter_mut() {
                let p = e.mob.pos;
                let d = ((p[0] - feet[0]).powi(2)
                    + (p[1] - feet[1]).powi(2)
                    + (p[2] - feet[2]).powi(2))
                .sqrt();
                if d > radius {
                    continue;
                }
                let dead = crate::mobs::hurt(
                    &mut e.mob,
                    8.0,
                    crate::mobs::Source::at(feet, Some(uuid.as_u128())),
                    0.3,
                )
                .is_some_and(|dead| dead);
                if dead {
                    e.killer = Some((uuid, -1));
                    e.killer_damage = Some("minecraft:trident");
                }
                hits.push((id, p, dead));
            }
        }
        for (id, pos, dead) in hits {
            self.hub
                .send(None, play::hurt_animation(self.ids.hurt_animation, id, 0.0));
            if dead {
                self.emit_vibration(pos, "minecraft:entity_die");
            }
        }
    }

    /// `MobType.isAquatic`: цель для Impaling.
    pub(super) fn is_aquatic(species: Species) -> bool {
        matches!(
            species.name(),
            "minecraft:drowned"
                | "minecraft:nautilus"
                | "minecraft:zombie_nautilus"
                | "minecraft:guardian"
                | "minecraft:elder_guardian"
                | "minecraft:squid"
                | "minecraft:glow_squid"
                | "minecraft:dolphin"
                | "minecraft:turtle"
                | "minecraft:cod"
                | "minecraft:salmon"
                | "minecraft:tropical_fish"
                | "minecraft:pufferfish"
                | "minecraft:axolotl"
                | "minecraft:tadpole"
        )
    }

    /// Вид и «детёныш ли» моб: для триггеров взаимодействия.
    pub(super) fn mob_interact_info(&self, id: i32) -> Option<(&'static str, bool, MobEquipment)> {
        let mobs = self.sim().mobs.lock().unwrap();
        let e = mobs.get(&id)?;
        let mut equipment = Vec::new();
        for (i, (slot, _)) in mb::EQUIPMENT_SLOTS.iter().enumerate() {
            if let Some(stack) = e.mob.item(i) {
                equipment.push((*slot, self.item_name(stack.item).to_owned(), stack.damage));
            }
        }
        if let Some(armor) = e.mob.body_armor {
            equipment.push(("body", self.item_name(armor.item).to_owned(), armor.damage));
        }
        Some((e.mob.species.name(), e.mob.is_baby(), equipment))
    }

    /// `AbstractChestedHorse.getInventoryColumns`: 5 у осла с сундуком.
    pub(super) fn mob_mount_columns(&self, id: i32) -> usize {
        let mobs = self.sim().mobs.lock().unwrap();
        mobs.get(&id).filter(|e| e.mob.chested).map_or(0, |e| {
            if matches!(e.mob.species, Species::Llama | Species::TraderLlama) {
                usize::from(e.mob.llama_strength.clamp(1, 5))
            } else {
                5
            }
        })
    }

    /// `AbstractHorse.inventory`: слоты седла (0) и брони (1).
    pub(super) fn mob_mount_equipment(&self, id: i32) -> [Option<Stack>; 2] {
        let saddle = self.item_id("minecraft:saddle");
        let mobs = self.sim().mobs.lock().unwrap();
        let Some(e) = mobs.get(&id) else {
            return [None, None];
        };
        let saddle = if e.mob.horse_saddle {
            saddle.map(|item| Stack::new(item, 1))
        } else {
            None
        };
        // `HorseInventoryMenu$2.isActive`: слот брони активен только у
        // `#minecraft:can_wear_horse_armor` и у лам (ковёр).
        let body = if crate::mobs::mount_supports_body_armor(e.mob.species) {
            e.mob.body_armor
        } else {
            None
        };
        [saddle, body]
    }

    /// Синхронизация слотов 0..2 из `HorseInventoryMenu` в моба.
    pub(super) fn set_mob_mount_equipment(&self, id: i32, slots: &[Option<Stack>]) {
        let (old_saddle, old_armor, species) = {
            let mobs = self.sim().mobs.lock().unwrap();
            let Some(e) = mobs.get(&id) else {
                return;
            };
            (e.mob.horse_saddle, e.mob.body_armor, e.mob.species)
        };
        let saddle = slots.first().copied().flatten();
        let armor_supported = crate::mobs::mount_supports_body_armor(species);
        let armor = slots.get(1).copied().flatten().filter(|_| armor_supported);
        if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&id) {
            e.mob.horse_saddle = saddle.is_some();
            if armor_supported {
                e.mob.body_armor = armor;
            }
        }
        let mut worn = Vec::new();
        if saddle.is_some() != old_saddle {
            worn.push((7, saddle.map(|s| Stack { count: 1, ..s })));
        }
        if armor != old_armor {
            worn.push((6, armor.map(|s| Stack { count: 1, ..s })));
        }
        if !worn.is_empty() {
            self.hub
                .send_about(id, play::set_equipment(self.ids.set_equipment, id, &worn));
        }
    }

    /// `Entity.getDisplayName` для заголовка `InventoryOpenEvent`.
    pub(super) fn mob_mount_title(&self, id: i32) -> serde_json::Value {
        let mobs = self.sim().mobs.lock().unwrap();
        let Some(e) = mobs.get(&id) else {
            return serde_json::json!({"translate": "entity.minecraft.donkey"});
        };
        e.mob.custom_name.as_ref().map_or_else(
            || {
                let key = format!(
                    "entity.minecraft.{}",
                    e.mob
                        .species
                        .name()
                        .strip_prefix("minecraft:")
                        .unwrap_or(e.mob.species.name())
                );
                serde_json::json!({"translate": key})
            },
            |n| serde_json::json!({"text": n}),
        )
    }

    /// `AbstractHorse.inventory`: содержимое сундука (15 слотов).
    pub(super) fn mob_mount_slots(&self, id: i32) -> Vec<Option<Stack>> {
        let mobs = self.sim().mobs.lock().unwrap();
        mobs.get(&id).map_or_else(
            || vec![None; 15],
            |e| {
                if e.mob.chested {
                    e.mob.chest_items.to_vec()
                } else {
                    Vec::new()
                }
            },
        )
    }

    /// Записать содержимое сундука обратно в `AbstractHorse.inventory`.
    pub(super) fn set_mob_mount_slots(&self, id: i32, slots: &[Option<Stack>]) {
        if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&id) {
            for (dst, src) in e.mob.chest_items.iter_mut().zip(slots) {
                *dst = *src;
            }
        }
    }

    /// `AbstractHorse.doPlayerRide`: посадить игрока верхом и разослать
    /// `set_passengers`. Приручённой нужна взрослость и седло, дикую
    /// взрослую лошадь так же сажают для приручения (`RunAroundLikeCrazy`).
    pub(super) fn mount_horse(&self, uuid: Uuid, entity_id: i32, horse: i32) -> bool {
        let desc = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .get(&horse)
            .map(|e| (e.mob.species.name(), e.mob.pos));
        if let Some((kind, pos)) = desc
            && self.vehicle_cancelled(Event::VehicleEnter, uuid, kind, horse, pos)
        {
            return false;
        }
        let (pos, horse_uuid, passengers) = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let Some(seat) = mobs.get(&horse).and_then(|e| e.player_seat(&mobs, horse)) else {
                return false;
            };
            let Some(e) = mobs.get_mut(&horse) else {
                return false;
            };
            if !e.mob.alive() {
                return false;
            }
            let baby = e.mob.is_baby();
            if !crate::mobs::horse_can_mount(e.mob.species, e.mob.tamed, e.mob.horse_saddle, baby) {
                return false;
            }
            if !e.mob.tamed && e.mob.horse_tame_threshold < 0 {
                // `AbstractHorse.mobInteract`: порог приручения выбирается
                // при первом заходе верхом на дикую лошадь.
                let max = crate::mobs::horse_max_temper(e.mob.species);
                e.mob.horse_tame_threshold = crate::mobs::horse_tame_threshold(rand::random(), max);
            }
            if seat == 0 {
                e.rider = Some((uuid, entity_id));
            } else {
                e.rear_rider = Some((uuid, entity_id));
            }
            e.mob.ridden = true;
            if e.mob.species.is_nautilus() {
                e.mob.nav.stop();
                e.mob.nautilus_input = 0;
            }
            e.mob.target = None;
            e.mob.horse_tame_check = 0;
            (e.mob.pos, e.mob.uuid, reseat(&mut mobs, horse))
        };
        self.link_rider(uuid, Uuid::from_u128(horse_uuid));
        self.send_passengers(horse, &passengers);
        self.emit_vibration_from(pos, "minecraft:entity_mount", uuid);
        true
    }

    /// `Entity.stopRiding`: снять игрока и вернуть точку высадки.
    /// У верблюда задний пассажир после схода переднего становится управляющим.
    pub(super) fn leave_horse(&self, uuid: Uuid, yaw: f32) -> Option<[f64; 3]> {
        let (id, pos, passengers) = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let (&id, e) = mobs.iter_mut().find(|(_, e)| {
                e.rider.is_some_and(|r| r.0 == uuid) || e.rear_rider.is_some_and(|r| r.0 == uuid)
            })?;
            if e.rider.is_some_and(|r| r.0 == uuid) {
                e.rider = e.rear_rider.take();
            } else {
                e.rear_rider = None;
            }
            e.mob.ridden = e.rider.is_some() || e.rear_rider.is_some();
            if e.mob.species.is_nautilus() {
                nautilus::clear_input(&mut e.mob);
            }
            (id, e.mob.pos, reseat(&mut mobs, id))
        };
        self.unlink_rider(uuid);
        self.send_passengers(id, &passengers);
        self.emit_vibration_from(pos, "minecraft:entity_dismount", uuid);
        Some(self.dismount_spot(pos, yaw))
    }

    /// `ServerGamePacketListenerImpl.handleMoveVehicle` для лошади.
    pub(super) fn drive_horse(&self, uuid: Uuid, pos: [f64; 3], yaw: f32) -> Option<[f64; 3]> {
        if !pos.iter().all(|v| v.is_finite()) || !yaw.is_finite() {
            return None;
        }
        let now = self.game_time.load(Ordering::Relaxed);
        let border = self.border_at(now);
        let (id, pos, corrected, pitch) = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let (&id, e) = mobs
                .iter_mut()
                .find(|(_, e)| e.rider.is_some_and(|r| r.0 == uuid))?;
            if (e.mob.species.is_nautilus() || e.mob.species == Species::CamelHusk)
                && !e.mob.horse_saddle
            {
                return None;
            }
            let clipped = border.clip_movement(now, e.mob.pos, pos, e.mob.size().0);
            let corrected = clipped != pos;
            e.mob.pos = clipped;
            e.mob.yaw = yaw;
            e.mob.head_yaw = yaw;
            (id, clipped, corrected, e.mob.pitch)
        };
        self.hub.send_about_except(
            if corrected { None } else { Some(uuid) },
            id,
            play::teleport_entity(self.ids.teleport_entity, id, pos, yaw, pitch, false),
        );
        Some(pos)
    }

    /// `AbstractHorse.getJumpPower`: прыжок всадника.
    pub(super) fn horse_jump(&self, uuid: Uuid) {
        let Some((id, vel)) = ({
            let mut mobs = self.sim().mobs.lock().unwrap();
            mobs.iter_mut()
                .find(|(_, e)| e.rider.is_some_and(|r| r.0 == uuid))
                .and_then(|(&id, e)| {
                    if e.mob.species.is_camel() || e.mob.species.is_nautilus() || !e.mob.on_ground {
                        return None;
                    }
                    e.mob.vel[1] = 0.4 + e.mob.horse_jump * 0.4;
                    Some((id, e.mob.vel))
                })
        }) else {
            return;
        };
        self.hub.send_about(
            id,
            play::set_entity_motion(self.ids.set_entity_motion, id, vel),
        );
    }

    /// `Strider.boost`/`ItemBasedSteering.boost`: взбадривает страйдера
    /// грибом на палке. Возвращает `false`, если буст уже идёт.
    pub(super) fn strider_boost(&self, uuid: Uuid) -> bool {
        let id = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let Some((&id, e)) = mobs
                .iter_mut()
                .find(|(_, e)| e.rider.is_some_and(|r| r.0 == uuid))
            else {
                return false;
            };
            if e.mob.species != Species::Strider
                || !e.mob.horse_saddle
                || e.mob.is_baby()
                || e.mob.strider_boosting
            {
                return false;
            }
            e.mob.strider_boosting = true;
            e.mob.strider_boost_time = 0;
            e.mob.strider_boost = mb::strider_boost_total(rand::random());
            id
        };
        self.refresh_mob_meta(id);
        true
    }

    /// `Camel.stopJumping`: отпускание прыжка верхом запускает DASH.
    pub(super) fn camel_stop_jump(&self, uuid: Uuid) {
        let (id, pos, sound) = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let Some((&id, e)) = mobs
                .iter_mut()
                .find(|(_, e)| e.rider.is_some_and(|r| r.0 == uuid))
            else {
                return;
            };
            if !e.mob.species.is_camel() || !e.mob.horse_saddle {
                return;
            }
            let sitting = e.mob.camel_last_pose_tick < 0;
            if !crate::mobs::camel_dash_ready(sitting, e.mob.camel_dash_cooldown) {
                return;
            }
            e.mob.camel_dash = true;
            e.mob.camel_dash_ticks = crate::mobs::CAMEL_DASH_TICKS;
            e.mob.camel_dash_cooldown = crate::mobs::CAMEL_DASH_COOLDOWN;
            (id, e.mob.pos, e.mob.sound("dash"))
        };
        self.play_sound(None, &sound, crate::sounds::NEUTRAL, pos, 1.0, 1.0);
        self.refresh_mob_meta(id);
    }

    fn mob_type(&self, s: Species) -> i32 {
        // Собран при старте по `Species::ALL`; без него (тесты) — по имени.
        self.survival
            .mob_entity_types
            .get(s as usize)
            .or_else(|| self.survival.entity_types.get(s.name()))
            .copied()
            .unwrap_or_default()
    }

    fn mob_packets(&self, id: i32, m: &Mob) -> Vec<Vec<u8>> {
        let name = m
            .custom_name
            .as_ref()
            .map(|n| serde_json::json!({ "text": n }));
        // Флаг детёныша (индекс 16) — у `AgeableMob` и зомби; у крипера и
        // паука на 16 свои поля.
        let ageable = m.species.is_ageable() || m.species.is_zombie_like();
        let mut out = vec![
            play::add_entity_moving(
                self.ids.add_entity,
                id,
                Uuid::from_u128(m.uuid),
                self.mob_type(m.species),
                m.pos,
                m.vel,
                m.yaw,
                m.pitch,
                0,
            ),
            play::rotate_head(self.ids.rotate_head, id, m.head_yaw),
            play::mob_data(
                self.ids.set_entity_data,
                id,
                m.health,
                ageable.then_some(m.is_baby()),
                (m.species == Species::Sheep).then_some(m.color | u8::from(m.sheared) << 4),
                name.as_ref(),
            ),
        ];
        let meta = MobMeta::of(m).fields(
            m.species,
            Some(MobMeta {
                swell_dir: -1,
                ..MobMeta::default()
            }),
        );
        if !meta.is_empty() {
            out.push(play::entity_meta(self.ids.set_entity_data, id, &meta));
        }
        // `ClientboundUpdateMobEffectPacket` для активных эффектов моба.
        for fx in &m.effects {
            out.push(chunkwake_protocol::inventory::update_mob_effect(
                self.ids.update_mob_effect,
                id,
                fx.id,
                fx.amplifier as i32,
                fx.duration,
                fx.flags(),
            ));
        }
        // `DATA_EFFECT_PARTICLES`/`DATA_EFFECT_AMBIENCE_ID`: клиент рисует
        // частицы эффектов сам по метаданным.
        let (colors, ambient) = self.effect_particles(&m.effects);
        if !colors.is_empty()
            && let Some(&particle) = self
                .particle_types
                .lock()
                .unwrap()
                .get("minecraft:entity_effect")
        {
            out.push(play::entity_meta(
                self.ids.set_entity_data,
                id,
                &[
                    (10, play::Meta::Particles { particle, colors }),
                    (11, play::Meta::Bool(ambient)),
                ],
            ));
        }
        // `EntityEquipment`: все надетые предметы (`set_equipment`).
        let mut worn: Vec<(u8, Slot)> = mb::EQUIPMENT_SLOTS
            .iter()
            .enumerate()
            .filter_map(|(i, (_, id))| m.item(i).map(|s| (*id, Some(s))))
            .collect();
        if let Some(armor) = m.body_armor {
            worn.push((6, Some(armor)));
        }
        // `CopperGolem.EQUIPMENT_SLOT_ANTENNA` (`EquipmentSlot.SADDLE`).
        if let Some(antenna) = m.antenna {
            worn.push((7, Some(antenna)));
        }
        if m.horse_saddle
            && let Some(saddle) = self.item_id("minecraft:saddle")
        {
            worn.push((7, Some(Stack::new(saddle, 1))));
        }
        if !worn.is_empty() {
            out.push(play::set_equipment(self.ids.set_equipment, id, &worn));
        }
        out
    }

    /// `Mob.populateDefaultEquipmentSlots` + `Zombie`/`AbstractSkeleton`:
    /// броня по `special_multiplier`, оружие с шансом от сложности. Затем
    /// `populateDefaultEquipmentEnchantments`: чары из `mob_spawn_equipment`.
    fn populate_equipment(&self, m: &mut Mob) {
        let difficulty = self.difficulty().id();
        let special =
            mb::cube::special_multiplier(difficulty, self.day_time.load(Ordering::Relaxed));
        let mut rng = || rand::random::<f32>();
        let mut gear = mb::random_equipment(m.species, difficulty, special, &mut rng);
        match m.species {
            // `Pillager.populateDefaultEquipmentSlots`: арбалет.
            Species::Pillager => gear.push((0, "minecraft:crossbow")),
            // `Illusioner.finalizeSpawn`: лук в главной руке.
            Species::Illusioner => gear.push((0, "minecraft:bow")),
            // `Vindicator.populateDefaultEquipmentSlots`: железный топор.
            Species::Vindicator => gear.push((0, "minecraft:iron_axe")),
            // `Piglin.finalizeSpawn`/`populateDefaultEquipmentSlots`: взрослому
            // арбалет (½) или золотое копьё (1/10 остального) / меч, и каждая
            // золотая броня с шансом 0.1.
            Species::Piglin if !m.is_baby() => {
                let weapon = if rng() < 0.5 {
                    "minecraft:crossbow"
                } else if (rng() * 10.0) as u32 == 0 {
                    "minecraft:golden_spear"
                } else {
                    "minecraft:golden_sword"
                };
                gear.push((0, weapon));
                for (slot, name) in [
                    (5, "minecraft:golden_helmet"),
                    (4, "minecraft:golden_chestplate"),
                    (3, "minecraft:golden_leggings"),
                    (2, "minecraft:golden_boots"),
                ] {
                    if rng() < 0.1 {
                        gear.push((slot, name));
                    }
                }
            }
            _ => {}
        }
        for (slot, name) in gear {
            if slot >= 2 && m.item(slot).is_some() {
                continue;
            }
            if let Some(item) = self.item_id(name) {
                m.set_item(slot, Some(Stack::new(item, 1)));
            }
        }
        // `Mob.enchantSpawnedEquipment`: оружие — `0.25 × special`, броня —
        // `0.5 × special`; стоимость `EnchantmentsByCostWithDifficulty`
        // (`min_cost 5`, `max_cost_span 17`) и чары тега
        // `#minecraft:on_mob_spawn_equipment`.
        let mut r = crate::enchanting::JavaRandom::new(rand::random::<i64>());
        let span = (special * 17.0) as i32;
        for (slot, chance) in [(0usize, 0.25f32), (2, 0.5), (3, 0.5), (4, 0.5), (5, 0.5)] {
            let Some(stack) = m.item(slot) else { continue };
            if r.next_float() >= chance * special {
                continue;
            }
            let cost = 5 + r.below(span + 1);
            let list = crate::enchanting::mob_spawn_enchantments(
                &self.survival.enchanting,
                self.item_name(stack.item),
                cost,
                &mut r,
            );
            if list.is_empty() {
                continue;
            }
            let mut extra = (*chunkwake_protocol::components::get(stack.extra)).clone();
            extra.enchantments = list;
            m.set_item(
                slot,
                Some(Stack {
                    extra: chunkwake_protocol::components::intern(extra),
                    ..stack
                }),
            );
        }
    }

    /// Новый моб в мире; возвращает ID сущности. `reason` — причина для
    /// `CreatureSpawnEvent` (`None` — без события: спавн по запросу плагина).
    pub(crate) fn spawn_mob(
        &self,
        species: Species,
        pos: [f64; 3],
        yaw: f32,
        baby: bool,
        reason: Option<&str>,
    ) -> Option<i32> {
        self.spawn_mob_with(species, pos, yaw, baby, reason, |_| {})
    }

    /// [`Self::spawn_mob`] с правкой моба до рассылки (`setup`: размер детей
    /// слизня, имя и постоянство от родителя) и `finalizeSpawn`.
    pub(crate) fn spawn_mob_with(
        &self,
        species: Species,
        pos: [f64; 3],
        yaw: f32,
        baby: bool,
        reason: Option<&str>,
        setup: impl FnOnce(&mut Mob),
    ) -> Option<i32> {
        self.spawn_mob_final(species, pos, yaw, baby, reason, true, setup)
    }

    /// `/summon <entity> <pos> <nbt>`: в ванили с NBT `finalize = false`,
    /// поэтому случайного снаряжения нет — только то, что в NBT.
    pub(crate) fn spawn_mob_nbt(
        &self,
        species: Species,
        pos: [f64; 3],
        yaw: f32,
        nbt: &Compound,
    ) -> Option<i32> {
        self.spawn_mob_final_saved(
            species,
            pos,
            yaw,
            false,
            Some("COMMAND"),
            false,
            Some(nbt),
            |m| {
                self.apply_mob_nbt(m, nbt);
            },
        )
    }

    /// `Zombie.finalizeSpawn` -> `Chicken`-наездник (`setChickenJockey`).
    /// Отдельный не-обобщённый метод: вызов `spawn_mob_with` из обобщённого
    /// `spawn_mob_final` иначе рекурсивно разворачивает замыкания на этапе
    /// компиляции.
    fn spawn_chicken_jockey(&self, pos: [f64; 3], yaw: f32) -> Option<i32> {
        let setup: fn(&mut Mob) = |c| c.chicken_jockey = true;
        self.spawn_mob_final(
            Species::Chicken,
            pos,
            yaw,
            false,
            Some("JOCKEY"),
            true,
            setup,
        )
    }

    /// `EntityType.loadEntityRecursive`: пассажир `CamelHusk` из NBT. Отдельный
    /// метод разрывает рекурсивную мономорфизацию `spawn_mob_final_saved`.
    fn spawn_saved_camel_husk_rider(
        &self,
        kind: Species,
        pos: [f64; 3],
        yaw: f32,
        reason: Option<&str>,
        tag: &Compound,
    ) -> Option<i32> {
        self.spawn_mob_final_saved(kind, pos, yaw, false, reason, false, Some(tag), |m| {
            self.apply_mob_nbt(m, tag);
        })
    }

    fn spawn_biome_tag(&self, pos: [f64; 3], tag: &str) -> bool {
        self.biome_name_at(pos.map(|v| v.floor() as i32))
            .is_some_and(|name| {
                self.survival
                    .biome_tags
                    .get(tag)
                    .is_some_and(|set| set.contains(name.as_str()))
            })
    }

    fn finalize_zombie_nautilus(&self, m: &mut Mob, reason: Option<&str>) {
        m.persistent |= reason == Some("STRUCTURE");
        m.nautilus_warm =
            self.spawn_biome_tag(m.pos, "minecraft:spawns_coral_variant_zombie_nautilus");
        mb::nautilus_init_memories(m);
    }

    // `create(JOCKEY)` и `finalizeSpawn` имеют разные причины. Как и у
    // курицы, отдельный метод разрывает рекурсивную мономорфизацию.
    fn spawn_nautilus_jockey_at(
        &self,
        pos: [f64; 3],
        yaw: f32,
        reason: Option<&str>,
    ) -> Option<i32> {
        self.spawn_mob_final(
            Species::ZombieNautilus,
            pos,
            yaw,
            false,
            Some("JOCKEY"),
            false,
            |mount| self.finalize_zombie_nautilus(mount, reason),
        )
    }

    /// `BaseSpawner`: NBT сущности, затем `finalizeSpawn`.
    pub(crate) fn spawn_mob_spawner(
        &self,
        species: Species,
        pos: [f64; 3],
        yaw: f32,
        nbt: &Compound,
    ) -> Option<i32> {
        self.spawn_mob_final_saved(
            species,
            pos,
            yaw,
            false,
            Some("SPAWNER"),
            true,
            Some(nbt),
            |m| {
                self.apply_mob_nbt(m, nbt);
            },
        )
    }

    /// Общий путь спавна: `finalize` включает `finalizeSpawn` (случайное
    /// снаряжение и размер слизня), `setup` правит моба из NBT.
    #[allow(clippy::too_many_arguments)]
    fn spawn_mob_final(
        &self,
        species: Species,
        pos: [f64; 3],
        yaw: f32,
        baby: bool,
        reason: Option<&str>,
        finalize: bool,
        setup: impl FnOnce(&mut Mob),
    ) -> Option<i32> {
        self.spawn_mob_final_saved(species, pos, yaw, baby, reason, finalize, None, setup)
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_mob_final_saved(
        &self,
        species: Species,
        pos: [f64; 3],
        yaw: f32,
        baby: bool,
        reason: Option<&str>,
        finalize: bool,
        saved: Option<&Compound>,
        setup: impl FnOnce(&mut Mob),
    ) -> Option<i32> {
        let id = self.next_entity_id.fetch_add(1, Ordering::Relaxed);
        let mut m = Mob::new(species, pos, rand::random());
        (m.yaw, m.head_yaw) = (yaw, yaw);
        // `Zombie.finalizeSpawn`: `setCanPickUpLoot` до выбора детёныша,
        // `ZombieGroupData` с `getSpawnAsBabyOdds` (5%). Для `NATURAL` группу
        // считает вызывающий (`NaturalSpawner` делит детёныша на всю группу).
        let zombie_finalize = finalize && species.is_zombie_like() && reason != Some("CONVERSION");
        let zombie_special = zombie_finalize.then(|| {
            mb::cube::special_multiplier(
                self.difficulty().id(),
                self.day_time.load(Ordering::Relaxed),
            )
        });
        let mut baby_now = baby;
        if zombie_finalize {
            if reason != Some("NATURAL") && zombie_spawn_baby(rand::random::<f32>()) {
                baby_now = true;
            }
            if let Some(special) = zombie_special {
                m.can_pick_up_loot = zombie_spawn_can_pick_up_loot(rand::random::<f32>(), special);
            }
        }
        if baby_now && !matches!(species, Species::ZombieNautilus | Species::CamelHusk) {
            m.age = mb::BABY_AGE;
        }
        if species == Species::Sheep {
            m.color = sheep_color(rand::random());
        }
        // `Slime.finalizeSpawn`: случайный размер 1, 2 или 4.
        if finalize && species.is_cube() {
            let special = mb::cube::special_multiplier(
                self.difficulty().id(),
                self.day_time.load(Ordering::Relaxed),
            );
            m.set_size(
                mb::cube::spawn_size(rand::random(), rand::random(), special),
                true,
            );
        }
        // `Goat.finalizeSpawn`: 2% крикливых, 5% с одним рогом.
        if finalize && species == Species::Goat {
            m.goat_screaming = rand::random::<f64>() < 0.02;
            if rand::random::<f64>() < 0.05 {
                if rand::random::<bool>() {
                    m.goat_left_horn = false;
                } else {
                    m.goat_right_horn = false;
                }
            }
        }
        // `Panda.finalizeSpawn`: случайные основной и скрытый гены.
        if finalize && species == Species::Panda {
            m.panda_main_gene = mb::panda_random_gene(rand::random::<u8>());
            m.panda_hidden_gene = mb::panda_random_gene(rand::random::<u8>());
        }
        // `TropicalFish.finalizeSpawn`: случайный узор и цвета (0..12/16).
        if finalize && species == Species::TropicalFish {
            m.tropical_variant = mb::tropical_variant(
                rand::random::<u8>() % 12,
                rand::random::<u8>() % 16,
                rand::random::<u8>() % 16,
            );
        }
        // `Cat.finalizeSpawn`: вариант по структуре/луне и случайный
        // звуковой вариант (`classic`/`royal`).
        if finalize && species == Species::Cat {
            let at = [
                pos[0].floor() as i32,
                pos[1].floor() as i32,
                pos[2].floor() as i32,
            ];
            let black_structure = self.structures_full_at_fn().is_some_and(|full| {
                full(at)
                    .iter()
                    .any(|name| name == "minecraft:swamp_hut" || name == "swamp_hut")
            });
            m.cat_variant = mb::cat_variant_for_spawn(
                rand::random(),
                mb::cat_moon_bright(self.day_time.load(Ordering::Relaxed)),
                black_structure,
            );
            m.cat_sound_variant = mb::cat_random_sound_variant(rand::random());
        }
        // `Wolf.finalizeSpawn`: вариант по биому и случайный звуковой вариант.
        if finalize && species == Species::Wolf {
            let at = [
                pos[0].floor() as i32,
                pos[1].floor() as i32,
                pos[2].floor() as i32,
            ];
            let biome = self.biome_name_at(at);
            let tag = |name: &str| {
                biome.as_ref().is_some_and(|b| {
                    self.survival
                        .biome_tags
                        .get(name)
                        .is_some_and(|set| set.contains(b.as_str()))
                })
            };
            m.wolf_variant = mb::wolf_variant_for_spawn(
                biome.as_deref(),
                tag("minecraft:is_jungle"),
                tag("minecraft:is_savanna"),
                tag("minecraft:is_badlands"),
            );
            m.wolf_sound_variant = mb::wolf_random_sound_variant(rand::random());
        }
        // `Parrot.finalizeSpawn`: случайный цвет 0..=4.
        if finalize && species == Species::Parrot {
            m.parrot_variant = mb::parrot_random_variant(rand::random());
        }
        // `Phantom.finalizeSpawn`: якорь на 5 блоков выше позиции, размер 0.
        if finalize && species == Species::Phantom {
            let b = m.pos.map(|v| v.floor() as i32);
            m.phantom_anchor = Some([b[0], b[1] + 5, b[2]]);
            m.set_phantom_size(0);
        }
        // `Cow`/`Pig`/`Chicken.finalizeSpawn`: вариант по тегам биома и
        // случайный звуковой вариант.
        if finalize && matches!(species, Species::Cow | Species::Pig | Species::Chicken) {
            let at = [
                pos[0].floor() as i32,
                pos[1].floor() as i32,
                pos[2].floor() as i32,
            ];
            let biome = self.biome_name_at(at);
            let tag = |name: &str| {
                biome.as_ref().is_some_and(|b| {
                    self.survival
                        .biome_tags
                        .get(name)
                        .is_some_and(|set| set.contains(b.as_str()))
                })
            };
            let variant = mb::farm_variant_for_biome(
                tag("minecraft:spawns_cold_variant_farm_animals"),
                tag("minecraft:spawns_warm_variant_farm_animals"),
            );
            match species {
                Species::Cow => {
                    m.cow_variant = variant;
                    m.cow_sound_variant = mb::cow_random_sound_variant(rand::random());
                }
                Species::Pig => {
                    m.pig_variant = variant;
                    m.pig_sound_variant = mb::pig_random_sound_variant(rand::random());
                }
                _ => {
                    m.chicken_variant = variant;
                    m.chicken_sound_variant = mb::chicken_random_sound_variant(rand::random());
                }
            }
        }
        // `Zombie.finalizeSpawn`: шанс ломать двери `specialMultiplier × 0.1`.
        if let Some(special) = zombie_special {
            m.can_break_doors = zombie_spawn_can_break_doors(rand::random::<f32>(), special);
        }
        // Внеочередная экипировка мобов (`finalizeSpawn`): броня по сложности,
        // у зомби — случайное оружие, у скелета — лук.
        if finalize && reason != Some("CONVERSION") {
            self.populate_equipment(&mut m);
        }
        // `persistenceRequired` в ванили ставит не причина спавна, а отдельные
        // места: ведро (`Bucketable`), испытательный спавнер, конструкторы
        // древнего стража и медного голема, бирка, подбор предмета. Моб с яйца,
        // из `/summon`, спавнера и плагина вдали исчезает и идёт в лимит мобов.
        m.persistent = matches!(reason, Some("BUCKET" | "TRIAL_SPAWNER"))
            || matches!(species, Species::ElderGuardian | Species::CopperGolem);
        if species == Species::SulfurCube && reason == Some("BUCKET") {
            m.sulfur.from_bucket = true;
        }
        // `PatrollingMonster.finalizeSpawn`: вне патруля, рейда и структуры
        // разбойник с шансом 6% становится капитаном; спавн `PATROL` ставит
        // `patrolling`. Капитан носит зловещее знамя (шанс дропа 2.0).
        if finalize && species.is_raider() {
            // `Pillager`/`Vindicator`/... `finalizeSpawn`: `setCanJoinRaid(true)`.
            m.raider_can_join = true;
            if !matches!(reason, Some("PATROL" | "RAID" | "STRUCTURE"))
                && mb::can_be_patrol_leader(species)
                && rand::random::<f32>() < 0.06
            {
                m.patrol_leader = true;
            }
            if reason == Some("PATROL") {
                m.patrolling = true;
            }
        }
        if finalize && species == Species::Nautilus {
            mb::nautilus_init_memories(&mut m);
        }
        if finalize && species == Species::ZombieNautilus {
            self.finalize_zombie_nautilus(&mut m, reason);
        }
        if finalize && species == Species::CamelHusk {
            m.camel_last_pose_tick = (self.game_time.load(Ordering::Relaxed) - 53).max(0);
        }
        setup(&mut m);
        // `Zombie.finalizeSpawn`: детёныш-зомби с шансом 5% едет на курице
        // (`Chicken` + `setChickenJockey`, причина `JOCKEY`): сначала пробует
        // занять уже стоящую рядом курицу без наездников, иначе (при другой
        // проверке 5%) создаёт новую курицу и садится на неё.
        let mut jockey_vehicle: Option<(i32, bool)> = None;
        if zombie_finalize && m.is_baby() && !m.passenger {
            if chicken_jockey_existing_roll(rand::random::<f32>()) {
                let existing = {
                    let mobs = self.sim().mobs.lock().unwrap();
                    let occupied: std::collections::HashSet<i32> =
                        mobs.values().filter_map(|e| e.vehicle).collect();
                    let size = m.size();
                    mobs.iter()
                        .filter_map(|(&cid, e)| {
                            let c = &e.mob;
                            (c.species == Species::Chicken
                                && c.alive()
                                && e.vehicle.is_none()
                                && !occupied.contains(&cid)
                                && zombie_reaches_chicken(m.pos, size, c.pos, c.size()))
                            .then_some(cid)
                        })
                        .min()
                };
                if let Some(cid) = existing {
                    jockey_vehicle = Some((cid, true));
                }
            } else if chicken_jockey_new_roll(rand::random::<f32>())
                && let Some(cid) = self.spawn_chicken_jockey(m.pos, m.yaw)
            {
                jockey_vehicle = Some((cid, false));
            }
        }
        let (rider_pos, rider_yaw) = (m.pos, m.yaw);
        let nautilus_jockey = finalize
            && species == Species::Drowned
            && finalize_drowned(
                &mut m,
                reason,
                |name| self.item_id(name),
                rand::random,
                || self.spawn_biome_tag(rider_pos, FREQUENT_DROWNED),
            );
        // `Piglin.finalizeSpawn` -> `PiglinAi.initMemories`: ближайшая охота
        // на хоглина не раньше 30–120 секунд.
        if finalize && species == Species::Piglin {
            m.piglin_hunted_recently = 600 + rand::random::<u32>() % 1801;
        }
        // `Spider.finalizeSpawn`: на сложной сложности шанс
        // `0.1 × specialMultiplier` (1.5) даёт один эффект навсегда.
        if finalize
            && matches!(species, Species::Spider | Species::CaveSpider)
            && self.difficulty() == Difficulty::Hard
            && rand::random::<f32>() < 0.15
            && let Some(effect) = self
                .survival
                .effects
                .get(spider_effect(rand::random()))
                .copied()
        {
            m.add_effect(crate::survival::Effect::plain(effect, 0, -1));
        }
        if finalize && m.patrol_leader && species.is_raider() && m.equipment[5].is_none() {
            m.raid_leader = true;
            m.equipment[5] = self.ominous_banner();
            m.drop_chances[5] = 2.0;
        }
        let packets = self.mob_packets(id, &m);
        let tracked = self.mob_tracked(id, &m);
        let entry = match saved {
            Some(tag) => MobEntry::saved(m, tag),
            None => MobEntry::new(m),
        };
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            if saved.is_some_and(|tag| tag.contains_key("UUID"))
                && mobs.values().any(|e| e.mob.uuid == entry.mob.uuid)
            {
                return None;
            }
            mobs.insert(id, entry);
        }
        self.mark_work();
        // Моб уже в мире (плагин может спросить о нём), но клиентам — только после события.
        if let Some(reason) = reason
            && self
                .sync_event(Event::CreatureSpawn, || {
                    format!(
                        "{id} {} {} {} {} {reason}",
                        species.short(),
                        pos[0],
                        pos[1],
                        pos[2]
                    )
                })
                .is_some_and(|r| r.trim() == "c")
        {
            self.sim().mobs.lock().unwrap().remove(&id);
            return None;
        }
        if !self.sim().mobs.lock().unwrap().contains_key(&id) {
            return None;
        }
        if matches!(reason, Some("COMMAND" | "SPAWNER")) {
            self.emit_vibration(pos, "minecraft:entity_place");
        }
        // Три пакета спавна — одной рассылкой: одно сжатие и одно
        // пробуждение получателей вместо трёх.
        self.hub.spawn_tracked(tracked, packets);
        // После CreatureSpawn: отмена появления утопленника не оставит пустого маунта.
        if nautilus_jockey
            && let Some(mount) = self.spawn_nautilus_jockey_at(rider_pos, rider_yaw, reason)
        {
            jockey_vehicle = Some((mount, false));
        }
        // Курица-наездник: флаг `Chicken.setChickenJockey` (не синхронизируется,
        // только NBT/поведение) и посадка зомби (`startRiding`).
        if let Some((vehicle, is_existing)) = jockey_vehicle {
            {
                let mut mobs = self.sim().mobs.lock().unwrap();
                if is_existing && let Some(c) = mobs.get_mut(&vehicle) {
                    c.mob.chicken_jockey = true;
                }
                if let Some(z) = mobs.get_mut(&id) {
                    z.set_vehicle(Some(vehicle));
                }
            }
            self.hub.send_about(
                vehicle,
                play::set_passengers(self.ids.set_passengers, vehicle, &[id]),
            );
        }
        // `Spider.finalizeSpawn`: с шансом 1/100 сверху появляется скелет
        // (`EntitySpawnReason.JOCKEY`) и сразу садится на паука.
        if finalize
            && matches!(species, Species::Spider | Species::CaveSpider)
            && spider_jockey(rand::random())
            && let Some(jockey) = self.spawn_mob(Species::Skeleton, pos, yaw, false, Some("JOCKEY"))
        {
            if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&jockey) {
                e.set_vehicle(Some(id));
            }
            self.hub.send_about(
                id,
                play::set_passengers(self.ids.set_passengers, id, &[jockey]),
            );
        }
        if species == Species::CamelHusk
            && let Some(list) = saved
                .and_then(|tag| tag.get("Passengers"))
                .and_then(Tag::as_list)
        {
            let riders: Vec<_> = list
                .iter()
                .filter_map(|item| {
                    let tag = item.as_compound()?;
                    let kind = Species::from_name(tag.get("id")?.as_str()?)?;
                    if !matches!(kind, Species::Husk | Species::Parched) {
                        return None;
                    }
                    self.spawn_saved_camel_husk_rider(kind, pos, yaw, reason, tag)
                })
                .take(2)
                .collect();
            self.seat_camel_husk(id, &riders);
        }
        Some(id)
    }

    fn seat_camel_husk(&self, mount: i32, riders: &[i32]) {
        let ids = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let Some(e) = mobs.get(&mount) else { return };
            let mut seat = usize::from(e.rider.is_some()) + usize::from(e.rear_rider.is_some());
            for &id in riders {
                if seat == 2 {
                    break;
                }
                if let Some(r) = mobs.get_mut(&id)
                    && r.vehicle.is_none()
                    && r.mob.alive()
                {
                    r.set_vehicle(Some(mount));
                    r.vehicle_seat = seat as u8;
                    seat += 1;
                }
            }
            reseat(&mut mobs, mount)
        };
        if !ids.is_empty() {
            self.hub.send_about(
                mount,
                play::set_passengers(self.ids.set_passengers, mount, &ids),
            );
        }
    }

    pub(super) fn removed_mob_passengers(&self, id: i32, entry: &MobEntry) -> Option<Vec<i32>> {
        let mut mobs = self.sim().mobs.lock().unwrap();
        if entry.mob.species == Species::CamelHusk {
            detach_riders(&mut mobs, id);
        }
        let v = entry.vehicle?;
        mobs.contains_key(&v).then(|| reseat(&mut mobs, v))
    }

    /// Слежение за мобами: ID, позиция и дальность вида.
    pub(super) fn track_mobs(
        &self,
        out: &mut Vec<Tracked>,
        jockeys: &mut Vec<super::tracking::Jockey>,
    ) {
        use super::tracking::Jockey;
        let mobs = self.sim().mobs.lock().unwrap();
        for (&id, e) in mobs.iter() {
            if let Some(vehicle) = e.vehicle
                && mobs.contains_key(&vehicle)
            {
                jockeys.push(Jockey {
                    vehicle,
                    rider: id,
                    seat: e.vehicle_seat,
                    player: false,
                });
            }
            if e.mob.species == Species::CamelHusk {
                for (seat, rider) in [e.rider, e.rear_rider].into_iter().enumerate() {
                    if let Some((_, player)) = rider {
                        jockeys.push(Jockey {
                            vehicle: id,
                            rider: player,
                            seat: seat as u8,
                            player: true,
                        });
                    }
                }
            }
            out.push(Tracked {
                id,
                pos: e.mob.pos,
                range: self.tracking_range(self.mob_type(e.mob.species)),
            });
        }
        jockeys.sort_unstable_by_key(|j| (j.vehicle, j.order()));
    }

    /// Пакеты спавна моба для нового зрителя (`ServerEntity.sendPairingData`).
    pub(super) fn mob_spawn(&self, id: i32) -> Option<Vec<Vec<u8>>> {
        let mobs = self.sim().mobs.lock().unwrap();
        let e = mobs.get(&id)?;
        let mut out = self.mob_packets(id, &e.mob);
        let flags = (u8::from(e.aggressive) * 4) | u8::from(e.mob.no_ai);
        if flags != 0 {
            out.push(play::mob_flags(self.ids.set_entity_data, id, flags));
        }
        Some(out)
    }

    fn mob_tracked(&self, id: i32, m: &Mob) -> Tracked {
        Tracked {
            id,
            pos: m.pos,
            range: self.tracking_range(self.mob_type(m.species)),
        }
    }

    /// Тик мобов: ИИ, физика, рассылка движений, звуки, исчезновение мёртвых.
    /// `EntityTargetEvent`/`EntityTargetLivingEntityEvent` пачкой после
    /// ИИ мобов: строка на смену цели `id вид ЦЕЛЬ` (`P uuid`, `M id вид`,
    /// `-` — забыл цель). Ответ — строка на каждую: `c` возвращает прежнюю
    /// цель. Цель меняется внутри шага ИИ, поэтому отмена действует со
    /// следующего тика (у Paper — до смены).
    fn target_events(&self, changes: Vec<(i32, Species, Option<u128>, Option<u128>)>) {
        let players: std::collections::HashSet<u128> = self
            .hub
            .players
            .lock()
            .unwrap()
            .values()
            .map(|p| p.entry.uuid.as_u128())
            .collect();
        let mob_of: HashMap<u128, (i32, Species)> = {
            let mobs = self.sim().mobs.lock().unwrap();
            changes
                .iter()
                .filter_map(|c| c.3)
                .filter(|t| !players.contains(t))
                .filter_map(|t| {
                    mobs.iter()
                        .find(|(_, e)| e.mob.uuid == t)
                        .map(|(&id, e)| (t, (id, e.mob.species)))
                })
                .collect()
        };
        let mut arg = String::new();
        for (id, species, _, new) in &changes {
            if !arg.is_empty() {
                arg.push('\n');
            }
            let target = match new {
                None => "-".to_owned(),
                Some(t) if players.contains(t) => format!("P {}", Uuid::from_u128(*t)),
                Some(t) => match mob_of.get(t) {
                    Some((tid, ts)) => format!("M {tid} {}", ts.short()),
                    None => "-".to_owned(),
                },
            };
            arg.push_str(&format!("{id} {} {target}", species.short()));
        }
        let Some(reply) = self.sync_event(Event::EntityTarget, || arg) else {
            return;
        };
        let mut mobs = self.sim().mobs.lock().unwrap();
        for ((id, _, old, _), line) in changes.iter().zip(reply.split('\n')) {
            if line.trim() == "c"
                && let Some(e) = mobs.get_mut(id)
            {
                e.mob.target = *old;
            }
        }
    }

    pub(super) fn tick_mobs(&self) {
        let pending = std::mem::take(&mut *self.sim().structure_entities.lock().unwrap());
        for nbt in &pending {
            self.spawn_structure_entity_tag(nbt);
        }
        let loaded = std::mem::take(&mut *self.sim().mobs_loaded.lock().unwrap());
        if !loaded.is_empty() {
            // Все пакеты появления с диска — одной рассылкой.
            let mut restored = std::collections::HashSet::new();
            for (e, passengers) in loaded {
                restored.insert(e.mob.uuid);
                let id = self.next_entity_id.fetch_add(1, Ordering::Relaxed);
                let packets = self.mob_packets(id, &e.mob);
                let tracked = self.mob_tracked(id, &e.mob);
                self.sim().mobs.lock().unwrap().insert(id, e);
                self.hub.spawn_tracked(tracked, packets);
                let mut ids = Vec::with_capacity(passengers.len());
                for (seat, mut rider) in passengers.into_iter().enumerate() {
                    restored.insert(rider.mob.uuid);
                    let rid = self.next_entity_id.fetch_add(1, Ordering::Relaxed);
                    rider.set_vehicle(Some(id));
                    rider.vehicle_seat = seat as u8;
                    let packets = self.mob_packets(rid, &rider.mob);
                    let tracked = self.mob_tracked(rid, &rider.mob);
                    self.sim().mobs.lock().unwrap().insert(rid, rider);
                    self.hub.spawn_tracked(tracked, packets);
                    ids.push(rid);
                }
                if !ids.is_empty() {
                    self.hub
                        .send_about(id, play::set_passengers(self.ids.set_passengers, id, &ids));
                }
            }
            let mut parked = self.sim().parked_mobs.lock().unwrap();
            for list in parked.values_mut() {
                list.retain(|c| compound_uuid(c).is_none_or(|u| !restored.contains(&u)));
            }
            parked.retain(|_, list| !list.is_empty());
            drop(parked);
            self.mark_work();
        }
        // Сердца крикинга тикают и без живых мобов: именно они поднимают
        // защитника, когда рядом появляется игрок.
        self.tick_creaking_hearts();
        if self.sim().mobs.lock().unwrap().is_empty() {
            return;
        }
        // Мобы вне радиуса симуляции спят: как в ванили, где тик идёт только
        // по чанкам рядом с игроками.
        let simulated = self.simulated_set();
        // Без игроков, форсед-чанков и набора симуляции мобы спят: пустой
        // набор — это ещё и режим лабораторий, но не «тикать всё».
        if simulated.is_empty()
            && self.hub.players.lock().unwrap().is_empty()
            && self.sim().forced.lock().unwrap().is_empty()
        {
            return;
        }
        let awake = |pos: [f64; 3]| {
            simulated.is_empty()
                || simulated.contains(&((pos[0].floor() as i32) >> 4, (pos[2].floor() as i32) >> 4))
        };
        // Игроки и еда в руках (основная и вторая). Строки берутся один раз
        // на тик, а не на каждого моба: раньше здесь на моба строился `Vec`
        // с `is_food` по строкам предметов.
        let dim = self.active_dim();
        let in_water = |p: [f64; 3]| {
            self.block([
                p[0].floor() as i32,
                (p[1] + 0.1).floor() as i32,
                p[2].floor() as i32,
            ])
            .is_some_and(|s| self.water_at(Some(s)))
        };
        mb::set_crossbow_item(self.item_id("minecraft:crossbow"));
        // Кого монстры могут атаковать: игроки этого мира не в творческом.
        let mut prey: Vec<mb::Prey> = Vec::new();
        let mut player_modes: FastMap<u128, u8> = FastMap::default();
        let mut warden_players: FastSet<u128> = FastSet::default();
        let mut known_speed: Vec<(u128, f64)> = Vec::new();
        let hands: Vec<Hands> = {
            let live = self.live.lock().unwrap();
            let mut players = self.hub.players.lock().unwrap();
            players
                .values_mut()
                .filter(|p| p.collects && p.dimension == dim)
                .map(|p| {
                    let dx = p.pos[0] - p.known_from[0];
                    let dy = p.pos[1] - p.known_from[1];
                    let dz = p.pos[2] - p.known_from[2];
                    let speed2 = dx * dx + dy * dy + dz * dz;
                    // Телепорт и лаг не считаются бегом: иначе куб улетает на пол-блока.
                    let speed = if speed2 > 4.0 { 0.0 } else { speed2.sqrt() };
                    p.known_from = p.pos;
                    known_speed.push((p.entry.uuid.as_u128(), speed));
                    let l = live.get(&p.entry.uuid);
                    player_modes.insert(p.entry.uuid.as_u128(), l.map_or(0, |l| l.game_mode));
                    let swimming = in_water(p.pos) && l.is_some_and(|l| l.sprinting);
                    if l.is_none_or(|l| matches!(l.game_mode, 0 | 2)) {
                        warden_players.insert(p.entry.uuid.as_u128());
                    }
                    if l.is_none_or(|l| l.game_mode != 1) {
                        // `#piglin_safe_armor`: любая золотая часть брони (5–8).
                        let gold = l.is_some_and(|l| {
                            (5..=8).any(|i| {
                                l.slots[i].is_some_and(|s| {
                                    matches!(
                                        self.item_name(s.item),
                                        "minecraft:golden_helmet"
                                            | "minecraft:golden_chestplate"
                                            | "minecraft:golden_leggings"
                                            | "minecraft:golden_boots"
                                    )
                                })
                            })
                        });
                        prey.push(mb::Prey {
                            kind: crate::mobs::PreyKind::Player,
                            uuid: p.entry.uuid.as_u128(),
                            pos: p.pos,
                            swimming,
                            gold,
                            sprinting: l.is_some_and(|l| l.sprinting),
                        });
                    }
                    let held = l.map_or([None, None], |l| {
                        [
                            l.slots[36 + l.selected].map(|s| self.item_name(s.item)),
                            l.slots[survival::OFFHAND].map(|s| self.item_name(s.item)),
                        ]
                    });
                    // `LivingEntity.PLAYER_NOT_WEARING_DISGUISE_ITEM`:
                    // тыква в слоте головы прячет игрока от эндермена.
                    let pumpkin = l.is_some_and(|l| {
                        l.slots[5]
                            .is_some_and(|s| self.item_name(s.item) == "minecraft:carved_pumpkin")
                    });
                    (
                        p.pos,
                        held,
                        p.entry.uuid.as_u128(),
                        swimming,
                        p.yaw,
                        p.pitch,
                        pumpkin,
                    )
                })
                .collect()
        };
        // Спящие владельцы для `CatRelaxOnOwnerGoal` (позиция, голова кровати)
        // и таймеры сна всех игроков этого измерения.
        let sleeping_owners: FastMap<u128, ([f64; 3], [i32; 3])>;
        let sleep_timers: FastMap<u128, i32>;
        {
            let players = self.hub.players.lock().unwrap();
            let mut sleeping = FastMap::default();
            let mut timers = FastMap::default();
            for p in players.values().filter(|p| p.dimension == dim) {
                let uuid = p.entry.uuid.as_u128();
                timers.insert(uuid, p.sleep_timer);
                if let Some(head) = p.sleeping {
                    sleeping.insert(uuid, (p.pos, head));
                }
            }
            sleeping_owners = sleeping;
            sleep_timers = timers;
        }
        // Открытые контейнеры: `CatSitOnBlockGoal` не садится на сундук с
        // наблюдателями (`ChestBlockEntity.getViewerCount() > 0`).
        let viewed_chests: FastSet<[i32; 3]> = self
            .sim()
            .open_blocks
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, viewers)| !viewers.is_empty())
            .map(|(&p, _)| p)
            .collect();
        // Кого приманивает еда — по видам. Все игроки с подходящим
        // предметом в руке (`TemptingSensor`), а не только первый найденный.
        let mut food_by_species: Vec<Vec<mb::Temper>> = vec![Vec::new(); mb::Species::ALL.len()];
        for (pos, held, _, _, yaw, pitch, _) in &hands {
            for species in mb::Species::ALL {
                let slot = species as usize;
                let mut kind = None;
                for n in held.iter().flatten() {
                    if species == Species::CamelHusk {
                        if self
                            .survival
                            .item_tags
                            .get("minecraft:camel_husk_food")
                            .is_some_and(|tag| tag.contains(*n))
                        {
                            kind = Some(mb::TEMPER_FOOD);
                            break;
                        }
                    } else if species.is_nautilus() {
                        if self
                            .survival
                            .item_tags
                            .get("minecraft:nautilus_food")
                            .is_some_and(|tag| tag.contains(*n))
                        {
                            kind = Some(mb::TEMPER_FOOD);
                            break;
                        }
                    } else if species == Species::SulfurCube {
                        if self
                            .survival
                            .item_tags
                            .get("minecraft:sulfur_cube_food")
                            .is_some_and(|tag| tag.contains(*n))
                        {
                            kind = Some(mb::TEMPER_FOOD);
                            break;
                        }
                        if mb::sulfur::can_swallow(n, &self.survival.item_tags) {
                            kind = Some(mb::TEMPER_SWALLOW);
                            break;
                        }
                    } else if species.is_tempted(n) {
                        kind = Some(mb::TEMPER_FOOD);
                        break;
                    }
                }
                if let Some(kind) = kind {
                    food_by_species[slot].push(mb::Temper {
                        pos: *pos,
                        yaw: *yaw,
                        pitch: *pitch,
                        kind,
                    });
                }
            }
        }
        // Все игроки мира: на них смотрят мобы, от них считается исчезновение.
        let watchers: Vec<mb::Prey> = hands
            .iter()
            .map(|h| mb::Prey {
                kind: crate::mobs::PreyKind::Player,
                uuid: h.2,
                pos: h.0,
                swimming: h.3,
                gold: false,
                sprinting: false,
            })
            .collect();
        let lookers: Vec<(u128, [f64; 3], f32, f32, bool)> =
            hands.iter().map(|h| (h.2, h.0, h.4, h.5, h.6)).collect();
        let peaceful = self.difficulty() == Difficulty::Peaceful;
        // `Raider.getCurrentRaid`: разбойники идущих рейдов не исчезают.
        // Снимок рейдов: активен/не окончен, поражение и центр для целей.
        let raiders: FastSet<u128>;
        let raid_snaps: FastMap<i32, (bool, bool, [f64; 3])>;
        {
            let raids = self.raids.lock().unwrap();
            let mut all = FastSet::default();
            let mut snaps = FastMap::default();
            for r in raids.iter() {
                all.extend(r.raiders.iter().copied());
                snaps.insert(r.id, (r.celebration == 0 && !r.loss, r.loss, r.center));
            }
            raiders = all;
            raid_snaps = snaps;
        }
        // Домашние POI деревни для `RaiderMoveThroughVillageGoal`.
        let raid_homes: Vec<[i32; 3]> = if raid_snaps.is_empty() {
            Vec::new()
        } else {
            let map = self.dim_state().pois.lock().unwrap();
            let mut homes = Vec::new();
            for list in map.values() {
                for (pos, kind) in list {
                    if *kind == "minecraft:home" {
                        homes.push(*pos);
                    }
                }
            }
            homes
        };
        let difficulty = self.difficulty().id();
        let mob_griefing = self.vars.flag("mob_griefing");
        // Правила и ID эффектов не меняются за тик: каждый `vars.flag` — замок
        // и поиск по строке, а спрашивались они на каждого моба.
        let fire_damage = self.vars.flag("fire_damage");
        let drowning_damage = self.vars.flag("drowning_damage");
        let freeze_damage = self.vars.flag("freeze_damage");
        let jump_boost_id = self.survival.effects.get("minecraft:jump_boost").copied();
        let darkness_id = self.survival.effects.get("minecraft:darkness").copied();
        let server_ticks = self.server_ticks.load(Ordering::Relaxed);
        let min_y = self.min_y();
        let weather = self.vars.weather();
        let darken = self.sky_darken_now(dim, weather.rain, weather.thunder);
        let mut strikes = Vec::new();
        let mut outs = Vec::new();
        let mut blasts = Vec::new();
        let mut sulfur_blasts: Vec<([f64; 3], f32, bool)> = Vec::new();
        let mut despawned = Vec::new();
        let mut packets: Vec<(i32, Vec<u8>)> = Vec::new();
        let mut gone = Vec::new();
        let mut statues = Vec::new();
        let mut sounds = Vec::new();
        // Звуки с точной ванильной высотой (`Parrot.imitateNearby`, `Cat.begForFood`).
        let mut exact_sounds: Vec<(String, [f64; 3], f32, f32, i32)> = Vec::new();
        // `RunAroundLikeCrazyGoal`: кого сбросить с дикой лошади в этом тике.
        let mut bucks: Vec<(Uuid, [f64; 3], f32)> = Vec::new();
        // `ElderGuardian.customServerAiStep`: кому наложить усталость.
        let mut elder_curses: Vec<Uuid> = Vec::new();
        let mut nautilus_riders = Vec::new();
        // `Warden.applyDarknessAround`: кому наложить тьму в этот тик.
        let mut darkness: Vec<Uuid> = Vec::new();
        // `SonicBoom.tick`: (цель, грудь стража, глаза цели, направление).
        type BoomShot = (Uuid, [f64; 3], [f64; 3], [f64; 3]);
        let mut booms: Vec<BoomShot> = Vec::new();
        // `EvokerSummonSpellGoal.performSpellCasting`: 3 позиции vexes.
        let mut vex_summons: Vec<[f64; 3]> = Vec::new();
        let mut trampling = Vec::new();
        let mut vibrations = Vec::new();
        // `OfferFlowerGoal.stop`: кому вручить цветок (UUID, item).
        let mut gift_poppies: Vec<(u128, i32)> = Vec::new();
        let mut enderman_blocks: Vec<([i32; 3], u32)> = Vec::new();
        let now = self.game_time.load(Ordering::Relaxed);
        let border = self.border_at(now);
        // Снимок жителей берём до `sim.mobs`: канонический порядок —
        // `sim.villagers` -> `sim.mobs` (иначе deadlock в параллельном тике).
        let (villager_points, trader_hurts): VillagerSnapshot = {
            let villagers = self.sim().villagers.lock().unwrap();
            let mut points = Vec::new();
            let mut hurts = Vec::new();
            for v in villagers.values().filter(|v| v.health > 0.0) {
                let uuid = v.uuid.as_u128();
                points.push((uuid, v.pos));
                // `TraderLlama.TraderLlamaDefendWanderingTraderGoal` смотрит
                // на `getLastHurtByMob` и его метку времени у торговца.
                if v.trader == super::villagers::TraderKind::Wandering
                    && let (Some(attacker), Some(at)) = (v.last_hurt_entity, v.last_hurt_at)
                {
                    hurts.push((uuid, attacker, at));
                }
            }
            (points, hurts)
        };
        // Цели наутилуса собираются ниже и только если такой моб вообще есть:
        // иначе каждый живой моб брал замок мира через `block`.
        let mut nautilus_targets: Vec<mb::NautilusTarget> = Vec::new();
        // Вагонетки как транспорт для мобов (`Entity.startRiding`).
        let cart_vehicles: FastMap<i32, ([f64; 3], f32, f64)> = {
            let carts = self.sim().minecarts.lock().unwrap();
            carts
                .iter()
                .map(|(&id, e)| (id, (e.cart.pos, e.cart.yaw, 0.13 * 0.75)))
                .collect()
        };
        let target_events = self.hooks().is_some_and(|h| h.listens(Event::EntityTarget));
        let mut target_changes: Vec<(i32, Species, Option<u128>, Option<u128>)> = Vec::new();
        // `Allay`: музыкальный блок в 16 блоках включает танец.
        let jukeboxes: Vec<[i32; 3]> = self
            .sim()
            .jukeboxes
            .lock()
            .unwrap()
            .keys()
            .copied()
            .collect();
        // `Fox.FoxSearchForItemsGoal`: снимок предметов на земле до тика.
        let white_banner = self.item_id("minecraft:white_banner");
        let items: Vec<mb::GroundItem> = {
            let dropped = self.sim().dropped.lock().unwrap();
            dropped
                .iter()
                .map(|(&id, d)| mb::GroundItem {
                    id,
                    pos: d.pos,
                    item: d.stack.item,
                    count: d.stack.count,
                    pickup_delay: d.pickup_delay,
                    ominous_banner: white_banner == Some(d.stack.item)
                        && d.stack.count == 1
                        && ominous_banner_stack(&d.stack),
                    swallowable: {
                        let name = self.item_name(d.stack.item);
                        mb::sulfur::can_swallow(name, &self.survival.item_tags)
                    },
                })
                .collect()
        };
        // `Fox.DefendTrustedTargetGoal`: кто недавно ударил игрока.
        let player_hurts: Vec<(u128, u128, i64)> = {
            let live = self.live.lock().unwrap();
            live.iter()
                .filter_map(|(uuid, l)| {
                    l.last_hurt_by
                        .map(|attacker| (uuid.as_u128(), attacker, l.last_hurt_by_at))
                })
                .collect()
        };
        // `Witch.performRangedAttack`: здоровье и эффекты цели-игрока.
        let player_status: Vec<(u128, f32, Vec<crate::survival::Effect>)> = {
            let live = self.live.lock().unwrap();
            live.iter()
                .map(|(uuid, l)| (uuid.as_u128(), l.health, l.effects.clone()))
                .collect()
        };
        let team_board = self.team_board();
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let mob_uuids: FastMap<i32, u128> =
                mobs.iter().map(|(&id, e)| (id, e.mob.uuid)).collect();
            let nautilus_hostiles = self
                .survival
                .entity_type_tags
                .get("minecraft:nautilus_hostiles");
            // Снимки до тика — одним проходом по мобам. Раньше их было девять,
            // по проходу на снимок, и на 10 тыс. мобов каждый проход по
            // большим `MobEntry` стоил промахов кэша больше, чем сам снимок.
            // Порядок внутри каждого списка — порядок обхода карты, как был.
            // Списки для зоглина, грубого пиглина и аксолотля нужны только
            // этим видам: строятся, только если такой моб есть.
            //
            // Животные: пары (`BreedGoal`) и родители (`FollowParentGoal`).
            let mut kin: Vec<mb::goals::Kin> = Vec::new();
            // `LongDistancePatrolGoal.findPatrolCompanions`: разбойники вне
            // рейда (`Raider.canJoinPatrol`).
            let mut patrollers: Vec<mb::goals::Kin> = Vec::new();
            let mut any_vehicle = false;
            let mut has_nautilus = false;
            let mut dismounts = Vec::new();
            // `EvokerSummonSpellGoal`: vexes в 16 блоках.
            let mut vex_positions: Vec<[f64; 3]> = Vec::new();
            // `OfferFlowerGoal`: кандидаты `#candidate_for_iron_golem_gift`.
            let mut copper_golems: Vec<(u128, [f64; 3], bool)> = Vec::new();
            // `EvokerWololoSpellGoal`: синие овцы в 16 блоках для превращения.
            let mut blue_sheep: Vec<(u128, [f64; 3])> = Vec::new();
            // `DragonHoldingPatternPhase.findNewTarget`: шанс посадки и атаки
            // зависит от числа живых кристаллов Края.
            let mut alive_crystals = 0i32;
            let mut iron_golem_uuids: FastSet<u128> = FastSet::default();
            let has_warden = mobs
                .values()
                .any(|e| e.mob.species == Species::Warden && e.mob.alive());
            let mut warden_mob_targets: FastSet<u128> = FastSet::default();
            let lying_cats: Vec<(u128, [f64; 3])> = mobs
                .values()
                .filter(|e| e.mob.species == Species::Cat && (e.mob.cat_lying || e.mob.cat_relaxed))
                .map(|e| (e.mob.uuid, e.mob.pos))
                .collect();
            // `ChestBlock.isCatSittingOnChest`: сидящая кошка на сундуке
            // блокирует голема. Снимок до тика: размеры берём один раз.
            let sitting_cats: Vec<([f64; 3], f64, f64)> = mobs
                .values()
                .filter(|e| e.mob.species == Species::Cat && e.mob.sitting)
                .map(|e| {
                    let (w, h) = e.mob.size();
                    (e.mob.pos, w, h)
                })
                .collect();
            let (
                mut has_dragon,
                mut has_axolotl,
                mut has_zoglin,
                mut has_brute,
                mut has_ocelot,
                mut has_fox,
                mut has_llama,
                mut has_trader_llama,
                mut has_goat,
                mut has_panda,
                mut has_frog,
                mut has_zombie,
                mut has_snow_golem,
                mut has_iron_golem,
                mut has_wolf,
                mut has_shulker,
            ) = (
                false, false, false, false, false, false, false, false, false, false, false, false,
                false, false, false, false,
            );
            for (&id, e) in mobs.iter() {
                any_vehicle |= e.vehicle.is_some();
                if let Some(v) = e.vehicle
                    && let Some(mount) = mobs.get(&v)
                    && mount.mob.species == Species::CamelHusk
                    && (!mount.mob.alive() || !e.mob.alive())
                {
                    dismounts.push((v, id));
                }
                let species = e.mob.species;
                if species.is_nautilus() && e.mob.alive() {
                    has_nautilus = true;
                    if let Some((uuid, _)) = e.rider {
                        nautilus_riders.push(uuid);
                    }
                }
                match species {
                    Species::EnderDragon => has_dragon = true,
                    Species::Axolotl => has_axolotl = true,
                    Species::Zoglin => has_zoglin = true,
                    Species::PiglinBrute => has_brute = true,
                    Species::Ocelot => has_ocelot = true,
                    Species::Fox => has_fox = true,
                    Species::Llama => has_llama = true,
                    Species::TraderLlama => {
                        has_llama = true;
                        has_trader_llama = true;
                    }
                    Species::Goat => has_goat = true,
                    Species::Panda => has_panda = true,
                    Species::Frog => has_frog = true,
                    Species::Zombie
                    | Species::Husk
                    | Species::Drowned
                    | Species::ZombieVillager => {
                        has_zombie = true;
                    }
                    Species::SnowGolem => has_snow_golem = true,
                    Species::IronGolem => has_iron_golem = true,
                    Species::Wolf => has_wolf = true,
                    Species::Shulker => has_shulker = true,
                    Species::Sheep if e.mob.alive() && e.mob.color == 11 => {
                        blue_sheep.push((e.mob.uuid, e.mob.pos));
                    }
                    _ => {}
                }
                if !e.mob.alive() {
                    continue;
                }
                if has_warden && species != Species::Warden {
                    warden_mob_targets.insert(e.mob.uuid);
                }
                if species == Species::IronGolem {
                    iron_golem_uuids.insert(e.mob.uuid);
                }
                // `Armadillo.isScaredBy` смотрит на `#minecraft:undead`; нежить
                // попадает в общий снапшот соседей и не мешает `BreedGoal`
                // (там фильтр по виду).
                if species.is_animal() || species.is_undead() {
                    kin.push(e.mob.kin(id));
                } else if species.is_raider() && !raiders.contains(&e.mob.uuid) {
                    patrollers.push(e.mob.kin(id));
                }
                if species == Species::Creaking {
                    // `AvoidEntityGoal<Creaking>` у эвокера и иллюзиониста.
                    patrollers.push(e.mob.kin(id));
                }
                if species == Species::Piglin {
                    // `PiglinAi.HUNTED_RECENTLY` у соседних взрослых пиглинов.
                    kin.push(e.mob.kin(id));
                }
                match species {
                    Species::Vex => vex_positions.push(e.mob.pos),
                    Species::CopperGolem => copper_golems.push((e.mob.uuid, e.mob.pos, true)),
                    Species::EndCrystal => alive_crystals += 1,
                    _ => {}
                }
            }
            // Один замок мира на все проверки воды, и только когда наутилус
            // реально тикает. `block()` на каждого моба ждал пролив света и
            // держал тик по 250–400 мс, пока клиент не получал чанки.
            if has_nautilus {
                let hostiles = nautilus_hostiles;
                self.with_world(|w| {
                    let wet = |p: [f64; 3]| {
                        self.water_at(w.block([
                            p[0].floor() as i32,
                            (p[1] + 0.1).floor() as i32,
                            p[2].floor() as i32,
                        ]))
                    };
                    for p in &watchers {
                        let mode = player_modes.get(&p.uuid).copied().unwrap_or(0);
                        if mode == 3 {
                            continue;
                        }
                        nautilus_targets.push(mb::NautilusTarget {
                            uuid: p.uuid,
                            pos: p.pos,
                            width: 0.6,
                            height: 1.8,
                            eye_height: 1.62,
                            water: wet(p.pos),
                            hostile: false,
                            ghast: false,
                            player: true,
                            game_mode: mode,
                            tamed: false,
                            owner: None,
                            vehicle: None,
                        });
                    }
                    for &(uuid, pos) in &villager_points {
                        nautilus_targets.push(mb::NautilusTarget {
                            uuid,
                            pos,
                            width: 0.6,
                            height: 1.95,
                            eye_height: 1.62,
                            water: wet(pos),
                            hostile: false,
                            ghast: false,
                            player: false,
                            game_mode: 0,
                            tamed: false,
                            owner: None,
                            vehicle: None,
                        });
                    }
                    for e in mobs.values() {
                        if !e.mob.alive() {
                            continue;
                        }
                        let (tw, th) = e.mob.size();
                        nautilus_targets.push(mb::NautilusTarget {
                            uuid: e.mob.uuid,
                            pos: e.mob.pos,
                            width: tw,
                            height: th,
                            eye_height: e.mob.eye_height(),
                            water: wet(e.mob.pos),
                            hostile: hostiles.is_some_and(|tag| tag.contains(e.mob.species.name())),
                            ghast: e.mob.species == Species::Ghast,
                            player: false,
                            game_mode: 0,
                            tamed: e.mob.tamed,
                            owner: e.mob.owner,
                            vehicle: e.vehicle.and_then(|v| mob_uuids.get(&v).copied()),
                        });
                    }
                });
            }
            // `Phantom.PhantomAttackPlayerTargetGoal`: только бессонные игроки
            // (`time_since_rest >= playerInsomniaStartTicks`, по умолчанию 72000)
            // и уже выбранная цель (пока она в `prey`). Наблюдатели отсеиваются.
            let phantom_prey: Vec<mb::Prey> =
                if mobs.values().any(|e| e.mob.species == Species::Phantom) {
                    let stats = self.stats.lock().unwrap();
                    let key = (
                        "minecraft:custom".to_owned(),
                        "minecraft:time_since_rest".to_owned(),
                    );
                    let mut targets: FastSet<u128> = FastSet::default();
                    for e in mobs.values() {
                        if e.mob.species == Species::Phantom
                            && let Some(t) = e.mob.target
                        {
                            targets.insert(t);
                        }
                    }
                    prey.iter()
                        .filter(|p| player_modes.get(&p.uuid).is_none_or(|&m| m != 3))
                        .filter(|p| {
                            targets.contains(&p.uuid)
                                || stats
                                    .get(&Uuid::from_u128(p.uuid))
                                    .and_then(|s| s.get(&key))
                                    .copied()
                                    .unwrap_or(0)
                                    >= mb::PHANTOM_INSOMNIA_TICKS
                        })
                        .copied()
                        .collect()
                } else {
                    Vec::new()
                };
            // `EatBlockGoal.IS_EDIBLE` (`#edible_for_sheep`), вода и среда — таблицей.
            let cells = self.mob_cells();
            // Транспорт для наездников (`Ravager` + разбойник).
            // Карта строится, только если кто-то едет: обычно не едет никто.
            // `rideTick` пропускает обычный тик смерти. Сначала снимаем погибших.
            if !dismounts.is_empty() {
                for &(_, id) in &dismounts {
                    mobs.get_mut(&id).unwrap().set_vehicle(None);
                }
                dismounts.sort_unstable();
                dismounts.dedup_by_key(|pair| pair.0);
                for (vehicle, _) in dismounts {
                    let ids = reseat(&mut mobs, vehicle);
                    self.hub.send_about(
                        vehicle,
                        play::set_passengers(self.ids.set_passengers, vehicle, &ids),
                    );
                }
            }
            let mut camel_mounts = FastSet::default();
            let vehicle_pos: FastMap<i32, ([f64; 3], f32, f64)> = if any_vehicle {
                let mut map: FastMap<_, _> = mobs
                    .iter()
                    .map(|(&id, e)| {
                        let offset = if e.mob.species.is_nautilus() {
                            1.1375
                        } else if e.mob.species == Species::CamelHusk {
                            camel_mounts.insert(id);
                            e.mob.size().1 - 0.375
                        } else {
                            e.mob.size().1 * 0.75
                        };
                        (id, (e.mob.pos, e.mob.yaw, offset))
                    })
                    .collect();
                map.extend(cart_vehicles);
                map
            } else {
                FastMap::default()
            };
            let gift_candidates: Vec<(u128, [f64; 3], bool)> = {
                let mut list: Vec<(u128, [f64; 3], bool)> = villager_points
                    .iter()
                    .map(|&(uuid, pos)| (uuid, pos, false))
                    .collect();
                list.extend(copper_golems);
                list
            };
            // Живые цели вида `wanted` — для списков добычи ниже.
            let targets = |wanted: fn(Species) -> bool, swimming: bool| -> Vec<mb::Prey> {
                mobs.values()
                    .filter(|e| e.mob.alive() && wanted(e.mob.species))
                    .map(|e| mb::Prey {
                        kind: crate::mobs::PreyKind::Other,
                        uuid: e.mob.uuid,
                        pos: e.mob.pos,
                        swimming,
                        gold: false,
                        sprinting: false,
                    })
                    .collect()
            };
            // `SnowGolem`: `NearestAttackableTargetGoal<Mob>` с `Enemy` —
            // враждебные мобы (`Category::Monster`).
            let snow_prey: Vec<mb::Prey> = if has_snow_golem {
                targets(|s| s.category() == mb::Category::Monster, false)
            } else {
                Vec::new()
            };
            // `IronGolem`: `NearestAttackableTargetGoal<Mob>` `Enemy && !Creeper`.
            let golem_prey: Vec<mb::Prey> = if has_iron_golem {
                targets(
                    |s| s.category() == mb::Category::Monster && s != Species::Creeper,
                    false,
                )
            } else {
                Vec::new()
            };
            // `Wolf`: дичь — овцы, кролики, лисы и детёныши черепах на суше.
            let wolf_prey: Vec<mb::Prey> = if has_wolf {
                let mut list = targets(
                    |s| matches!(s, Species::Sheep | Species::Rabbit | Species::Fox),
                    false,
                );
                list.extend(
                    mobs.values()
                        .filter(|e| e.mob.alive() && turtle_baby_on_land(&e.mob))
                        .map(|e| mb::Prey {
                            kind: crate::mobs::PreyKind::Other,
                            uuid: e.mob.uuid,
                            pos: e.mob.pos,
                            swimming: false,
                            gold: false,
                            sprinting: false,
                        }),
                );
                list
            } else {
                Vec::new()
            };
            // `#minecraft:axolotl_hunt_targets`: кого ищет аксолотль.
            let hunt: Vec<mb::Prey> = if has_axolotl {
                targets(mb::axolotl_hunt_target, true)
            } else {
                Vec::new()
            };
            // `Ocelot.registerGoals`: куры и детёныши черепах на суше
            // (`Turtle.BABY_ON_LAND_SELECTOR`).
            let ocelot_prey: Vec<mb::Prey> = if has_ocelot {
                let mut list = targets(|s| s == Species::Chicken, false);
                list.extend(
                    mobs.values()
                        .filter(|e| e.mob.alive() && turtle_baby_on_land(&e.mob))
                        .map(|e| mb::Prey {
                            kind: crate::mobs::PreyKind::Other,
                            uuid: e.mob.uuid,
                            pos: e.mob.pos,
                            swimming: false,
                            gold: false,
                            sprinting: false,
                        }),
                );
                list
            } else {
                Vec::new()
            };
            // `Fox`: куры, кролики и рыба.
            let fox_prey: Vec<mb::Prey> = if has_fox {
                targets(mb::fox_prey, false)
            } else {
                Vec::new()
            };
            // `Llama.LlamaAttackWolfGoal`: только неприрученные волки.
            let llama_prey: Vec<mb::Prey> = if has_llama {
                mobs.values()
                    .filter(|e| e.mob.alive() && e.mob.species == Species::Wolf && !e.mob.tamed)
                    .map(|e| mb::Prey {
                        kind: crate::mobs::PreyKind::Other,
                        uuid: e.mob.uuid,
                        pos: e.mob.pos,
                        swimming: false,
                        gold: false,
                        sprinting: false,
                    })
                    .collect()
            } else {
                Vec::new()
            };
            // `TraderLlama.registerGoals`: кроме унаследованного волка,
            // зомби (кроме зомбифицированного пиглина) и разбойники.
            let trader_prey: Vec<mb::Prey> = if has_trader_llama {
                let mut list = llama_prey.clone();
                list.extend(targets(
                    |s| {
                        matches!(
                            s,
                            Species::Zombie
                                | Species::ZombieVillager
                                | Species::Husk
                                | Species::Drowned
                                | Species::Pillager
                                | Species::Vindicator
                                | Species::Evoker
                                | Species::Illusioner
                        )
                    },
                    false,
                ));
                list
            } else {
                Vec::new()
            };
            // `Zombie.registerGoals`: игроки, жители, железные големы и
            // черепахи (голем/черепаха — мобы, жители лежат отдельно).
            let zombie_prey: Vec<mb::Prey> = if has_zombie {
                let mut list = prey.clone();
                list.extend(villager_points.iter().map(|&(uuid, pos)| mb::Prey {
                    kind: crate::mobs::PreyKind::Other,
                    uuid,
                    pos,
                    swimming: false,
                    gold: false,
                    sprinting: false,
                }));
                list.extend(targets(zombie_prey_target, false));
                // `NearestAttackableTargetGoal<Turtle>` с `BABY_ON_LAND_SELECTOR`.
                list.extend(
                    mobs.values()
                        .filter(|e| e.mob.alive() && turtle_baby_on_land(&e.mob))
                        .map(|e| mb::Prey {
                            kind: crate::mobs::PreyKind::Other,
                            uuid: e.mob.uuid,
                            pos: e.mob.pos,
                            swimming: false,
                            gold: false,
                            sprinting: false,
                        }),
                );
                list
            } else {
                Vec::new()
            };
            // `GoatAi.RAM_TARGET_CONDITIONS`: все живые, кроме коз.
            let goat_prey: Vec<mb::Prey> = if has_goat {
                let mut list = prey.clone();
                list.extend(targets(mb::goat_ram_target, false));
                list
            } else {
                Vec::new()
            };
            // `Panda` отвечает на удар по обидчику (HurtByTargetGoal).
            let panda_prey: Vec<mb::Prey> = if has_panda {
                let mut list = prey.clone();
                list.extend(targets(|s| s != Species::Panda, false));
                list
            } else {
                Vec::new()
            };
            // `Frog.canEat`: только мелкие слизни и магмовые кубы.
            let frog_prey: Vec<mb::Prey> = if has_frog {
                mobs.values()
                    .filter(|e| e.mob.alive() && mb::frog_can_eat(&e.mob))
                    .map(|e| mb::Prey {
                        kind: crate::mobs::PreyKind::Other,
                        uuid: e.mob.uuid,
                        pos: e.mob.pos,
                        swimming: false,
                        gold: false,
                        sprinting: false,
                    })
                    .collect()
            } else {
                Vec::new()
            };
            // `ShulkerDefenseAttackGoal`: чужие `Enemy` (враждебные мобы),
            // но не гасты (`Mob.canAttack` запрещает бить гастов).
            let shulker_prey: Vec<mb::Prey> = if has_shulker {
                let mut list = prey.clone();
                list.extend(
                    mobs.values()
                        .filter(|e| {
                            e.mob.alive()
                                && e.mob.species.is_monster()
                                && e.mob.species != Species::Ghast
                        })
                        .map(|e| mb::Prey {
                            kind: crate::mobs::PreyKind::Enemy,
                            uuid: e.mob.uuid,
                            pos: e.mob.pos,
                            swimming: false,
                            gold: false,
                            sprinting: false,
                        }),
                );
                list
            } else {
                Vec::new()
            };
            // `Guardian.GuardianAttackSelector`: игроки, спруты (включая
            // светящихся) и аксолотли; цель ближе 3 блоков не берётся.
            let guardian_prey: Vec<mb::Prey> = if mobs.values().any(|e| {
                e.mob.alive() && matches!(e.mob.species, Species::Guardian | Species::ElderGuardian)
            }) {
                let mut list = prey.clone();
                list.extend(targets(
                    |s| matches!(s, Species::Squid | Species::GlowSquid | Species::Axolotl),
                    false,
                ));
                list
            } else {
                Vec::new()
            };
            // `Zoglin` атакует почти всех живых, `PiglinBrute` — игроков и
            // големов. Игроки уже в `prey`, добавлены до захвата `mobs`.
            let zoglin_prey: Vec<mb::Prey> = if has_zoglin {
                let mut list = prey.clone();
                list.extend(targets(mb::zoglin_target, false));
                list.extend(villager_points.iter().map(|&(uuid, pos)| mb::Prey {
                    kind: crate::mobs::PreyKind::Other,
                    uuid,
                    pos,
                    swimming: false,
                    gold: false,
                    sprinting: false,
                }));
                list
            } else {
                Vec::new()
            };
            let brute_prey: Vec<mb::Prey> = if has_brute {
                let mut list = prey.clone();
                list.extend(targets(mb::piglin_brute_target, false));
                list
            } else {
                Vec::new()
            };
            // Общий список целей разбойников, пауков и слизней: игроки,
            // жители и железные големы; `NearestOfKind` выбирает нужный вид.
            let hostile_prey: Vec<mb::Prey> = if mobs.values().any(|e| {
                e.mob.alive()
                    && matches!(
                        e.mob.species,
                        Species::Pillager
                            | Species::Vindicator
                            | Species::Evoker
                            | Species::Illusioner
                            | Species::Ravager
                            | Species::Spider
                            | Species::CaveSpider
                            | Species::Slime
                            | Species::MagmaCube
                    )
            }) {
                let mut list = prey.clone();
                list.extend(villager_points.iter().map(|&(uuid, pos)| mb::Prey {
                    kind: crate::mobs::PreyKind::Villager,
                    uuid,
                    pos,
                    swimming: false,
                    gold: false,
                    sprinting: false,
                }));
                list.extend(targets(|s| s == Species::IronGolem, false).into_iter().map(
                    |mut p| {
                        p.kind = crate::mobs::PreyKind::IronGolem;
                        p
                    },
                ));
                list
            } else {
                Vec::new()
            };
            // `PiglinAi`: игроки и взрослые способные к охоте хоглины.
            let piglin_prey: Vec<mb::Prey> = if mobs
                .values()
                .any(|e| e.mob.alive() && e.mob.species == Species::Piglin)
            {
                let mut list = prey.clone();
                list.extend(
                    mobs.values()
                        .filter(|e| {
                            e.mob.alive()
                                && e.mob.species == Species::Hoglin
                                && !e.mob.is_baby()
                                && !e.mob.hoglin_cannot_be_hunted
                        })
                        .map(|e| mb::Prey {
                            kind: crate::mobs::PreyKind::Hoglin,
                            uuid: e.mob.uuid,
                            pos: e.mob.pos,
                            swimming: false,
                            gold: false,
                            sprinting: false,
                        }),
                );
                list
            } else {
                Vec::new()
            };
            // `VindicatorJohnnyAttackGoal`: любая живая цель.
            let johnny_prey: Vec<mb::Prey> = if mobs.values().any(|e| {
                e.mob.alive() && e.mob.species == Species::Vindicator && e.mob.vindicator_johnny
            }) {
                let mut list = prey.clone();
                list.extend(villager_points.iter().map(|&(uuid, pos)| mb::Prey {
                    kind: crate::mobs::PreyKind::Villager,
                    uuid,
                    pos,
                    swimming: false,
                    gold: false,
                    sprinting: false,
                }));
                list.extend(targets(|s| s == Species::IronGolem, false).into_iter().map(
                    |mut p| {
                        p.kind = crate::mobs::PreyKind::IronGolem;
                        p
                    },
                ));
                list.extend(mobs.values().filter(|e| e.mob.alive()).map(|e| mb::Prey {
                    kind: crate::mobs::PreyKind::Other,
                    uuid: e.mob.uuid,
                    pos: e.mob.pos,
                    swimming: false,
                    gold: false,
                    sprinting: false,
                }));
                list
            } else {
                Vec::new()
            };
            let resolve_prey = |attacker: u128| -> Option<mb::Prey> {
                if let Some(p) = watchers.iter().find(|p| p.uuid == attacker) {
                    return Some(*p);
                }
                let e = mobs
                    .values()
                    .find(|e| e.mob.uuid == attacker && e.mob.alive())?;
                Some(mb::Prey {
                    kind: crate::mobs::PreyKind::Other,
                    uuid: attacker,
                    pos: e.mob.pos,
                    swimming: false,
                    gold: false,
                    sprinting: false,
                })
            };
            let mut trusted_hurts: Vec<mb::TrustedHurt> = Vec::new();
            // `Fox.DefendTrustedTargetGoal`: кто недавно ударил игрока.
            if !player_hurts.is_empty() {
                let now = self.game_time.load(Ordering::Relaxed);
                trusted_hurts.extend(player_hurts.iter().filter_map(|&(trusted, attacker, at)| {
                    if now.saturating_sub(at) > 600 {
                        return None;
                    }
                    Some(mb::TrustedHurt {
                        trusted,
                        attacker: resolve_prey(attacker)?,
                        at,
                    })
                }));
            }
            // `TraderLlama.TraderLlamaDefendWanderingTraderGoal`: последний
            // обидчик странствующего торговца, к поводку которого привязана
            // лама. Срок давности не проверяется — как `lastHurtByMobTimestamp`.
            trusted_hurts.extend(trader_hurts.iter().filter_map(|&(trusted, attacker, at)| {
                Some(mb::TrustedHurt {
                    trusted,
                    attacker: resolve_prey(attacker)?,
                    at,
                })
            }));
            if has_dragon {
                for e in mobs.values_mut() {
                    if e.mob.species == Species::EnderDragon {
                        e.mob.dragon_crystals = alive_crystals;
                    }
                }
            }
            // `EntityTargetEvent`: цели до тика (только если плагин слушает).
            let targets_before: Vec<(i32, Option<u128>)> = if target_events {
                mobs.iter().map(|(&id, e)| (id, e.mob.target)).collect()
            } else {
                Vec::new()
            };
            // Живые капитаны текущих волн: `ObtainRaidLeaderBannerGoal`.
            let raid_leaders: FastSet<(i32, i32)> = if raid_snaps.is_empty() {
                FastSet::default()
            } else {
                mobs.values()
                    .filter(|e| e.mob.alive() && e.mob.raid_leader)
                    .filter_map(|e| Some((e.mob.raider_raid_id?, e.mob.raider_wave)))
                    .collect()
            };
            // `Parrot.imitateNearby`: цели из `MOB_SOUND_MAP` в этом мире.
            let parrot_targets: Vec<([f64; 3], (f64, f64), &'static str)> = mobs
                .values()
                .filter(|e| e.mob.alive())
                .filter_map(|e| {
                    mb::parrot_imitation_sound(e.mob.species)
                        .map(|sound| (e.mob.pos, e.mob.size(), sound))
                })
                .collect();
            // Один замок мира на всю фазу: коробки коллизий читаются тысячами раз.
            self.with_world(|w| {
                // Мобы считаются кусками на пуле тика (`crate::par`): каждый
                // кусок меняет только своих мобов, мир лишь читает, а всё, что
                // касается других (пакеты, звуки, удары, выпадения), копит в
                // своих списках. Списки сливаются в порядке кусков — как при
                // последовательном проходе.
                // Рамки для `SulfurCube.pushEntities`: только живые рядом с кубом.
                let sulfur_at: Vec<[f64; 3]> = mobs
                    .values()
                    .filter(|e| e.mob.alive() && e.mob.species == Species::SulfurCube)
                    .map(|e| e.mob.pos)
                    .collect();
                let touch_boxes: Vec<mb::sulfur::TouchBox> = if sulfur_at.is_empty() {
                    Vec::new()
                } else {
                    mobs.values()
                        .filter(|e| e.mob.alive() && e.vehicle.is_none())
                        .filter(|e| {
                            sulfur_at
                                .iter()
                                .any(|c| mb::dist2(*c, e.mob.pos) <= 8.0 * 8.0)
                        })
                        .map(|e| {
                            let (w, h) = e.mob.size();
                            mb::sulfur::TouchBox {
                                uuid: e.mob.uuid,
                                pos: e.mob.pos,
                                half_w: w / 2.0,
                                height: h,
                            }
                        })
                        .collect()
                };
                let player_pushes: Vec<mb::sulfur::PlayerPush> = if sulfur_at.is_empty() {
                    Vec::new()
                } else {
                    known_speed
                        .iter()
                        .filter_map(|&(uuid, speed)| {
                            let pos = watchers.iter().find(|p| p.uuid == uuid)?.pos;
                            sulfur_at
                                .iter()
                                .any(|c| mb::dist2(*c, pos) <= 4.0 * 4.0)
                                .then_some(mb::sulfur::PlayerPush {
                                    uuid,
                                    pos,
                                    speed,
                                    passenger: false,
                                })
                        })
                        .collect()
                };
                let mut entries: Vec<(i32, &mut MobEntry)> =
                    mobs.iter_mut().map(|(&id, e)| (id, e)).collect();
                let run = |chunk: &mut [(i32, &mut MobEntry)]| {
                    super::with_dim(dim, || {
                        let mut strikes = Vec::new();
                        let mut outs = Vec::new();
                        let mut blasts = Vec::new();
                        let mut sulfur_blasts: Vec<([f64; 3], f32, bool)> = Vec::new();
                        let mut despawned = Vec::new();
                        let mut packets = Vec::new();
                        let mut gone = Vec::new();
                        let mut statues = Vec::new();
                        let mut sounds = Vec::new();
                        let mut exact_sounds = Vec::new();
                        let mut bucks = Vec::new();
                        let mut darkness = Vec::new();
                        let mut elder_curses = Vec::new();
                        let mut booms = Vec::new();
                        let mut vex_summons = Vec::new();
                        let mut trampling = Vec::new();
                        let mut vibrations = Vec::new();
                        let mut gift_poppies = Vec::new();
                        let mut enderman_blocks = Vec::new();
                        let mut rng = rand::thread_rng();
                        let mut rand = || rand::Rng::r#gen::<f64>(&mut rng);
                        for (id, e) in chunk.iter_mut() {
                            let id = *id;
                            let e: &mut MobEntry = e;
                            // Выгруженный чанк не тикает: иначе исследование мира копит
                            // работу, которую никто не видит.
                            if !awake(e.mob.pos) {
                                continue;
                            }
                            e.mob.passenger = e.vehicle.is_some();
                            // `Entity.rideTick`: в транспорте моб не думает и не идёт,
                            // позицию ему каждый тик ставит лодка.
                            if let Some(vehicle) = e.vehicle {
                                if let Some((vpos, yaw, height)) = vehicle_pos.get(&vehicle) {
                                    e.mob.pos = [vpos[0], vpos[1] + height, vpos[2]];
                                    if camel_mounts.contains(&vehicle) {
                                        e.mob.pos = camel_seat_pos(e.mob.pos, *yaw, e.vehicle_seat);
                                    }
                                    e.mob.yaw = *yaw;
                                    e.mob.head_yaw = *yaw;
                                }
                                e.mob.vel = [0.0; 3];
                                e.mob.on_ground = true;
                                continue;
                            }
                            let species = e.mob.species;
                            if species.is_raider() {
                                let raid = e
                                    .mob
                                    .raider_raid_id
                                    .and_then(|id| raid_snaps.get(&id).copied());
                                if let Some((ongoing, lost, center)) = raid {
                                    let raid_id = e.mob.raider_raid_id.unwrap_or(0);
                                    let block = [
                                        e.mob.pos[0].floor() as i32,
                                        e.mob.pos[1].floor() as i32,
                                        e.mob.pos[2].floor() as i32,
                                    ];
                                    let in_village = mb::raid_home_near(&raid_homes, block, 32);
                                    e.mob.raider_raid_ongoing = ongoing;
                                    e.mob.raider_raid_lost = lost;
                                    e.mob.raider_raid_calling = ongoing && !in_village;
                                    e.mob.raider_raid_center = Some(center);
                                    e.mob.raider_raid_has_leader =
                                        raid_leaders.contains(&(raid_id, e.mob.raider_wave));
                                    e.mob.raid_homes.clear();
                                    if ongoing {
                                        e.mob.raid_homes.extend_from_slice(&raid_homes);
                                    }
                                } else {
                                    e.mob.raider_raid_ongoing = false;
                                    e.mob.raider_raid_lost = false;
                                    e.mob.raider_raid_calling = false;
                                    e.mob.raider_raid_center = None;
                                    e.mob.raider_raid_has_leader = false;
                                    e.mob.raid_homes.clear();
                                }
                            }
                            // `RunAroundLikeCrazyGoal`: под всадником дикая
                            // лошадь раз в два тика (2%) сравнивает Temper с
                            // порогом: приручение (сердца) или брыкание.
                            if let Some((rider, _)) = e.rider
                                && !e.mob.tamed
                                && crate::mobs::horse_tameable(species)
                            {
                                e.mob.horse_tame_check += 1;
                                if e.mob.horse_tame_check >= 2 {
                                    e.mob.horse_tame_check = 0;
                                    if rand() < 0.02 {
                                        if crate::mobs::horse_tamed_by(
                                            e.mob.horse_temper,
                                            e.mob.horse_tame_threshold,
                                        ) {
                                            e.mob.tamed = true;
                                            e.mob.owner = Some(rider.as_u128());
                                            e.mob.horse_tame_threshold = -1;
                                            packets.push((
                                                id,
                                                inv::entity_event(self.ids.entity_event, id, 7),
                                            ));
                                        } else {
                                            let max = crate::mobs::horse_max_temper(species);
                                            e.mob.horse_temper = crate::mobs::horse_buck_temper(
                                                e.mob.horse_temper,
                                                max,
                                            );
                                            packets.push((
                                                id,
                                                inv::entity_event(self.ids.entity_event, id, 6),
                                            ));
                                            bucks.push((rider, e.mob.pos, e.mob.yaw));
                                        }
                                    }
                                }
                            }
                            // `Allay`: танец у играющего музыкального блока,
                            // кулдаун дублирования 6000 тиков.
                            if species == Species::Allay {
                                e.mob.allay_dancing = jukeboxes.iter().any(|&j| {
                                    let dx = e.mob.pos[0] - f64::from(j[0]);
                                    let dy = e.mob.pos[1] - f64::from(j[1]);
                                    let dz = e.mob.pos[2] - f64::from(j[2]);
                                    dx * dx + dy * dy + dz * dz <= 256.0
                                });
                                e.mob.allay_throw_cooldown =
                                    (e.mob.allay_throw_cooldown - 1).max(0);
                                // `Allay.VibrationUser`: фокус на блоке нот
                                // живёт 30 секунд после последнего звука.
                                if e.mob.allay_note_block.is_some()
                                    && i64::from(e.mob.tick_count)
                                        >= i64::from(e.mob.allay_note_block_until)
                                {
                                    e.mob.allay_note_block = None;
                                }
                                if e.mob.allay_duplication_cooldown > 0 {
                                    e.mob.allay_duplication_cooldown -= 1;
                                    e.mob.allay_can_duplicate = false;
                                } else {
                                    e.mob.allay_can_duplicate = true;
                                }
                            }
                            // `Strider.tickRidden` → `ItemBasedSteering.tickBoost`.
                            if species == Species::Strider
                                && e.rider.is_some()
                                && e.mob.strider_boosting
                            {
                                let (boosting, time) = mb::strider_boost_step(
                                    true,
                                    e.mob.strider_boost_time,
                                    e.mob.strider_boost,
                                );
                                e.mob.strider_boosting = boosting;
                                e.mob.strider_boost_time = time;
                            }
                            // `OfferFlowerGoal` + `IronGolem.offerFlower`.
                            if species == Species::IronGolem && e.mob.alive() {
                                if e.mob.offer_flower > 0 {
                                    e.mob.offer_flower -= 1;
                                    if e.mob.offer_flower == 0 {
                                        packets.push((
                                            id,
                                            inv::entity_event(self.ids.entity_event, id, 34),
                                        ));
                                        let target = e.mob.offer_target.take();
                                        if let Some(target) = target
                                            && let Some((_, pos, accepts)) =
                                                gift_candidates.iter().find(|c| c.0 == target)
                                            && *accepts
                                            && (pos[0] - e.mob.pos[0]).abs() <= 6.3
                                            && (pos[2] - e.mob.pos[2]).abs() <= 6.3
                                            && (pos[1] - e.mob.pos[1]).abs() <= 3.0
                                            && let Some(poppy) = self.item_id("minecraft:poppy")
                                        {
                                            gift_poppies.push((target, poppy));
                                        }
                                    }
                                } else if darken < 4 && rand::random::<u32>().is_multiple_of(8000) {
                                    let target = gift_candidates
                                        .iter()
                                        .filter(|(_, pos, _)| {
                                            (pos[0] - e.mob.pos[0]).abs() <= 6.3
                                                && (pos[2] - e.mob.pos[2]).abs() <= 6.3
                                                && (pos[1] - e.mob.pos[1]).abs() <= 3.0
                                        })
                                        .min_by(|a, b| {
                                            mb::dist2(a.1, e.mob.pos)
                                                .total_cmp(&mb::dist2(b.1, e.mob.pos))
                                        });
                                    if let Some((target, _, _)) = target {
                                        e.mob.offer_flower = 400;
                                        e.mob.offer_target = Some(*target);
                                        packets.push((
                                            id,
                                            inv::entity_event(self.ids.entity_event, id, 11),
                                        ));
                                    }
                                }
                            }
                            let monster = species.is_monster();
                            // Замыкания мира — по два указателя, без аллокаций: они лишь
                            // держат ссылку на `WorldView` этой фазы.
                            let shape = |c: [i32; 3]| self.shape_at(w.block(c), c);
                            let water = |c: [i32; 3]| self.water_at(w.block(c));
                            let cell = |c: [i32; 3]| self.cell_at(w.block(c), c);
                            // `getWalkTargetValue` и `EatBlockGoal`: дёрн, трава и яркость.
                            let info = |c: [i32; 3]| {
                                let state = w.block(c);
                                let sky = w.sky_light_at(c).unwrap_or(0);
                                let raw = mb::raw_brightness(
                                    sky,
                                    w.block_light_at(c).unwrap_or(0),
                                    darken,
                                );
                                mb::goals::CellInfo {
                                    grass_block: state.is_some_and(|s| {
                                        chunkwake_world::has_flag(s, chunkwake_world::flags::GRASS)
                                    }),
                                    short_grass: state.is_some_and(|s| {
                                        cells.get(s as usize).is_some_and(|c| c.edible_sheep)
                                    }),
                                    brightness: mb::brightness(raw),
                                    sky: sky == 15,
                                    sea_level: self.login.spawn.sea_level,
                                    air: species == Species::Phantom
                                        && state.is_some_and(|s| self.state_name(s).ends_with(":air")),
                                    sweet_berry_age: state.and_then(|s| {
                                        (self.state_name(s) == "minecraft:sweet_berry_bush")
                                            .then(|| {
                                                self.survival
                                                    .placement
                                                    .prop(s, "age")
                                                    .and_then(|v| v.parse::<u8>().ok())
                                            })
                                            .flatten()
                                    }),
                                    glow_berries: state.is_some_and(|s| {
                                        matches!(
                                            self.state_name(s),
                                            "minecraft:cave_vines" | "minecraft:cave_vines_plant"
                                        ) && self.survival.placement.prop(s, "berries")
                                            == Some("true")
                                    }),
                                    carrot_age: state.and_then(|s| {
                                        (self.state_name(s) == "minecraft:carrots")
                                            .then(|| {
                                                self.survival
                                                    .placement
                                                    .prop(s, "age")
                                                    .and_then(|v| v.parse::<u8>().ok())
                                            })
                                            .flatten()
                                    }),
                                    warm: state.is_some_and(|s| {
                                        self.survival
                                            .block_tags
                                            .get("minecraft:strider_warm_blocks")
                                            .is_some_and(|t| t.contains(self.state_name(s)))
                                    }),
                                    sniffable: state.is_some_and(|s| {
                                        self.survival
                                            .block_tags
                                            .get("minecraft:sniffer_diggable_block")
                                            .is_some_and(|t| t.contains(self.state_name(s)))
                                    }),
                                    water: self.water_at(state),
                                    sand_below: w.block([c[0], c[1] - 1, c[2]]).is_some_and(|s| {
                                        self.survival
                                            .block_tags
                                            .get("minecraft:sand")
                                            .is_some_and(|t| t.contains(self.state_name(s)))
                                    }),
                                    silverfish_host: state.is_some_and(|s| {
                                        matches!(
                                            self.state_name(s),
                                            "minecraft:stone"
                                                | "minecraft:cobblestone"
                                                | "minecraft:stone_bricks"
                                                | "minecraft:mossy_stone_bricks"
                                                | "minecraft:cracked_stone_bricks"
                                                | "minecraft:chiseled_stone_bricks"
                                                | "minecraft:deepslate"
                                        )
                                    }),
                                }
                            };
                            let world = mb::World {
                                shape: &shape,
                                water: &water,
                                cell: Some(&cell),
                                info: Some(&info),
                                min_y,
                            };
                            if matches!(species, Species::Bat | Species::Parrot | Species::Bee)
                                && !e.mob.on_ground
                                && e.mob.ticks.is_multiple_of(10)
                            {
                                vibrations.push((e.mob.pos, "minecraft:flap"));
                            }
                            if e.mob.enderman_teleport {
                                e.mob.enderman_teleport = false;
                                let from = e.mob.pos;
                                let attempts =
                                    16 * u32::from(e.mob.enderman_teleport_attempts.max(1));
                                e.mob.enderman_teleport_attempts = 0;
                                let forbidden = self
                                    .survival
                                    .block_tags
                                    .get("minecraft:enderman_does_not_teleport_to");
                                let mut spot = None;
                                for _ in 0..attempts {
                                    let x = e.mob.pos[0] + (rand::random::<f64>() - 0.5) * 64.0;
                                    let y = e.mob.pos[1]
                                        + f64::from((rand::random::<u32>() % 64) as i32 - 32);
                                    let z = e.mob.pos[2] + (rand::random::<f64>() - 0.5) * 64.0;
                                    let p = [x.floor() as i32, y.floor() as i32, z.floor() as i32];
                                    let air = |q: [i32; 3]| {
                                        w.block(q)
                                            .is_some_and(|s| self.state_name(s).ends_with(":air"))
                                    };
                                    let floor = [p[0], p[1] - 1, p[2]];
                                    let banned = forbidden.is_some_and(|tag| {
                                        [p, floor].into_iter().any(|q| {
                                            w.block(q)
                                                .is_some_and(|s| tag.contains(self.state_name(s)))
                                        })
                                    });
                                    if !banned
                                        && air(p)
                                        && air([p[0], p[1] + 1, p[2]])
                                        && air([p[0], p[1] + 2, p[2]])
                                        && w.block(floor)
                                            .is_some_and(|s| self.survival.placement.sturdy(s, 1))
                                    {
                                        spot = Some([
                                            f64::from(p[0]) + 0.5,
                                            f64::from(p[1]),
                                            f64::from(p[2]) + 0.5,
                                        ]);
                                        break;
                                    }
                                }
                                if let Some(pos) = spot {
                                    e.mob.pos = pos;
                                    e.mob.vel = [0.0; 3];
                                    e.mob.on_ground = true;
                                    sounds.push((
                                        "minecraft:entity.enderman.teleport".to_owned(),
                                        from,
                                        1.0,
                                        false,
                                        crate::sounds::HOSTILE,
                                    ));
                                    vibrations.push((from, "minecraft:teleport"));
                                }
                            }
                            // `Shulker.teleportSomewhere`: 5 попыток в кубе
                            // ±8, пустая клетка и твёрдая опора с любой стороны.
                            if e.mob.shulker_teleport {
                                e.mob.shulker_teleport = false;
                                let base = [
                                    e.mob.pos[0].floor() as i32,
                                    e.mob.pos[1].floor() as i32,
                                    e.mob.pos[2].floor() as i32,
                                ];
                                let off = || (rand::random::<u32>() % 17) as i32 - 8;
                                let dirs: [(u8, [i32; 3]); 6] = [
                                    (0, [0, -1, 0]),
                                    (1, [0, 1, 0]),
                                    (2, [0, 0, -1]),
                                    (3, [0, 0, 1]),
                                    (4, [-1, 0, 0]),
                                    (5, [1, 0, 0]),
                                ];
                                let old = e.mob.pos;
                                'find: for _ in 0..5 {
                                    let p = [base[0] + off(), base[1] + off(), base[2] + off()];
                                    if p[1] <= min_y {
                                        continue;
                                    }
                                    if !w
                                        .block(p)
                                        .is_some_and(|s| self.state_name(s).ends_with(":air"))
                                    {
                                        continue;
                                    }
                                    for &(face, d) in &dirs {
                                        let support = [p[0] + d[0], p[1] + d[1], p[2] + d[2]];
                                        if w.block(support).is_some_and(|s| {
                                            self.survival.placement.sturdy(s, 1)
                                                && self
                                                    .survival
                                                    .block_tags
                                                    .get("minecraft:shulker_does_not_teleport_to")
                                                    .is_none_or(|tag| {
                                                        !tag.contains(self.state_name(s))
                                                    })
                                        }) {
                                            e.mob.pos = [
                                                f64::from(p[0]) + 0.5,
                                                f64::from(p[1]),
                                                f64::from(p[2]) + 0.5,
                                            ];
                                            e.mob.vel = [0.0; 3];
                                            e.mob.on_ground = true;
                                            e.mob.shulker_attach = face;
                                            e.mob.shulker_peek = 0;
                                            e.mob.target = None;
                                            sounds.push((
                                                "minecraft:entity.shulker.teleport".to_owned(),
                                                old,
                                                1.0,
                                                false,
                                                crate::sounds::HOSTILE,
                                            ));
                                            vibrations.push((old, "minecraft:teleport"));
                                            break 'find;
                                        }
                                    }
                                }
                            }
                            if species == Species::Enderman
                                && e.mob.alive()
                                && e.mob.target.is_none()
                            {
                                let eye = [e.mob.pos[0], e.mob.pos[1] + 2.55, e.mob.pos[2]];
                                for &(uuid, feet, yaw, pitch, pumpkin) in &lookers {
                                    if pumpkin {
                                        continue;
                                    }
                                    let from = [feet[0], feet[1] + mb::PLAYER_EYE, feet[2]];
                                    let to = [eye[0] - from[0], eye[1] - from[1], eye[2] - from[2]];
                                    let distance =
                                        (to[0] * to[0] + to[1] * to[1] + to[2] * to[2]).sqrt();
                                    if distance < 1e-6 || distance > 16.0 {
                                        continue;
                                    }
                                    let look =
                                        crate::arrows::aim(f64::from(yaw), f64::from(pitch), 0.0);
                                    let dot = (look[0] * to[0] + look[1] * to[1] + look[2] * to[2])
                                        / distance;
                                    if dot > 1.0 - 0.025 / distance {
                                        e.mob.target = Some(uuid);
                                        break;
                                    }
                                }
                            }
                            if species == Species::Creaking {
                                let eye = [
                                    e.mob.pos[0],
                                    e.mob.pos[1] + e.mob.size().1 * 0.5,
                                    e.mob.pos[2],
                                ];
                                e.mob.creaking_observed =
                                    lookers.iter().any(|&(_, feet, yaw, pitch, _)| {
                                        let from = [feet[0], feet[1] + mb::PLAYER_EYE, feet[2]];
                                        let to =
                                            [eye[0] - from[0], eye[1] - from[1], eye[2] - from[2]];
                                        let distance =
                                            (to[0] * to[0] + to[1] * to[1] + to[2] * to[2]).sqrt();
                                        if distance < 1e-6 || distance > 32.0 {
                                            return false;
                                        }
                                        let look = crate::arrows::aim(
                                            f64::from(yaw),
                                            f64::from(pitch),
                                            0.0,
                                        );
                                        let dot =
                                            (look[0] * to[0] + look[1] * to[1] + look[2] * to[2])
                                                / distance;
                                        dot > 1.0 - 0.1 / distance
                                    });
                            }
                            if species == Species::Enderman && e.mob.in_water && e.mob.alive() {
                                e.mob.health = (e.mob.health - 1.0).max(0.0);
                                if e.mob.health <= 0.0 {
                                    e.mob.death_time = 1;
                                }
                            }
                            // `ElderGuardian.customServerAiStep`: раз в 1200
                            // тиков игроки в 50 блоках получают усталость III.
                            if species == Species::ElderGuardian
                                && e.mob.alive()
                                && (i64::from(e.mob.tick_count) + i64::from(id)).rem_euclid(1200)
                                    == 0
                            {
                                for p in &watchers {
                                    if mb::dist2(p.pos, e.mob.pos) <= 2500.0 {
                                        elder_curses.push(Uuid::from_u128(p.uuid));
                                    }
                                }
                            }
                            if species == Species::Enderman
                                && e.mob.alive()
                                && e.mob.ticks.is_multiple_of(20)
                            {
                                let holdable =
                                    self.survival.block_tags.get("minecraft:enderman_holdable");
                                let air = |p: [i32; 3]| {
                                    w.block(p)
                                        .is_some_and(|s| self.state_name(s).ends_with(":air"))
                                };
                                if let Some(state) = e.mob.carried_block {
                                    if rand::random::<f32>() < 0.15 {
                                        let p = [
                                            e.mob.pos[0].floor() as i32
                                                + rand::random::<i32>().rem_euclid(3)
                                                - 1,
                                            e.mob.pos[1].floor() as i32
                                                + rand::random::<i32>().rem_euclid(2),
                                            e.mob.pos[2].floor() as i32
                                                + rand::random::<i32>().rem_euclid(3)
                                                - 1,
                                        ];
                                        let floor = [p[0], p[1] - 1, p[2]];
                                        if air(p)
                                            && w.block(floor).is_some_and(|s| {
                                                self.survival.placement.sturdy(s, 1)
                                            })
                                        {
                                            e.mob.carried_block = None;
                                            enderman_blocks.push((p, state as u32));
                                        }
                                    }
                                } else {
                                    let p = [
                                        e.mob.pos[0].floor() as i32
                                            + rand::random::<i32>().rem_euclid(3)
                                            - 1,
                                        e.mob.pos[1].floor() as i32
                                            + rand::random::<i32>().rem_euclid(2),
                                        e.mob.pos[2].floor() as i32
                                            + rand::random::<i32>().rem_euclid(3)
                                            - 1,
                                    ];
                                    if let Some(state) = w.block(p)
                                        && holdable
                                            .is_some_and(|tag| tag.contains(self.state_name(state)))
                                        && air([p[0], p[1] + 1, p[2]])
                                    {
                                        e.mob.carried_block = Some(state as i32);
                                        enderman_blocks.push((p, AIR));
                                    }
                                }
                            }
                            let sight = |a: [f64; 3], b: [f64; 3]| self.clear_line(w, a, b);
                            let jump_boost = jump_boost_id.and_then(|id| {
                                e.mob
                                    .effects
                                    .iter()
                                    .find(|effect| effect.id == id)
                                    .map(|effect| effect.amplifier)
                            });
                            if species == Species::Bee {
                                if e.mob.anger_time == 0
                                    && !e.mob.has_nectar
                                    && e.mob.flower_target.is_none()
                                {
                                    e.mob.flower_target = self.bee_flower(w, &e.mob);
                                }
                                if e.mob.has_nectar && self.bee_grow_crop(w, &e.mob) {
                                    e.mob.crops_grown = e.mob.crops_grown.saturating_add(1);
                                }
                            }
                            if species == Species::Dolphin {
                                self.dolphin_item_tick(&mut e.mob);
                            }
                            if species == Species::Axolotl {
                                if e.mob.axolotl_play_dead > 0 {
                                    e.mob.target = None;
                                } else if e
                                    .mob
                                    .target
                                    .is_none_or(|t| !hunt.iter().any(|p| p.uuid == t))
                                {
                                    e.mob.target = hunt
                                        .iter()
                                        .filter(|p| mb::dist2(p.pos, e.mob.pos) <= 16.0 * 16.0)
                                        .min_by(|a, b| {
                                            mb::dist2(a.pos, e.mob.pos)
                                                .total_cmp(&mb::dist2(b.pos, e.mob.pos))
                                        })
                                        .map(|p| p.uuid);
                                }
                                // `PlayDead.start`: Регенерация I на 200 тиков.
                                if e.mob.axolotl_play_dead > 0
                                    && let Some(&regen) =
                                        self.survival.effects.get("minecraft:regeneration")
                                    && !e.mob.effects.iter().any(|x| x.id == regen)
                                {
                                    e.mob
                                        .add_effect(crate::survival::Effect::plain(regen, 0, 200));
                                }
                            }
                            let team_member = if species == Species::Shulker {
                                uuid::Uuid::from_u128(e.mob.uuid).to_string()
                            } else {
                                String::new()
                            };
                            let team = (species == Species::Shulker).then_some(mb::TeamView {
                                board: &team_board,
                                member: &team_member,
                            });
                            let mut senses = mb::Senses {
                                players: &watchers,
                                rand: &mut rand,
                                prey: if species == Species::Wolf {
                                    &wolf_prey[..]
                                } else if species == Species::IronGolem {
                                    &golem_prey[..]
                                } else if species == Species::SnowGolem {
                                    &snow_prey[..]
                                } else if species == Species::Axolotl {
                                    &hunt[..]
                                } else if species == Species::Zoglin {
                                    &zoglin_prey[..]
                                } else if species == Species::PiglinBrute {
                                    &brute_prey[..]
                                } else if species == Species::Ocelot {
                                    &ocelot_prey[..]
                                } else if species == Species::Fox {
                                    &fox_prey[..]
                                } else if species == Species::Goat {
                                    &goat_prey[..]
                                } else if species == Species::Panda {
                                    &panda_prey[..]
                                } else if species == Species::Frog {
                                    &frog_prey[..]
                                } else if species == Species::TraderLlama {
                                    &trader_prey[..]
                                } else if species == Species::Llama {
                                    &llama_prey[..]
                                } else if matches!(
                                    species,
                                    Species::Zombie
                                        | Species::Husk
                                        | Species::Drowned
                                        | Species::ZombieVillager
                                ) {
                                    &zombie_prey[..]
                                } else if species == Species::Vindicator {
                                    if e.mob.vindicator_johnny {
                                        &johnny_prey[..]
                                    } else {
                                        &hostile_prey[..]
                                    }
                                } else if matches!(
                                    species,
                                    Species::Pillager
                                        | Species::Evoker
                                        | Species::Illusioner
                                        | Species::Ravager
                                        | Species::Spider
                                        | Species::CaveSpider
                                        | Species::Slime
                                        | Species::MagmaCube
                                ) {
                                    &hostile_prey[..]
                                } else if species == Species::Piglin {
                                    &piglin_prey[..]
                                } else if matches!(
                                    species,
                                    Species::Guardian | Species::ElderGuardian
                                ) {
                                    &guardian_prey[..]
                                } else if species == Species::Shulker {
                                    &shulker_prey[..]
                                } else if species == Species::Phantom {
                                    &phantom_prey[..]
                                } else if monster
                                    || matches!(species, Species::PolarBear | Species::Armadillo)
                                {
                                    &prey[..]
                                } else {
                                    &[]
                                },
                                // Уже отфильтрованные по виду: строки предметов не сравниваются.
                                tempters: &food_by_species[species as usize][..],
                                kin: if species.is_raider() {
                                    &patrollers[..]
                                } else if matches!(
                                    species,
                                    Species::Spider | Species::CaveSpider | Species::Piglin
                                ) {
                                    &kin[..]
                                } else if monster
                                    && species != Species::Hoglin
                                    && species != Species::Creeper
                                    && species != Species::Phantom
                                    && !matches!(
                                        species,
                                        Species::Skeleton
                                            | Species::Stray
                                            | Species::Bogged
                                            | Species::Parched
                                    )
                                {
                                    &[]
                                } else {
                                    // Скелетам нужен список животных: среди них
                                    // волки для `AvoidEntityGoal<Wolf>`.
                                    &kin[..]
                                },
                                items: &items,
                                trusted_hurts: &trusted_hurts,
                                sight: &sight,
                                difficulty,
                                entity_id: id,
                                bright_outside: darken < 4,
                                mob_griefing,
                                jump_boost,
                                nautilus_targets: &nautilus_targets,
                                team,
                            };
                            if species == Species::Creaking {
                                if e.mob.creaking_home.is_none()
                                    && e.mob.tick_count.is_multiple_of(20)
                                {
                                    e.mob.creaking_home = self.nearest_creaking_heart(w, e.mob.pos);
                                }
                                if let Some(home) = e.mob.creaking_home {
                                    let state = w.block(home);
                                    let heart = state.is_some_and(|s| {
                                        self.state_name(s) == "minecraft:creaking_heart"
                                    });
                                    if !heart {
                                        if e.mob.creaking_tearing == 0 {
                                            e.mob.creaking_tearing = 100;
                                            sounds.push((
                                                "minecraft:entity.creaking.death".to_owned(),
                                                e.mob.pos,
                                                1.0,
                                                false,
                                                crate::sounds::HOSTILE,
                                            ));
                                        }
                                    } else if let Some(state) = state {
                                        // `updateCreakingState`: с защитником сердце
                                        // не бывает `uprooted` — только `active`
                                        // ночью и `dormant` днём.
                                        let desired = if crate::plants::eyeblossom_open_at(
                                            self.day_time.load(Ordering::Relaxed),
                                        ) {
                                            "awake"
                                        } else {
                                            "dormant"
                                        };
                                        if self
                                            .survival
                                            .placement
                                            .prop(state, "creaking_heart_state")
                                            != Some(desired)
                                            && let Some(next) = self.survival.placement.with_prop(
                                                state,
                                                "creaking_heart_state",
                                                desired,
                                            )
                                        {
                                            enderman_blocks.push((home, next));
                                        }
                                    }
                                }
                                if e.mob.creaking_tearing > 0 {
                                    e.mob.creaking_tearing -= 1;
                                    if e.mob.creaking_tearing == 0 {
                                        e.mob.discard = true;
                                    }
                                }
                            }
                            if species == Species::Hoglin && e.mob.tick_count.is_multiple_of(10) {
                                e.mob.flee_from = self.nearest_hoglin_repellent(w, e.mob.pos);
                            }
                            // `CatRelaxOnOwnerGoal.canUse`: спящий владелец в 10
                            // блоках, его кровать/блок из `#cats_can_lie_on`,
                            // место не занято другой лежащей/отдыхающей кошкой.
                            if species == Species::Cat {
                                let had_relax = e.mob.cat_relax_target.is_some();
                                let mut relax = None;
                                if e.mob.tamed
                                    && !e.mob.sitting
                                    && let Some(owner) = e.mob.owner
                                    && let Some(&(owner_pos, head)) = sleeping_owners.get(&owner)
                                    && mb::dist2(e.mob.pos, owner_pos) <= 100.0
                                    && let Some(state) = w.block(head)
                                {
                                    let name = self.state_name(state);
                                    if self
                                        .survival
                                        .block_tags
                                        .get("minecraft:cats_can_lie_on")
                                        .is_some_and(|tag| tag.contains(name))
                                    {
                                        let goal = if name.ends_with("_bed") {
                                            self.survival.placement.partner(state).map(|off| {
                                                [
                                                    head[0] + off[0],
                                                    head[1] + off[1],
                                                    head[2] + off[2],
                                                ]
                                            })
                                        } else {
                                            Some(head)
                                        };
                                        if let Some(goal) = goal {
                                            let gx = f64::from(goal[0]) + 0.5;
                                            let gy = f64::from(goal[1]);
                                            let gz = f64::from(goal[2]) + 0.5;
                                            let occupied = lying_cats.iter().any(|(uuid, pos)| {
                                                *uuid != e.mob.uuid
                                                    && (pos[0] - gx).abs() <= 2.3
                                                    && (pos[1] - gy).abs() <= 2.0
                                                    && (pos[2] - gz).abs() <= 2.3
                                            });
                                            if !occupied {
                                                relax = Some((goal, owner_pos));
                                            }
                                        }
                                    }
                                }
                                if let Some((goal, owner_pos)) = relax {
                                    e.mob.cat_relax_target = Some(goal);
                                    e.mob.cat_relax_owner_pos = Some(owner_pos);
                                } else {
                                    e.mob.cat_relax_target = None;
                                    e.mob.cat_relax_owner_pos = None;
                                }
                                // `CatRelaxOnOwnerGoal.stop` смотрит
                                // `owner.getSleepTimer() >= 100`: держим признак
                                // последнего активного отдыха, пока цель не снята.
                                if had_relax || e.mob.cat_relax_target.is_some() {
                                    e.mob.cat_relax_owner_slept = e.mob.owner.is_some_and(|o| {
                                        sleep_timers
                                            .get(&o)
                                            .is_some_and(|&t| t >= mb::FULL_SLEEP_TICKS)
                                    });
                                } else {
                                    e.mob.cat_relax_owner_slept = false;
                                }
                            }
                            // `CatSitOnBlockGoal` и `CatLieOnBlockGoal`: поиск
                            // подходящего блока в радиусе 8 и проверка цели.
                            if species == Species::Cat && e.mob.tamed && !e.mob.sitting {
                                let air = |q: [i32; 3]| {
                                    w.block(q)
                                        .is_some_and(|s| self.state_name(s).ends_with(":air"))
                                };
                                let sit_ok = |p: [i32; 3]| -> bool {
                                    if !air([p[0], p[1] + 1, p[2]]) {
                                        return false;
                                    }
                                    let Some(state) = w.block(p) else {
                                        return false;
                                    };
                                    let name = self.state_name(state);
                                    let tag = self
                                        .survival
                                        .block_tags
                                        .get("minecraft:cats_can_sit_on")
                                        .is_some_and(|t| t.contains(name));
                                    if !tag
                                        && name != "minecraft:chest"
                                        && name != "minecraft:furnace"
                                        && !name.ends_with("_bed")
                                    {
                                        return false;
                                    }
                                    if name == "minecraft:chest" {
                                        return !viewed_chests.contains(&p);
                                    }
                                    if name == "minecraft:furnace" {
                                        return self.survival.placement.prop(state, "lit")
                                            == Some("true");
                                    }
                                    if name.ends_with("_bed") {
                                        return self.survival.placement.prop(state, "part")
                                            != Some("head");
                                    }
                                    true
                                };
                                let lie_ok = |p: [i32; 3]| -> bool {
                                    if !air([p[0], p[1] + 1, p[2]]) {
                                        return false;
                                    }
                                    let Some(state) = w.block(p) else {
                                        return false;
                                    };
                                    let name = self.state_name(state);
                                    self.survival
                                        .block_tags
                                        .get("minecraft:cats_can_lie_on")
                                        .is_some_and(|t| t.contains(name))
                                        || name.ends_with("_bed")
                                };
                                let base = [
                                    e.mob.pos[0].floor() as i32,
                                    e.mob.pos[1].floor() as i32,
                                    e.mob.pos[2].floor() as i32,
                                ];
                                if let Some(target) = e.mob.cat_sit_target
                                    && !sit_ok(target)
                                {
                                    e.mob.cat_sit_target = None;
                                    e.mob.cat_sit_next = e.mob.tick_count.saturating_add(120);
                                }
                                if let Some(target) = e.mob.cat_lie_target
                                    && !lie_ok(target)
                                {
                                    e.mob.cat_lie_target = None;
                                    e.mob.cat_lying = false;
                                    e.mob.cat_lie_next = e.mob.tick_count.saturating_add(40);
                                }
                                if e.mob.cat_relax_target.is_none() {
                                    if e.mob.cat_sit_target.is_none()
                                        && e.mob.tick_count >= e.mob.cat_sit_next
                                    {
                                        e.mob.cat_sit_target = Self::cat_find_block(base, &sit_ok);
                                        if e.mob.cat_sit_target.is_none() {
                                            e.mob.cat_sit_next =
                                                e.mob.tick_count.saturating_add(120);
                                        }
                                    }
                                    if e.mob.cat_lie_target.is_none()
                                        && !e.mob.cat_lying
                                        && e.mob.tick_count >= e.mob.cat_lie_next
                                    {
                                        e.mob.cat_lie_target = Self::cat_find_block(base, &lie_ok);
                                        if e.mob.cat_lie_target.is_none() {
                                            e.mob.cat_lie_next =
                                                e.mob.tick_count.saturating_add(40);
                                        }
                                    }
                                }
                            }
                            if species == Species::CopperGolem {
                                self.copper_golem_transport_tick(
                                    &mut e.mob,
                                    w,
                                    &world,
                                    &mut senses,
                                    &viewed_chests,
                                    &sitting_cats,
                                );
                            }
                            if species == Species::Warden && e.mob.alive() {
                                // `Warden.tick` → `VibrationSystem.Ticker` + `customServerAiStep`:
                                // таймеры, затухание злости, рык и выбор цели из
                                // `AngerManagement` (цели-селекторы у стража пусты).
                                if e.mob.warden_vibration_cooldown > 0 {
                                    e.mob.warden_vibration_cooldown -= 1;
                                }
                                if e.mob.warden_recent_projectile > 0 {
                                    e.mob.warden_recent_projectile -= 1;
                                }
                                let targetable = |u: u128| {
                                    warden_players.contains(&u) || warden_mob_targets.contains(&u)
                                };
                                let tick20 = (e.mob.tick_count.wrapping_add(1)).is_multiple_of(20);
                                if tick20 {
                                    e.mob.warden_decay_anger();
                                }
                                e.mob.warden_sort_anger(|u| warden_players.contains(&u));
                                if e.mob.warden_roar_remaining > 0 {
                                    e.mob.warden_roar_remaining -= 1;
                                    if e.mob.warden_roar_remaining == 84 - 25 {
                                        exact_sounds.push((
                                            "minecraft:entity.warden.roar".to_owned(),
                                            e.mob.pos,
                                            3.0,
                                            1.0,
                                            sound_source(species),
                                        ));
                                    }
                                    if e.mob.warden_roar_remaining == 0 {
                                        let t = e.mob.warden_roar_target.take();
                                        e.mob.pose = crate::mobs::POSE_STANDING;
                                        if let Some(t) = t
                                            && targetable(t)
                                            && e.mob.warden_anger_for(t) >= 80
                                        {
                                            e.mob.target = Some(t);
                                            e.mob.sonic_cooldown = 200;
                                        }
                                    }
                                } else {
                                    if let Some(t) = e.mob.target {
                                        if !targetable(t) {
                                            e.mob.target = None;
                                            e.mob.warden_clear_anger(t);
                                        } else if e.mob.warden_anger_for(t) < 80 {
                                            e.mob.target = None;
                                        }
                                    }
                                    if e.mob.target.is_none()
                                        && let Some((top, anger)) =
                                            e.mob.warden_top_target(targetable)
                                        && anger >= 80
                                    {
                                        // `SetRoarTarget` + `Roar.start`: 84 тика
                                        // `ROARING`, +20 злости цели, затем
                                        // `setAttackTarget` и кулдаун sonic boom 200.
                                        e.mob.warden_roar_target = Some(top);
                                        e.mob.warden_roar_remaining = 84;
                                        e.mob.pose = crate::mobs::POSE_ROARING;
                                        e.mob.warden_increase_anger(top, 20);
                                        e.mob.nav.stop();
                                    }
                                }
                                if tick20 {
                                    e.mob.warden_client_anger = e.mob.warden_active_anger() as i32;
                                }
                            }
                            if species.is_nautilus() {
                                if let Some((rider, _)) = e.rider
                                    && let Some(&(_, _, yaw, pitch, _)) =
                                        lookers.iter().find(|p| p.0 == rider.as_u128())
                                {
                                    nautilus::tick_ridden(&mut e.mob, yaw, pitch);
                                }
                                if nautilus::tick_dash(&mut e.mob) {
                                    exact_sounds.push((
                                        e.mob.sound("dash_ready"),
                                        e.mob.pos,
                                        1.0,
                                        1.0,
                                        sound_source(species),
                                    ));
                                }
                            }
                            let was_grounded = e.mob.on_ground;
                            let old_pos = e.mob.pos;
                            let old_y = e.mob.pos[1];
                            e.mob.on_fire = e.environment.burning > 0;
                            let prev_target = e.mob.target;
                            let removed = mb::tick(&mut e.mob, &world, &mut senses);
                            if species == Species::SulfurCube && e.mob.alive() && !e.mob.discard {
                                mb::sulfur::shove_players(&mut e.mob, &player_pushes);
                                mb::sulfur::touch_boxes(&mut e.mob, &touch_boxes);
                            }
                            // `Raider.updateNoActionTime`: в активном рейде с целью
                            // игрок/железный голем таймер простоя сбрасывается.
                            if species.is_raider()
                                && raiders.contains(&e.mob.uuid)
                                && e.mob.target.is_some_and(|t| {
                                    watchers.iter().any(|p| p.uuid == t)
                                        || iron_golem_uuids.contains(&t)
                                })
                            {
                                e.mob.no_action = 0;
                            }
                            if let Some(hive) = e.mob.enter_hive.take() {
                                self.bee_enter_hive(hive, &e.mob);
                                despawned.push(id);
                                continue;
                            }
                            // `Vex.setLimitedLife`: истёк срок — discard без лута.
                            // Серный куб в этот же тик кладёт `SulfurExplode`:
                            // событие надо снять до `continue`, иначе взрыва нет.
                            if e.mob.discard {
                                let pos = e.mob.pos;
                                for o in e.mob.out.drain(..) {
                                    match o {
                                        mb::goals::Out::SulfurExplode { power, fire } => {
                                            sulfur_blasts.push((pos, power, fire));
                                        }
                                        other => outs.push((id, other)),
                                    }
                                }
                                despawned.push(id);
                                continue;
                            }
                            // `FollowOwnerGoal.tryTeleportToOwner`: волк
                            // переносится к владельцу, если тот дальше 12 блоков.
                            if species == Species::Wolf
                                && let Some(owner) = e.mob.wolf_teleport_to.take()
                                && let Some(p) = watchers.iter().find(|p| p.uuid == owner).copied()
                            {
                                let air = |q: [i32; 3]| {
                                    w.block(q)
                                        .is_some_and(|s| self.state_name(s).ends_with(":air"))
                                };
                                let mut spot = None;
                                for _ in 0..10 {
                                    let x = (p.pos[0] + (rand() * 2.0 - 1.0) * 3.0).floor() as i32;
                                    let y = (p.pos[1] + (rand() * 2.0 - 1.0)).floor() as i32;
                                    let z = (p.pos[2] + (rand() * 2.0 - 1.0) * 3.0).floor() as i32;
                                    let floor = [x, y - 1, z];
                                    if air([x, y, z])
                                        && air([x, y + 1, z])
                                        && w.block(floor)
                                            .is_some_and(|s| self.survival.placement.sturdy(s, 1))
                                    {
                                        spot = Some([
                                            f64::from(x) + 0.5,
                                            f64::from(y),
                                            f64::from(z) + 0.5,
                                        ]);
                                        break;
                                    }
                                }
                                if let Some(pos) = spot {
                                    e.mob.pos = pos;
                                    e.mob.vel = [0.0; 3];
                                    e.mob.on_ground = true;
                                    e.mob.nav.stop();
                                }
                            }
                            // `Evoker`: приоритет призыва vexes (4), затем
                            // `EvokerAttackSpellGoal` (5) и `EvokerWololoSpellGoal` (6).
                            if species == Species::Evoker && e.mob.alive() {
                                e.mob.spell_cooldown = e.mob.spell_cooldown.saturating_sub(1);
                                e.mob.evoker_fang_cooldown =
                                    e.mob.evoker_fang_cooldown.saturating_sub(1);
                                e.mob.evoker_wololo_cooldown =
                                    e.mob.evoker_wololo_cooldown.saturating_sub(1);
                                if e.mob.spell_cast > 0 {
                                    e.mob.spell_cast -= 1;
                                    if e.mob.spell_cast == 0 {
                                        match e.mob.evoker_spell {
                                            1 => {
                                                let near = vex_positions
                                                    .iter()
                                                    .filter(|p| {
                                                        mb::dist2(**p, e.mob.pos) <= 16.0 * 16.0
                                                    })
                                                    .count();
                                                if near < (rand::random::<u32>() % 8 + 1) as usize {
                                                    for _ in 0..3 {
                                                        let ox = i32::try_from(
                                                            rand::random::<u32>() % 5,
                                                        )
                                                        .unwrap_or(0)
                                                            - 2;
                                                        let oz = i32::try_from(
                                                            rand::random::<u32>() % 5,
                                                        )
                                                        .unwrap_or(0)
                                                            - 2;
                                                        vex_summons.push([
                                                            e.mob.pos[0] + f64::from(ox),
                                                            e.mob.pos[1] + 1.0,
                                                            e.mob.pos[2] + f64::from(oz),
                                                        ]);
                                                    }
                                                }
                                            }
                                            2 => {
                                                if let Some(p) = e.mob.target.and_then(|t| {
                                                    watchers.iter().find(|p| p.uuid == t).copied()
                                                }) {
                                                    for (pos, warmup) in
                                                        mb::evoker_fang_layout(e.mob.pos, p.pos)
                                                    {
                                                        e.mob.out.push(
                                                            mb::goals::Out::EvokerFang {
                                                                pos,
                                                                warmup,
                                                            },
                                                        );
                                                    }
                                                }
                                            }
                                            3 => {
                                                let eye = e.mob.eye();
                                                let best = blue_sheep
                                                    .iter()
                                                    .filter(|(_, pos)| {
                                                        mb::dist2(*pos, e.mob.pos) <= 16.0 * 16.0
                                                            && sight(
                                                                eye,
                                                                [pos[0], pos[1] + 0.8, pos[2]],
                                                            )
                                                    })
                                                    .min_by(|a, b| {
                                                        mb::dist2(a.1, e.mob.pos)
                                                            .total_cmp(&mb::dist2(b.1, e.mob.pos))
                                                    })
                                                    .map(|(uuid, _)| *uuid);
                                                if let Some(target) = best {
                                                    e.mob.out.push(mb::goals::Out::EvokerWololo {
                                                        target,
                                                    });
                                                }
                                            }
                                            _ => {}
                                        }
                                        e.mob.evoker_spell = 0;
                                        sounds.push((
                                            "minecraft:entity.evoker.cast_spell".to_owned(),
                                            e.mob.eye(),
                                            1.0,
                                            false,
                                            crate::sounds::HOSTILE,
                                        ));
                                    }
                                } else if e.mob.target.is_some() && e.mob.spell_cooldown == 0 {
                                    e.mob.evoker_spell = 1;
                                    e.mob.spell_cast = 100;
                                    e.mob.spell_cooldown = 340;
                                    e.mob.nav.stop();
                                    sounds.push((
                                        "minecraft:entity.evoker.prepare_summon".to_owned(),
                                        e.mob.eye(),
                                        1.0,
                                        false,
                                        crate::sounds::HOSTILE,
                                    ));
                                } else if e.mob.target.is_some() && e.mob.evoker_fang_cooldown == 0
                                {
                                    e.mob.evoker_spell = 2;
                                    e.mob.spell_cast = 40;
                                    e.mob.evoker_fang_cooldown = 60;
                                    e.mob.nav.stop();
                                    sounds.push((
                                        "minecraft:entity.evoker.prepare_attack".to_owned(),
                                        e.mob.eye(),
                                        1.0,
                                        false,
                                        crate::sounds::HOSTILE,
                                    ));
                                } else if e.mob.target.is_none()
                                    && e.mob.evoker_wololo_cooldown == 0
                                    && mob_griefing
                                {
                                    let eye = e.mob.eye();
                                    let has_target = blue_sheep.iter().any(|(_, pos)| {
                                        mb::dist2(*pos, e.mob.pos) <= 16.0 * 16.0
                                            && sight(eye, [pos[0], pos[1] + 0.8, pos[2]])
                                    });
                                    if has_target {
                                        e.mob.evoker_spell = 3;
                                        e.mob.spell_cast = 40;
                                        e.mob.evoker_wololo_cooldown = 140;
                                        e.mob.nav.stop();
                                        sounds.push((
                                            "minecraft:entity.evoker.prepare_wololo".to_owned(),
                                            eye,
                                            1.0,
                                            false,
                                            crate::sounds::HOSTILE,
                                        ));
                                    }
                                }
                            }
                            // `Illusioner`: зеркало (4) → невидимость 1200 тиков,
                            // слепота (5) на сложной сложности; каст 20 тиков,
                            // кулдауны 340/180, приоритет зеркала выше.
                            if species == Species::Illusioner && e.mob.alive() {
                                e.mob.illusioner_mirror_cooldown =
                                    e.mob.illusioner_mirror_cooldown.saturating_sub(1);
                                e.mob.illusioner_blindness_cooldown =
                                    e.mob.illusioner_blindness_cooldown.saturating_sub(1);
                                if e.mob.spell_cast > 0 {
                                    e.mob.spell_cast -= 1;
                                    if e.mob.spell_cast == 0 {
                                        match e.mob.evoker_spell {
                                            4 => e.mob.out.push(mb::goals::Out::IllusionerMirror),
                                            5 => {
                                                if let Some(t) = e.mob.target {
                                                    e.mob.out.push(
                                                        mb::goals::Out::IllusionerBlindness {
                                                            target: t,
                                                        },
                                                    );
                                                }
                                            }
                                            _ => {}
                                        }
                                        if e.mob.evoker_spell != 0 {
                                            sounds.push((
                                                "minecraft:entity.illusioner.cast_spell".to_owned(),
                                                e.mob.eye(),
                                                1.0,
                                                false,
                                                crate::sounds::HOSTILE,
                                            ));
                                        }
                                        e.mob.evoker_spell = 0;
                                    }
                                } else if let Some(t) = e.mob.target {
                                    let invisible = self
                                        .survival
                                        .effects
                                        .get("minecraft:invisibility")
                                        .is_some_and(|id| {
                                            e.mob.effects.iter().any(|fx| fx.id == *id)
                                        });
                                    if !invisible && e.mob.illusioner_mirror_cooldown == 0 {
                                        e.mob.evoker_spell = 4;
                                        e.mob.spell_cast = 20;
                                        e.mob.illusioner_mirror_cooldown = 340;
                                        e.mob.nav.stop();
                                        sounds.push((
                                            "minecraft:entity.illusioner.prepare_mirror".to_owned(),
                                            e.mob.eye(),
                                            1.0,
                                            false,
                                            crate::sounds::HOSTILE,
                                        ));
                                    } else if difficulty == 3
                                        && e.mob.illusioner_blindness_cooldown == 0
                                        && e.mob.illusioner_blind_target != Some(t)
                                    {
                                        e.mob.evoker_spell = 5;
                                        e.mob.spell_cast = 20;
                                        e.mob.illusioner_blindness_cooldown = 180;
                                        e.mob.illusioner_blind_target = Some(t);
                                        e.mob.nav.stop();
                                        sounds.push((
                                            "minecraft:entity.illusioner.prepare_blindness"
                                                .to_owned(),
                                            e.mob.eye(),
                                            1.0,
                                            false,
                                            crate::sounds::HOSTILE,
                                        ));
                                    }
                                }
                            }
                            // `Warden.customServerAiStep` + `SonicBoom`.
                            if species == Species::Warden && e.mob.alive() {
                                // `setAttackTarget`: первый sonic boom не раньше 200 тиков.
                                if prev_target != e.mob.target && e.mob.target.is_some() {
                                    e.mob.sonic_cooldown = 200;
                                }
                                if let Some(id) = darkness_id
                                    && (e.mob.tick_count.wrapping_add(id as u32))
                                        .is_multiple_of(120)
                                {
                                    for p in &watchers {
                                        if mb::dist2(e.mob.pos, p.pos) <= 20.0 * 20.0 {
                                            darkness.push(Uuid::from_u128(p.uuid));
                                        }
                                    }
                                }
                                let target_near =
                                    |t: u128| watchers.iter().find(|p| p.uuid == t).copied();
                                if e.mob.sonic_charge > 0 {
                                    e.mob.sonic_charge -= 1;
                                    if e.mob.sonic_charge == 0 {
                                        if let Some(t) = e.mob.sonic_target.take().or(e.mob.target)
                                            && let Some(p) = target_near(t)
                                        {
                                            let source =
                                                [e.mob.pos[0], e.mob.pos[1] + 1.6, e.mob.pos[2]];
                                            let eye = p.eye();
                                            let d = [
                                                eye[0] - source[0],
                                                eye[1] - source[1],
                                                eye[2] - source[2],
                                            ];
                                            let horizontal = (d[0] * d[0] + d[2] * d[2]).sqrt();
                                            let len =
                                                (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                                            if horizontal <= 15.0
                                                && d[1].abs() <= 20.0
                                                && len > 1e-4
                                            {
                                                booms.push((
                                                    Uuid::from_u128(t),
                                                    source,
                                                    eye,
                                                    [d[0] / len, d[1] / len, d[2] / len],
                                                ));
                                            }
                                        }
                                        // 26 тиков остатка поведения + 40 кулдауна.
                                        e.mob.sonic_cooldown = 66;
                                    }
                                } else {
                                    e.mob.sonic_cooldown = e.mob.sonic_cooldown.saturating_sub(1);
                                    if e.mob.sonic_cooldown == 0
                                        && let Some(t) = e.mob.target
                                        && let Some(p) = target_near(t)
                                    {
                                        let dx = p.pos[0] - e.mob.pos[0];
                                        let dz = p.pos[2] - e.mob.pos[2];
                                        let dy = p.pos[1] - e.mob.pos[1];
                                        if (dx * dx + dz * dz).sqrt() <= 15.0 && dy.abs() <= 20.0 {
                                            e.mob.sonic_charge = 34;
                                            e.mob.sonic_target = Some(t);
                                            packets.push((
                                                id,
                                                inv::entity_event(self.ids.entity_event, id, 62),
                                            ));
                                            sounds.push((
                                                "minecraft:entity.warden.sonic_charge".to_owned(),
                                                e.mob.pos,
                                                3.0,
                                                false,
                                                crate::sounds::HOSTILE,
                                            ));
                                        }
                                    }
                                }
                            }
                            // `CopperGolem` полностью окислился: статую поставим
                            // после тика, без дропа и статистик смерти.
                            if e.mob.statue {
                                statues.push(id);
                                continue;
                            }
                            // `EnderDragon`: контактный урон 6 с кулдауном 20 тиков.
                            if e.mob.species == Species::EnderDragon && e.mob.dragon_cooldown == 0 {
                                let (width, height) = e.mob.size();
                                let half = width / 2.0;
                                if let Some(p) = watchers.iter().find(|p| {
                                    (p.pos[0] - e.mob.pos[0]).abs() <= half + 0.3
                                        && (p.pos[2] - e.mob.pos[2]).abs() <= half + 0.3
                                        && p.pos[1] + 1.8 >= e.mob.pos[1]
                                        && p.pos[1] <= e.mob.pos[1] + height
                                }) {
                                    e.mob.dragon_cooldown = 20;
                                    self.push_control(
                                        Uuid::from_u128(p.uuid),
                                        Control::Hurt(
                                            6.0,
                                            Cause::Mob("minecraft:ender_dragon"),
                                            Some(e.mob.pos),
                                            0.4,
                                            0,
                                        ),
                                    );
                                }
                            }
                            if removed {
                                // Крипер взорвался (`discard`): без лута и анимации смерти.
                                let blast = e.mob.out.iter().find_map(|o| match o {
                                    mb::goals::Out::Explode(p) => Some(*p),
                                    _ => None,
                                });
                                if let Some(power) = blast {
                                    blasts.push((
                                        id,
                                        e.mob.uuid,
                                        e.mob.powered,
                                        e.mob.effects.clone(),
                                        e.mob.pos,
                                        power,
                                        species.name(),
                                    ));
                                    e.mob.out.clear();
                                    continue;
                                }
                                gone.push(id);
                                continue;
                            }
                            let clipped =
                                border.clip_movement(now, old_pos, e.mob.pos, e.mob.size().0);
                            for axis in [0, 2] {
                                if clipped[axis] != e.mob.pos[axis] {
                                    e.mob.pos[axis] = clipped[axis];
                                    e.mob.vel[axis] = 0.0;
                                }
                            }
                            let descent = (old_y - e.mob.pos[1]).max(0.0);
                            let landed_fall = if !was_grounded && e.mob.on_ground {
                                let fall = e.fall + descent;
                                if species != Species::Phantom
                                    && rand() < crate::soil::trample_chance(fall)
                                {
                                    trampling.push(e.mob.pos);
                                }
                                e.fall = 0.0;
                                Some(fall)
                            } else if !e.mob.on_ground {
                                e.fall += descent;
                                None
                            } else {
                                e.fall = 0.0;
                                None
                            };
                            let (width, height) = e.mob.size();
                            let view = crate::environment::probe(
                                e.mob.pos,
                                width,
                                height,
                                // `Entity.updateFluidOnEyes`: `getEyeY() - 0.11111111F`.
                                e.mob.eye_height() - f64::from(0.111_111_11_f32),
                                |p| self.environment_kind(w.block(p)),
                            );
                            // Беда для `ConversionTracker`: глаза в воде, рыхлый снег.
                            e.mob.eye_in_water = view.submerged;
                            e.mob.in_powder_snow = view.powder_snow;
                            if !view.water
                                && !view.lava
                                && landed_fall.is_some_and(|fall| fall > 0.0)
                            {
                                vibrations.push((e.mob.pos, "minecraft:hit_ground"));
                            }
                            // `LivingEntity.causeFallDamage`: в воде и лаве падение
                            // сбрасывается без урона.
                            if view.water || view.lava {
                                e.fall = 0.0;
                            } else if let Some(fall) = landed_fall {
                                mb::creeper_fall_swell(&mut e.mob, fall);
                                // `Phantom.checkFallDamage` — пустой.
                                let damage = if species == Species::Phantom {
                                    0.0
                                } else {
                                    mb::fall_damage_for(
                                        species,
                                        fall,
                                        mb::safe_fall_distance(species.safe_fall(), jump_boost),
                                    )
                                };
                                if damage > 0.0
                                    && let Some(died) =
                                        mb::hurt(&mut e.mob, damage, mb::Source::default(), 0.0)
                                {
                                    packets.push((
                                        id,
                                        play::hurt_animation(self.ids.hurt_animation, id, 0.0),
                                    ));
                                    packets.push((
                                        id,
                                        play::mob_data(
                                            self.ids.set_entity_data,
                                            id,
                                            e.mob.health,
                                            None,
                                            None,
                                            None,
                                        ),
                                    ));
                                    sounds.push((
                                        e.mob.sound(if died { "death" } else { "hurt" }),
                                        e.mob.pos,
                                        e.mob.volume(),
                                        e.mob.is_baby(),
                                        sound_source(species),
                                    ));
                                    vibrations.push((e.mob.pos, "minecraft:entity_damage"));
                                    if died {
                                        vibrations.push((e.mob.pos, "minecraft:entity_die"));
                                    }
                                }
                            }
                            let old = e.environment;
                            if monster && e.mob.alive() {
                                // Сырая яркость у глаз: монстр на свету быстрее «скучает»
                                // (`Monster.updateNoActionTime`), зомби горит на солнце.
                                let cell = e.mob.eye().map(|v| v.floor() as i32);
                                let sky = w.sky_light_at(cell).unwrap_or(0);
                                let raw = mb::raw_brightness(
                                    sky,
                                    w.block_light_at(cell).unwrap_or(0),
                                    darken,
                                );
                                if mb::brightness(raw) > 0.5 {
                                    e.mob.no_action = e.mob.no_action.saturating_add(2);
                                }
                                let sees_sky = sky == 15;
                                let wet = view.water
                                    || (weather.rain && sees_sky && self.raining_in_view(w, cell));
                                if species.burns_in_sun()
                                    && (species != Species::Phantom || e.mob.should_burn_in_day)
                                    && mb::sun_burn_tick(raw, darken, sees_sky, wet, rand())
                                {
                                    // `Mob.burnUndead`: шлем в слоте головы
                                    // защищает и теряет `nextInt(2)` прочности;
                                    // без шлема — `igniteForSeconds(8)`.
                                    let protection = |m: &Mob| {
                                        if species == Species::ZombieNautilus {
                                            (6, m.body_armor)
                                        } else {
                                            (5, m.equipment[5])
                                        }
                                    };
                                    if let (_, Some(helmet)) = protection(&e.mob) {
                                        let max = self.item_max_damage(helmet.item);
                                        if wear_sun_helmet(&mut e.mob, (rand() * 2.0) as i32, max)
                                            .is_some()
                                        {
                                            packets.push((
                                                id,
                                                play::set_equipment(
                                                    self.ids.set_equipment,
                                                    id,
                                                    &[protection(&e.mob)],
                                                ),
                                            ));
                                        }
                                    } else {
                                        e.environment.burning = e.environment.burning.max(160);
                                    }
                                }
                            }
                            // `Strider`: вода или дождь снимают 1 HP раз в 10 тиков.
                            if e.mob.species == Species::Strider && e.mob.alive() {
                                let cell = e.mob.eye().map(|v| v.floor() as i32);
                                let sees_sky = w.sky_light_at(cell).is_some_and(|sky| sky == 15);
                                let wet = view.water
                                    || (weather.rain && sees_sky && self.raining_in_view(w, cell));
                                let (ticks, damage) =
                                    mb::strider_wet_tick(e.mob.strider_wet_ticks, wet);
                                e.mob.strider_wet_ticks = ticks;
                                if damage
                                    && let Some(died) =
                                        mb::hurt(&mut e.mob, 1.0, mb::Source::default(), 0.0)
                                {
                                    packets.push((
                                        id,
                                        play::hurt_animation(self.ids.hurt_animation, id, 0.0),
                                    ));
                                    packets.push((
                                        id,
                                        play::mob_data(
                                            self.ids.set_entity_data,
                                            id,
                                            e.mob.health,
                                            None,
                                            None,
                                            None,
                                        ),
                                    ));
                                    sounds.push((
                                        e.mob.sound(if died { "death" } else { "hurt" }),
                                        e.mob.pos,
                                        e.mob.volume(),
                                        e.mob.is_baby(),
                                        sound_source(species),
                                    ));
                                    vibrations.push((e.mob.pos, "minecraft:entity_damage"));
                                    if died {
                                        vibrations.push((e.mob.pos, "minecraft:entity_die"));
                                    }
                                }
                            }
                            // `SnowGolem.aiStep`: тает в горячих биомах и в воде/дожде,
                            // оставляя снежный след из 4 позиций (`mobGriefing`).
                            if e.mob.species == Species::SnowGolem && e.mob.alive() {
                                let feet = e.mob.pos.map(|v| v.floor() as i32);
                                let biome_weather = w
                                    .biome_at(feet)
                                    .and_then(|b| self.survival.weather_biomes.get(b as usize))
                                    .copied()
                                    .unwrap_or_default();
                                let sees_sky = w
                                    .sky_light_at(e.mob.eye().map(|v| v.floor() as i32))
                                    .is_some_and(|sky| sky == 15);
                                let wet = view.water
                                    || (weather.rain
                                        && sees_sky
                                        && biome_weather
                                            .precipitation_at(feet, self.login.spawn.sea_level)
                                            == crate::weather::Precipitation::Rain);
                                if mb::snow_golem_melts(biome_weather.temperature, wet)
                                    && let Some(died) =
                                        mb::hurt(&mut e.mob, 1.0, mb::Source::default(), 0.0)
                                {
                                    packets.push((
                                        id,
                                        play::hurt_animation(self.ids.hurt_animation, id, 0.0),
                                    ));
                                    packets.push((
                                        id,
                                        play::mob_data(
                                            self.ids.set_entity_data,
                                            id,
                                            e.mob.health,
                                            None,
                                            None,
                                            None,
                                        ),
                                    ));
                                    sounds.push((
                                        e.mob.sound(if died { "death" } else { "hurt" }),
                                        e.mob.pos,
                                        e.mob.volume(),
                                        e.mob.is_baby(),
                                        sound_source(species),
                                    ));
                                    vibrations.push((e.mob.pos, "minecraft:entity_damage"));
                                    if died {
                                        vibrations.push((e.mob.pos, "minecraft:entity_die"));
                                    }
                                }
                            }
                            if e.mob.species == Species::SnowGolem
                                && e.mob.alive()
                                && mob_griefing
                                && let Some(&snow) =
                                    self.survival.block_defaults.get("minecraft:snow")
                            {
                                for p in mb::snow_golem_trail_positions(e.mob.pos) {
                                    let Some(top) = w.block(p) else {
                                        continue;
                                    };
                                    if !self.state_name(top).ends_with(":air") {
                                        continue;
                                    }
                                    let Some(below) = w.block([p[0], p[1] - 1, p[2]]) else {
                                        continue;
                                    };
                                    if !self.snow_survives_on(below) {
                                        continue;
                                    }
                                    enderman_blocks.push((p, snow));
                                    vibrations.push((
                                        [
                                            f64::from(p[0]) + 0.5,
                                            f64::from(p[1]),
                                            f64::from(p[2]) + 0.5,
                                        ],
                                        "minecraft:block_place",
                                    ));
                                }
                            }
                            // `Witch.aiStep` + `RangedAttackGoal`: питьё защитных зелий
                            // и броски splash-зелий раз в 60 тиков.
                            if species == Species::Witch && e.mob.alive() && !e.mob.no_ai {
                                if e.mob.witch_drink_time > 0 {
                                    e.mob.witch_drink_time -= 1;
                                    if e.mob.witch_drink_time == 0 {
                                        match e.mob.witch_drink_kind {
                                            1 => {
                                                e.mob.health =
                                                    (e.mob.health + 4.0).min(e.mob.max_health());
                                                packets.push((
                                                    id,
                                                    play::mob_data(
                                                        self.ids.set_entity_data,
                                                        id,
                                                        e.mob.health,
                                                        None,
                                                        None,
                                                        None,
                                                    ),
                                                ));
                                            }
                                            2 => {
                                                if let Some(&effect) = self
                                                    .survival
                                                    .effects
                                                    .get("minecraft:fire_resistance")
                                                {
                                                    e.mob.add_effect(
                                                        crate::survival::Effect::plain(
                                                            effect, 0, 3600,
                                                        ),
                                                    );
                                                }
                                            }
                                            3 => {
                                                if let Some(&effect) =
                                                    self.survival.effects.get("minecraft:speed")
                                                {
                                                    e.mob.add_effect(
                                                        crate::survival::Effect::plain(
                                                            effect, 0, 3600,
                                                        ),
                                                    );
                                                }
                                            }
                                            4 => {
                                                if let Some(&effect) = self
                                                    .survival
                                                    .effects
                                                    .get("minecraft:water_breathing")
                                                {
                                                    e.mob.add_effect(
                                                        crate::survival::Effect::plain(
                                                            effect, 0, 3600,
                                                        ),
                                                    );
                                                }
                                            }
                                            _ => {}
                                        }
                                        e.mob.witch_drink_kind = 0;
                                    }
                                } else {
                                    let target_prey = e.mob.target.and_then(|t| {
                                        watchers.iter().find(|p| p.uuid == t).copied()
                                    });
                                    let target_dist2 = target_prey
                                        .map_or(f64::INFINITY, |p| mb::dist2(p.pos, e.mob.pos));
                                    let has_effect = |m: &mb::Mob, name: &str| {
                                        self.survival
                                            .effects
                                            .get(name)
                                            .is_some_and(|id| m.effects.iter().any(|x| x.id == *id))
                                    };
                                    let mut kind = 0u8;
                                    if rand() < 0.15
                                        && view.submerged
                                        && !has_effect(&e.mob, "minecraft:water_breathing")
                                    {
                                        kind = 4;
                                    } else if rand() < 0.15
                                        && (e.mob.on_fire || e.environment.burning > 0)
                                        && !has_effect(&e.mob, "minecraft:fire_resistance")
                                    {
                                        kind = 2;
                                    } else if rand() < 0.05 && e.mob.health < e.mob.max_health() {
                                        kind = 1;
                                    } else if rand() < 0.5
                                        && target_prey.is_some()
                                        && !has_effect(&e.mob, "minecraft:speed")
                                        && target_dist2 > 121.0
                                    {
                                        kind = 3;
                                    }
                                    if kind != 0 {
                                        e.mob.witch_drink_time = 32;
                                        e.mob.witch_drink_kind = kind;
                                        sounds.push((
                                            "minecraft:entity.witch.drink".to_owned(),
                                            e.mob.pos,
                                            1.0,
                                            false,
                                            crate::sounds::HOSTILE,
                                        ));
                                        vibrations.push((e.mob.pos, "minecraft:drink"));
                                    } else if let Some((target, p)) = e.mob.target.zip(target_prey)
                                    {
                                        let target_eye =
                                            [p.pos[0], p.pos[1] + mb::PLAYER_EYE, p.pos[2]];
                                        let eye = e.mob.eye();
                                        let see = self.clear_line(w, eye, target_eye);
                                        let dx = p.pos[0] - e.mob.pos[0];
                                        let dz = p.pos[2] - e.mob.pos[2];
                                        let dist = (dx * dx + dz * dz).sqrt();
                                        e.mob.witch_attack_time -= 1;
                                        if e.mob.witch_attack_time == 0 {
                                            if see {
                                                let (health, effects) = match player_status
                                                    .iter()
                                                    .find(|(id, _, _)| *id == target)
                                                {
                                                    Some((_, h, e)) => (*h, e.as_slice()),
                                                    None => (20.0, &[][..]),
                                                };
                                                let target_has = |name: &str| {
                                                    self.survival.effects.get(name).is_some_and(
                                                        |id| effects.iter().any(|e| e.id == *id),
                                                    )
                                                };
                                                let potion = mb::witch_attack_potion(
                                                    dist,
                                                    health,
                                                    target_has("minecraft:poison"),
                                                    target_has("minecraft:slowness"),
                                                    target_has("minecraft:weakness"),
                                                    rand(),
                                                );
                                                e.mob.out.push(mb::goals::Out::WitchThrow {
                                                    target,
                                                    potion,
                                                });
                                                e.mob.witch_attack_time = 60;
                                            }
                                        } else if e.mob.witch_attack_time < 0 {
                                            let f = (dist / 10.0).clamp(0.1, 1.0);
                                            e.mob.witch_attack_time = (f * 60.0) as i32;
                                        }
                                    } else {
                                        e.mob.witch_attack_time = -1;
                                    }
                                }
                            }
                            // Не подменяем eye_in_water: конверсия смотрит на настоящую воду.
                            let dry_out = species == Species::Nautilus
                                && nautilus_dry_out(&mut e.mob, view.water);
                            let mut exposure = view;
                            if species.is_nautilus() || species == Species::Drowned {
                                exposure.submerged = false;
                            }
                            let pulse = e.environment.step(exposure, server_ticks, false);
                            if species == Species::Nautilus {
                                e.environment.air = e.mob.nautilus_air;
                            }
                            if old.burning == 0 && e.environment.burning > 0
                                || old.burning > 0 && e.environment.burning == 0
                            {
                                packets.push((
                                    id,
                                    inv::set_entity_flags(
                                        self.ids.set_entity_data,
                                        id,
                                        u8::from(e.environment.burning > 0),
                                    ),
                                ));
                            }
                            if old.air != e.environment.air {
                                packets.push((
                                    id,
                                    inv::set_entity_air(
                                        self.ids.set_entity_data,
                                        id,
                                        e.environment.air,
                                    ),
                                ));
                            }
                            if old.frozen != e.environment.frozen {
                                packets.push((
                                    id,
                                    inv::set_entity_frozen(
                                        self.ids.set_entity_data,
                                        id,
                                        e.environment.frozen as i32,
                                    ),
                                ));
                            }
                            let moving = e.mob.vel.iter().any(|v| v.abs() > 0.003);
                            // Зелья: регенерация лечит, яд и иссушение бьют раз в
                            // `25 >> amp` / `40 >> amp` тиков (`LivingEntity.tickEffects`).
                            let fx = e.mob.tick_effects(self.effect_kinds());
                            let effect_meta = if !no_fx_fastpath()
                                && e.mob.effects.is_empty()
                                && e.effect_meta.0.is_empty()
                            {
                                // Быстрый путь: у моба нет эффектов и кэш пуст —
                                // не создаём Vec каждый тик.
                                e.effect_meta.clone()
                            } else {
                                self.effect_particles(&e.mob.effects)
                            };
                            if effect_meta != e.effect_meta {
                                e.effect_meta = effect_meta;
                                let (colors, ambient) = &e.effect_meta;
                                if let Some(&particle) = self
                                    .particle_types
                                    .lock()
                                    .unwrap()
                                    .get("minecraft:entity_effect")
                                {
                                    packets.push((
                                        id,
                                        play::entity_meta(
                                            self.ids.set_entity_data,
                                            id,
                                            &[
                                                (
                                                    10,
                                                    play::Meta::Particles {
                                                        particle,
                                                        colors: colors.clone(),
                                                    },
                                                ),
                                                (11, play::Meta::Bool(*ambient)),
                                            ],
                                        ),
                                    ));
                                }
                            }
                            if fx.heal > 0.0 && e.mob.alive() {
                                e.mob.health = (e.mob.health + fx.heal).min(e.mob.max_health());
                                packets.push((
                                    id,
                                    play::mob_data(
                                        self.ids.set_entity_data,
                                        id,
                                        e.mob.health,
                                        None,
                                        None,
                                        None,
                                    ),
                                ));
                            }
                            // `fireImmune` и `LivingEntity.hurtServer`: огонь не ранит
                            // с Огнестойкостью.
                            let burns = fire_damage
                                && !e.mob.species.info().fire_immune
                                && !self
                                    .survival
                                    .effects
                                    .get("minecraft:fire_resistance")
                                    .is_some_and(|id| e.mob.effects.iter().any(|x| x.id == *id));
                            for (hit, amount) in [
                                (pulse.drown && drowning_damage, 2.0),
                                (dry_out, 2.0),
                                (pulse.freeze && freeze_damage, 1.0),
                                (pulse.lava && burns, 4.0),
                                (pulse.burn && burns && !pulse.lava, 1.0),
                                (pulse.cactus, 1.0),
                                (pulse.berries && moving, 1.0),
                                (pulse.magma && burns, 1.0),
                                (pulse.campfire > 0.0 && burns, pulse.campfire),
                            ]
                            .into_iter()
                            .chain([
                                // `PoisonMobEffect`: не добивает, пока здоровье > 1.
                                (fx.poison && e.mob.health > 1.0, 1.0),
                                (fx.wither, 1.0),
                            ]) {
                                if hit
                                    && let Some(died) =
                                        mb::hurt(&mut e.mob, amount, mb::Source::default(), 0.0)
                                {
                                    packets.push((
                                        id,
                                        play::hurt_animation(self.ids.hurt_animation, id, 0.0),
                                    ));
                                    packets.push((
                                        id,
                                        play::mob_data(
                                            self.ids.set_entity_data,
                                            id,
                                            e.mob.health,
                                            None,
                                            None,
                                            None,
                                        ),
                                    ));
                                    vibrations.push((e.mob.pos, "minecraft:entity_damage"));
                                    if died {
                                        vibrations.push((e.mob.pos, "minecraft:entity_die"));
                                    }
                                }
                            }
                            if let Some(target) = e.mob.strike.take() {
                                let damage = if species == Species::IronGolem {
                                    mb::iron_golem_attack_damage(
                                        e.mob.attack_damage(),
                                        rand::random(),
                                    )
                                } else {
                                    e.mob.attack_damage()
                                };
                                strikes.push((
                                    species,
                                    e.mob.uuid,
                                    Uuid::from_u128(target),
                                    e.mob.pos,
                                    damage,
                                ));
                                if species == Species::IronGolem {
                                    packets.push((
                                        id,
                                        inv::entity_event(self.ids.entity_event, id, 4),
                                    ));
                                    sounds.push((
                                        "minecraft:entity.iron_golem.attack".to_owned(),
                                        e.mob.pos,
                                        1.0,
                                        false,
                                        crate::sounds::HOSTILE,
                                    ));
                                }
                                // `Ravager.doHurtTarget`: `attackTick = 10`,
                                // событие 4 и звук удара.
                                if species == Species::Ravager {
                                    e.mob.ravager_attack_tick = 10;
                                    packets.push((
                                        id,
                                        inv::entity_event(self.ids.entity_event, id, 4),
                                    ));
                                    sounds.push((
                                        "minecraft:entity.ravager.attack".to_owned(),
                                        e.mob.pos,
                                        1.0,
                                        false,
                                        crate::sounds::HOSTILE,
                                    ));
                                }
                            }
                            // `Slime.playerTouch` вызывается для каждого игрока,
                            // чья раздутая рамка пересекла слизня.
                            for target in std::mem::take(&mut e.mob.touch_strikes) {
                                strikes.push((
                                    species,
                                    e.mob.uuid,
                                    Uuid::from_u128(target),
                                    e.mob.pos,
                                    e.mob.attack_damage(),
                                ));
                            }
                            if !e.mob.out.is_empty() {
                                outs.extend(e.mob.out.drain(..).map(|o| (id, o)));
                            }
                            let current_effects: Vec<(i32, u8, u8)> = e
                                .mob
                                .effects
                                .iter()
                                .map(|fx| (fx.id, fx.amplifier, fx.flags()))
                                .collect();
                            if current_effects != e.sent_effects {
                                for fx in &e.mob.effects {
                                    let key = (fx.id, fx.amplifier, fx.flags());
                                    if !e.sent_effects.contains(&key) {
                                        packets.push((
                                            id,
                                            chunkwake_protocol::inventory::update_mob_effect(
                                                self.ids.update_mob_effect,
                                                id,
                                                fx.id,
                                                i32::from(fx.amplifier),
                                                fx.duration,
                                                fx.flags(),
                                            ),
                                        ));
                                    }
                                }
                                for &(old_id, _, _) in &e.sent_effects {
                                    if !e.mob.effects.iter().any(|fx| fx.id == old_id) {
                                        packets.push((
                                            id,
                                            chunkwake_protocol::inventory::remove_mob_effect(
                                                self.ids.remove_mob_effect,
                                                id,
                                                old_id,
                                            ),
                                        ));
                                    }
                                }
                                e.sent_effects = current_effects;
                            }
                            let meta = MobMeta::of(&e.mob);
                            if meta != e.meta {
                                let fields = meta.fields(species, Some(e.meta));
                                e.meta = meta;
                                if !fields.is_empty() {
                                    packets.push((
                                        id,
                                        play::entity_meta(self.ids.set_entity_data, id, &fields),
                                    ));
                                }
                            }
                            let aggressive = e.mob.aggressive;
                            if aggressive != e.aggressive {
                                e.aggressive = aggressive;
                                packets.push((
                                    id,
                                    play::mob_flags(
                                        self.ids.set_entity_data,
                                        id,
                                        if aggressive { 4 } else { 0 } | u8::from(e.mob.no_ai),
                                    ),
                                ));
                            }
                            // `Mob.checkDespawn`: монстры вдали от игроков и в мирной сложности.
                            let nearest = watchers
                                .iter()
                                .map(|p| mb::dist2(p.pos, e.mob.pos))
                                .min_by(f64::total_cmp);
                            let ctx = mb::DespawnCtx {
                                passenger: e.vehicle.is_some(),
                                in_raid: raiders.contains(&e.mob.uuid),
                            };
                            if e.mob.alive()
                                && mb::check_despawn(&mut e.mob, ctx, nearest, peaceful, rand())
                            {
                                despawned.push(id);
                                continue;
                            }
                            // `Mob.baseTick`: `random.nextInt(1000) < ambientSoundTime++`.
                            let ambient_event = if e.mob.alive() && species.info().ambient {
                                let roll = rand::random::<i32>().rem_euclid(1000);
                                let old = e.mob.ambient;
                                if roll < old {
                                    e.mob.ambient = -species.ambient_interval();
                                    let m = &e.mob;
                                    let ambient = if species == Species::Parrot {
                                        mb::parrot_ambient_sound(
                                            peaceful,
                                            rand::random::<u32>(),
                                            rand::random::<u32>(),
                                        )
                                        .map(str::to_owned)
                                    } else if species == Species::Turtle {
                                        (!m.in_water && m.on_ground && !m.is_baby())
                                            .then(|| m.sound("ambient"))
                                    } else if species == Species::Warden
                                        && m.pose == crate::mobs::POSE_ROARING
                                    {
                                        // `Warden.getAmbientSound` в рыке — null.
                                        None
                                    } else {
                                        Some(m.sound("ambient"))
                                    };
                                    ambient.map(|ambient| {
                                        (
                                            ambient,
                                            m.pos,
                                            species.volume(),
                                            m.is_baby(),
                                            sound_source(species),
                                        )
                                    })
                                } else {
                                    e.mob.ambient = old.saturating_add(1);
                                    None
                                }
                            } else {
                                None
                            };
                            if let Some(event) = ambient_event {
                                sounds.push(event);
                            }
                            let m = &e.mob;
                            // `Cat.mobTick`: неприрученная кошка выпрашивает еду
                            // каждые 100 тиков, пока работает `CatTemptGoal`.
                            if mb::cat_begs_for_food(
                                species,
                                m.tamed,
                                m.tick_count,
                                m.goals.running(|g| {
                                    matches!(g, crate::mobs::goals::Goal::Tempt { .. })
                                }),
                            ) {
                                exact_sounds.push((
                                    m.sound("beg_for_food"),
                                    m.pos,
                                    1.0,
                                    1.0,
                                    sound_source(species),
                                ));
                            }
                            // `Cat.handleLieDown`: лежащая/отдыхающая кошка
                            // урчит раз в 5 тиков с громкостью 0.6 ± 0.4.
                            if species == Species::Cat
                                && (m.cat_lying || m.cat_relaxed)
                                && m.tick_count.is_multiple_of(5)
                            {
                                let diff = rand::random::<f32>() - rand::random::<f32>();
                                exact_sounds.push((
                                    m.sound("purr"),
                                    m.pos,
                                    0.6 + 0.4 * diff,
                                    1.0,
                                    sound_source(species),
                                ));
                            }
                            // `Parrot.aiStep` → `imitateNearby`: раз в 400 тиков с
                            // шансом 1/2 повторяет звук случайного моба в 20 блоках.
                            if species == Species::Parrot
                                && m.alive()
                                && mb::parrot_imitation_roll(
                                    rand::random::<u32>(),
                                    rand::random::<u32>(),
                                )
                            {
                                let candidates: Vec<_> = parrot_targets
                                    .iter()
                                    .filter(|(pos, size, _)| {
                                        mb::parrot_target_in_range(m.pos, m.size(), *pos, *size)
                                    })
                                    .collect();
                                if !candidates.is_empty() {
                                    let pick = candidates
                                        [(rand::random::<u32>() as usize) % candidates.len()];
                                    exact_sounds.push((
                                        pick.2.to_owned(),
                                        m.pos,
                                        0.7,
                                        mb::parrot_imitation_pitch(
                                            rand::random::<f32>(),
                                            rand::random::<f32>(),
                                        ),
                                        sound_source(species),
                                    ));
                                }
                            }
                            let q = play::quantize(m.pos);
                            let rot = (m.yaw, m.pitch, m.head_yaw);
                            let moved = q != e.sent;
                            let turned = (rot.0 - e.sent_rot.0).abs() > 1.0
                                || (rot.1 - e.sent_rot.1).abs() > 1.0;
                            if moved || turned {
                                e.moves += 1;
                                let packet = match play::delta(e.sent, q)
                                    .filter(|_| !e.moves.is_multiple_of(60))
                                {
                                    Some(d) => play::move_entity_pos_rot(
                                        self.ids.move_entity_pos_rot,
                                        id,
                                        d,
                                        m.yaw,
                                        m.pitch,
                                        m.on_ground,
                                    ),
                                    None => play::teleport_entity(
                                        self.ids.teleport_entity,
                                        id,
                                        m.pos,
                                        m.yaw,
                                        m.pitch,
                                        m.on_ground,
                                    ),
                                };
                                packets.push((id, packet));
                                e.sent = q;
                                (e.sent_rot.0, e.sent_rot.1) = (rot.0, rot.1);
                            }
                            if (rot.2 - e.sent_rot.2).abs() > 1.0 {
                                packets.push((
                                    id,
                                    play::rotate_head(self.ids.rotate_head, id, m.head_yaw),
                                ));
                                e.sent_rot.2 = rot.2;
                            }
                        }
                        (
                            strikes,
                            outs,
                            blasts,
                            despawned,
                            packets,
                            gone,
                            statues,
                            sounds,
                            bucks,
                            darkness,
                            booms,
                            vex_summons,
                            trampling,
                            vibrations,
                            gift_poppies,
                            enderman_blocks,
                            elder_curses,
                            exact_sounds,
                            sulfur_blasts,
                        )
                    })
                };
                // Регион владеет сущностями (как в Folia), но размер
                // адаптивный: par::regions дробит его, если регионов
                // меньше, чем потоков пула.
                let chunk = |(_, e): &(i32, &mut MobEntry)| {
                    let p = e.mob.pos;
                    ((p[0].floor() as i32) >> 4, (p[2].floor() as i32) >> 4)
                };
                // A/B: `CHUNKWAKE_TICK_REGIONS=1` — 8x8-регионы, по умолчанию
                // куски по 64 сущности: синтетический A/B (200 NoAI-свиней,
                // без плагинов) стабильно дал куски не медленнее регионов,
                // поэтому регионный тик остаётся opt-in.
                let parts = if crate::par::regions_enabled() {
                    crate::par::regions(&mut entries, chunk, run)
                } else {
                    crate::par::chunks(&mut entries, 64, run)
                };
                for part in parts {
                    strikes.extend(part.0);
                    outs.extend(part.1);
                    blasts.extend(part.2);
                    despawned.extend(part.3);
                    packets.extend(part.4);
                    gone.extend(part.5);
                    statues.extend(part.6);
                    sounds.extend(part.7);
                    bucks.extend(part.8);
                    darkness.extend(part.9);
                    booms.extend(part.10);
                    vex_summons.extend(part.11);
                    trampling.extend(part.12);
                    vibrations.extend(part.13);
                    gift_poppies.extend(part.14);
                    enderman_blocks.extend(part.15);
                    elder_curses.extend(part.16);
                    exact_sounds.extend(part.17);
                    sulfur_blasts.extend(part.18);
                }
            });
            // `TransportItemsBetweenContainers`: отложенные операции големов
            // применяются после снятия читающего снимка мира.
            let mut transport_ops = Vec::new();
            for e in mobs.values_mut() {
                transport_ops.append(&mut e.mob.transport_ops);
            }
            for (id, old) in targets_before {
                if let Some(e) = mobs.get(&id)
                    && e.mob.target != old
                    && e.mob.alive()
                {
                    target_changes.push((id, e.mob.species, old, e.mob.target));
                }
            }
            drop(mobs);
            self.apply_copper_transport_ops(transport_ops);
        }
        // `Mob.aiStep` + `Fox.pickUpItem`: лиса подбирает предмет, с которым
        // пересекается её хитбокс (+1 по XZ), и меняет несъедобный предмет
        // в пасти на еду. Остаток стопки остаётся в мире.
        let mut fox_taken = Vec::new();
        let mut fox_equipment = Vec::new();
        let mut fox_spits = Vec::new();
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let mut dropped = self.sim().dropped.lock().unwrap();
            let reach = |m: &Mob, pos: [f64; 3]| {
                let (w, h) = m.size();
                (pos[0] - m.pos[0]).abs() <= w / 2.0 + 1.0 + 0.125
                    && (pos[2] - m.pos[2]).abs() <= w / 2.0 + 1.0 + 0.125
                    && pos[1] >= m.pos[1] - 0.25
                    && pos[1] <= m.pos[1] + h + 0.25
            };
            let food = |s: Stack| {
                self.survival
                    .items
                    .get(s.item as usize)
                    .is_some_and(|i| i.food.is_some())
            };
            for (&id, e) in mobs.iter_mut() {
                if e.mob.species != Species::Fox || !e.mob.alive() {
                    continue;
                }
                // `Fox.aiStep`: жуёт/съедает еду из пасти до подбора.
                let food_in_mouth = e.mob.equipment[0].is_some_and(food);
                match e.mob.fox_eat_tick(food_in_mouth, rand::random::<f64>()) {
                    mb::FoxEat::Finish => {
                        e.mob.equipment[0] = None;
                        fox_equipment.push((id, None));
                        sounds.push((
                            "minecraft:entity.generic.eat".to_owned(),
                            e.mob.pos,
                            1.0,
                            false,
                            crate::sounds::NEUTRAL,
                        ));
                        vibrations.push((e.mob.pos, "minecraft:eat"));
                    }
                    mb::FoxEat::Sound => {
                        sounds.push((
                            "minecraft:entity.fox.eat".to_owned(),
                            e.mob.pos,
                            1.0,
                            false,
                            crate::sounds::NEUTRAL,
                        ));
                        packets.push((id, inv::entity_event(self.ids.entity_event, id, 45)));
                    }
                    mb::FoxEat::None => {}
                }
                let Some((item_id, stack)) = dropped
                    .iter()
                    .filter(|(_, d)| d.pickup_delay == 0 && reach(&e.mob, d.pos))
                    .min_by(|a, b| {
                        mb::dist2(a.1.pos, e.mob.pos).total_cmp(&mb::dist2(b.1.pos, e.mob.pos))
                    })
                    .map(|(&item_id, d)| (item_id, d.stack))
                else {
                    continue;
                };
                let can_hold = e.mob.equipment[0].is_none()
                    || (food(stack) && e.mob.equipment[0].is_none_or(|held| !food(held)));
                if !can_hold {
                    continue;
                }
                if let Some(d) = dropped.get_mut(&item_id) {
                    if d.stack.count > 1 {
                        d.stack.count -= 1;
                    } else {
                        fox_taken.push(item_id);
                    }
                }
                let one = Stack::new(stack.item, 1);
                if let Some(old) = e.mob.equipment[0].replace(one) {
                    fox_spits.push((e.mob.pos, e.mob.yaw, old));
                }
                e.mob.fox_ticks_since_eaten = 0;
                fox_equipment.push((id, Some(one)));
            }
            for id in &fox_taken {
                dropped.remove(id);
            }
        }
        for (id, stack) in fox_equipment {
            packets.push((
                id,
                play::set_equipment(self.ids.set_equipment, id, &[(0, stack)]),
            ));
        }
        for (pos, yaw, stack) in fox_spits {
            let a = f64::from(yaw).to_radians();
            self.drop_item(
                [pos[0] - a.sin(), pos[1] + 1.0, pos[2] + a.cos()],
                [-a.sin() * 0.1, 0.1, a.cos() * 0.1],
                stack,
                items::THROW_DELAY,
            );
            sounds.push((
                "minecraft:entity.fox.spit".to_owned(),
                pos,
                1.0,
                false,
                crate::sounds::NEUTRAL,
            ));
        }
        if !fox_taken.is_empty() {
            self.hub.send(
                None,
                play::remove_entities(self.ids.remove_entities, &fox_taken),
            );
            self.hub.remove_tracked(&fox_taken);
            self.mark_drops_dirty();
        }
        if !target_changes.is_empty() {
            self.target_events(target_changes);
        }
        self.nautilus_breath(&nautilus_riders, now);
        // `RunAroundLikeCrazyGoal`: сброс всадника, `Temper` уже вырос в тике
        // моба; игрок получает телепорт на безопасную точку, как при высадке.
        for (rider, pos, yaw) in bucks {
            let pitch = self.player_at(rider).map_or(0.0, |p| p.2);
            if let Some(spot) = self.leave_horse(rider, yaw) {
                let _ = self.push_control(rider, Control::Teleport(spot, yaw, pitch));
            }
            sounds.push((
                "minecraft:entity.horse.angry".to_owned(),
                pos,
                0.8,
                false,
                crate::sounds::NEUTRAL,
            ));
        }
        for (pos, state) in enderman_blocks {
            self.set_block(pos, state);
        }
        // `OfferFlowerGoal.stop`: цветок в antenna-слот медного голема.
        if !gift_poppies.is_empty() {
            let mut mobs = self.sim().mobs.lock().unwrap();
            for (target, poppy) in gift_poppies {
                let target_id = mobs
                    .iter()
                    .find(|(_, e)| e.mob.uuid == target)
                    .map(|(&id, _)| id);
                let Some(target_id) = target_id else {
                    continue;
                };
                let stack = Stack::new(poppy, 1);
                let Some(entry) = mobs.get_mut(&target_id) else {
                    continue;
                };
                if entry.mob.antenna.is_some() {
                    continue;
                }
                entry.mob.antenna = Some(stack);
                packets.push((
                    target_id,
                    play::set_equipment(self.ids.set_equipment, target_id, &[(7, Some(stack))]),
                ));
            }
        }
        for (pos, event) in vibrations {
            self.emit_vibration(pos, event);
        }
        // Движения и повороты всех мобов тика — одной рассылкой: при стаде,
        // где сдвинулись все, это одна запись в канал вместо сотни.
        self.hub.send_many_about(packets);
        for feet in trampling {
            self.trample_farmland(feet);
        }
        for (name, pos, vol, baby, source) in sounds {
            self.play_sound(None, &name, source, pos, vol, mob_pitch(baby));
        }
        for (name, pos, vol, pitch, source) in exact_sounds {
            self.play_sound(None, &name, source, pos, vol, pitch);
        }
        // `ElderGuardian`: усталость III на 5 минут и вспышка у клиента.
        if !elder_curses.is_empty()
            && let Some(effect) = self
                .survival
                .effects
                .get("minecraft:mining_fatigue")
                .copied()
        {
            for uuid in elder_curses {
                let _ = self.push_control(
                    uuid,
                    Control::Effect {
                        effect: crate::survival::Effect::plain(effect, 2, 6000),
                        force: false,
                        command: false,
                    },
                );
                self.send_to(
                    uuid,
                    play::game_event(
                        self.ids.game_event,
                        play::game_event::GUARDIAN_ELDER_EFFECT,
                        1.0,
                    ),
                );
            }
        }
        // `MobEffectUtil.addEffectToPlayersAround`: только выжившие и без
        // достаточно долгой тьмы (эффект короче 200 тиков — обновляем).
        if !darkness.is_empty()
            && let Some(&effect_id) = self.survival.effects.get("minecraft:darkness")
        {
            let targets: Vec<Uuid> = {
                let live = self.live.lock().unwrap();
                darkness
                    .into_iter()
                    .filter(|uuid| {
                        live.get(uuid).is_some_and(|l| {
                            matches!(l.game_mode, 0 | 2)
                                && !l
                                    .effects
                                    .iter()
                                    .any(|e| e.id == effect_id && e.duration > 199)
                        })
                    })
                    .collect()
            };
            for uuid in targets {
                let mut effect = survival::Effect::plain(effect_id, 0, 260);
                effect.particles = false;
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
        // `EvokerSummonSpellGoal.performSpellCasting`: 3 vexes.
        for pos in vex_summons {
            if let Some(id) = self.spawn_mob(Species::Vex, pos, 0.0, false, None) {
                let mut mobs = self.sim().mobs.lock().unwrap();
                if let Some(entry) = mobs.get_mut(&id) {
                    entry.mob.limited_life =
                        20 * (30 + i32::try_from(rand::random::<u32>() % 90).unwrap_or(0));
                    entry.mob.no_gravity = true;
                }
            }
        }
        // `SonicBoom.tick`: частицы по лучу, звук, 10 урона и отбрасывание.
        for (target, source, eye, dir) in booms {
            self.play_sound(
                None,
                "minecraft:entity.warden.sonic_boom",
                crate::sounds::HOSTILE,
                source,
                3.0,
                1.0,
            );
            if let Some(&particle) = self
                .particle_types
                .lock()
                .unwrap()
                .get("minecraft:sonic_boom")
            {
                let len = ((eye[0] - source[0]).powi(2)
                    + (eye[1] - source[1]).powi(2)
                    + (eye[2] - source[2]).powi(2))
                .sqrt();
                let steps = len.floor() as i32 + 7;
                for i in 1..steps {
                    let f = f64::from(i);
                    let at = [
                        source[0] + dir[0] * f,
                        source[1] + dir[1] * f,
                        source[2] + dir[2] * f,
                    ];
                    self.hub.send(
                        None,
                        play::level_particles(
                            self.ids.level_particles,
                            particle,
                            false,
                            at,
                            [0.0; 3],
                            0.0,
                            1,
                        ),
                    );
                }
            }
            let entity = self
                .hub
                .players
                .lock()
                .unwrap()
                .get(&target)
                .map(|p| p.entity_id);
            self.push_control(
                target,
                Control::Hurt(
                    10.0,
                    Cause::SonicBoom("minecraft:warden"),
                    Some(source),
                    0.0,
                    0,
                ),
            );
            if let Some(entity) = entity {
                self.hub.send(
                    None,
                    play::set_entity_motion(
                        self.ids.set_entity_motion,
                        entity,
                        [dir[0] * 2.5, dir[1] * 0.5, dir[2] * 2.5],
                    ),
                );
            }
        }
        // `SilverfishMergeWithStoneGoal.start`: блок-хозяин становится
        // заражённым, клиентам уходит событие 20 (`Mob.spawnAnim`), и только
        // затем сущность удаляется — иначе событие не успеет сыграть по
        // уже удалённому id. Если блок успел измениться (две чешуйницы в
        // одном тике выбрали один блок), моб остаётся жив.
        let mut merged = Vec::new();
        let mut revived = Vec::new();
        let mut rest = Vec::with_capacity(outs.len());
        for (id, out) in outs {
            match out {
                mb::goals::Out::SilverfishMerge { pos } => merged.push((id, pos)),
                other => rest.push((id, other)),
            }
        }
        let outs = rest;
        for (id, pos) in merged {
            if let Some(state) = self.block(pos)
                && let Some(infested) = self.infested_state_for(state)
            {
                {
                    let _edit = self.world_edit.lock().unwrap();
                    self.set_block(pos, infested);
                }
                self.hub
                    .send_about(id, inv::entity_event(self.ids.entity_event, id, 20));
            } else {
                revived.push(id);
            }
        }
        if !revived.is_empty() {
            let mut mobs = self.sim().mobs.lock().unwrap();
            for id in &revived {
                if let Some(e) = mobs.get_mut(id) {
                    e.mob.discard = false;
                    e.mob.out.clear();
                }
            }
            despawned.retain(|id| !revived.contains(id));
        }
        if !despawned.is_empty() {
            let released: Vec<Uuid> = {
                let mut mobs = self.sim().mobs.lock().unwrap();
                despawned
                    .iter()
                    .filter_map(|id| {
                        let e = mobs.remove(id)?;
                        if e.mob.species == Species::CamelHusk {
                            detach_riders(&mut mobs, *id);
                        }
                        e.mob
                            .opened_chest_pos
                            .is_some()
                            .then_some(Uuid::from_u128(e.mob.uuid))
                    })
                    .collect()
            };
            for uuid in released {
                self.release_viewer(uuid);
            }
            let mut causes = self.love_cause.lock().unwrap();
            for id in &despawned {
                causes.remove(id);
            }
            drop(causes);
            self.hub.remove_tracked(&despawned);
        }
        for (species, attacker, target, from, damage) in strikes {
            self.mob_strike(species, Uuid::from_u128(attacker), target, from, damage);
        }
        if !blasts.is_empty() {
            let ids: Vec<i32> = blasts.iter().map(|b| b.0).collect();
            let released: Vec<Uuid> = {
                let mut mobs = self.sim().mobs.lock().unwrap();
                ids.iter()
                    .filter_map(|id| {
                        let e = mobs.remove(id)?;
                        e.mob
                            .opened_chest_pos
                            .is_some()
                            .then_some(Uuid::from_u128(e.mob.uuid))
                    })
                    .collect()
            };
            for uuid in released {
                self.release_viewer(uuid);
            }
            self.hub.remove_tracked(&ids);
            for (_, uuid, powered, effects, pos, power, kind) in blasts {
                if kind == "minecraft:creeper" {
                    self.explode_creeper(pos, power, uuid, powered);
                } else {
                    self.explode_mob(pos, power, kind);
                }
                self.spawn_creeper_cloud(pos, effects);
            }
        }
        for (pos, power, fire) in sulfur_blasts {
            if self.vars.flag("tnt_explodes") {
                self.explode_at(pos, power, fire, true);
            }
        }
        self.apply_mob_outs(outs);
        if !statues.is_empty() {
            let converted: Vec<(i32, MobEntry)> = {
                let mut mobs = self.sim().mobs.lock().unwrap();
                statues
                    .iter()
                    .filter_map(|id| Some((*id, mobs.remove(id)?)))
                    .collect()
            };
            self.hub.remove_tracked(&statues);
            for (_, e) in converted {
                if e.mob.opened_chest_pos.is_some() {
                    self.release_viewer(Uuid::from_u128(e.mob.uuid));
                }
                self.golem_statue(&e.mob);
            }
        }
        if !gone.is_empty() {
            // `Slime.remove`: число детей решается (и `SlimeSplitEvent` идёт),
            // пока умерший ещё в мире.
            let splits: Vec<(i32, i32)> = {
                let mobs = self.sim().mobs.lock().unwrap();
                gone.iter()
                    .filter(|id| {
                        mobs.get(id)
                            .is_some_and(|e| e.mob.species.is_cube() && e.mob.cube_size > 1)
                    })
                    .map(|&id| (id, 2 + rand::random::<u32>().rem_euclid(3) as i32))
                    .collect()
            };
            let splits: Vec<(i32, i32)> = splits
                .into_iter()
                .filter_map(|(id, count)| {
                    let reply =
                        self.sync_event(Event::SlimeSplit, || format!("{id} slime {count}"));
                    match reply.as_deref().map(str::trim) {
                        Some("c") => None,
                        Some(n) if !n.is_empty() => n
                            .parse()
                            .ok()
                            .map(|n: i32| (id, n.clamp(0, MAX_SLIME_SPLIT))),
                        _ => Some((id, count.clamp(0, MAX_SLIME_SPLIT))),
                    }
                })
                .collect();
            let dead: Vec<(i32, MobEntry)> = {
                let mut mobs = self.sim().mobs.lock().unwrap();
                gone.iter()
                    .filter_map(|id| Some((*id, mobs.remove(id)?)))
                    .collect()
            };
            self.hub.remove_tracked(&gone);
            // Смерть наездника/раввагера: снять посадку и обновить
            // `set_passengers` живого транспорта.
            let refresh: Vec<(i32, Vec<i32>)> = {
                let mut mobs = self.sim().mobs.lock().unwrap();
                let mut vehicles: Vec<i32> = Vec::new();
                for (id, e) in &dead {
                    if let Some(v) = e.vehicle {
                        vehicles.push(v);
                    }
                    detach_riders(&mut mobs, *id);
                }
                let mut out = Vec::new();
                for v in vehicles {
                    if !mobs.contains_key(&v) {
                        continue;
                    }
                    out.push((v, reseat(&mut mobs, v)));
                }
                out
            };
            for (vehicle, riders) in refresh {
                self.hub.send_about(
                    vehicle,
                    play::set_passengers(self.ids.set_passengers, vehicle, &riders),
                );
            }
            for (id, e) in dead {
                if e.mob.opened_chest_pos.is_some() {
                    self.release_viewer(Uuid::from_u128(e.mob.uuid));
                }
                self.mob_loot(id, &e);
                if e.mob.species == Species::EnderDragon
                    && self.active_dim() == crate::play::Dimension::End
                {
                    self.dragon_killed();
                }
                // `EndCrystal`: смерть лечащего кристалла бьёт дракона на 10.
                if e.mob.species == Species::EndCrystal {
                    let mut mobs = self.sim().mobs.lock().unwrap();
                    let dragon = mobs
                        .values_mut()
                        .filter(|d| {
                            d.mob.species == Species::EnderDragon
                                && d.mob.alive()
                                && mb::dist2(d.mob.pos, e.mob.pos) <= 32.0 * 32.0
                        })
                        .min_by(|a, b| {
                            mb::dist2(a.mob.pos, e.mob.pos)
                                .total_cmp(&mb::dist2(b.mob.pos, e.mob.pos))
                        });
                    if let Some(d) = dragon {
                        crate::mobs::hurt(
                            &mut d.mob,
                            10.0,
                            crate::mobs::Source::at(e.mob.pos, None),
                            0.0,
                        );
                    }
                }
                if let Some(&(_, count)) = splits.iter().find(|s| s.0 == id) {
                    self.slime_split(&e.mob, count);
                }
            }
        }
        self.tick_zombie_villager_cures();
        self.tick_hoglin_zombification();
        self.tick_husk_conversion();
        self.tick_silverfish_wake();
        self.tick_witch_heals();
    }

    /// `ZombieVillager.tick` → `finishConversion`: обращённый зомби-житель
    /// становится жителем с сохранённой профессией и скидкой у лечившего.
    fn tick_zombie_villager_cures(&self) {
        let mut cured = Vec::new();
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let ids: Vec<i32> = mobs
                .iter()
                .filter(|(_, e)| {
                    e.mob.species == Species::ZombieVillager
                        && e.mob.alive()
                        && e.mob.conversion_time > 0
                })
                .map(|(&id, _)| id)
                .collect();
            for id in ids {
                let Some(e) = mobs.get_mut(&id) else {
                    continue;
                };
                e.mob.conversion_time -= 1;
                if e.mob.conversion_time <= 0
                    && let Some(e) = mobs.remove(&id)
                {
                    cured.push((id, e.mob));
                }
            }
        }
        for (id, m) in cured {
            self.finish_zombie_villager_conversion(id, &m);
        }
    }

    /// Ближайший блок `#minecraft:hoglin_repellents` в кубе ±8/±3.
    fn nearest_hoglin_repellent(&self, w: &WorldView<'_>, pos: [f64; 3]) -> Option<[f64; 3]> {
        let tag = self
            .survival
            .block_tags
            .get("minecraft:hoglin_repellents")?;
        let base = [
            pos[0].floor() as i32,
            pos[1].floor() as i32,
            pos[2].floor() as i32,
        ];
        let mut best: Option<([f64; 3], f64)> = None;
        for dx in -8..=8 {
            for dy in -3..=3 {
                for dz in -8..=8 {
                    let p = [base[0] + dx, base[1] + dy, base[2] + dz];
                    let Some(state) = w.block(p) else {
                        continue;
                    };
                    if !tag.contains(self.state_name(state)) {
                        continue;
                    }
                    let at = [
                        f64::from(p[0]) + 0.5,
                        f64::from(p[1]) + 0.5,
                        f64::from(p[2]) + 0.5,
                    ];
                    let d = mb::dist2(at, pos);
                    if best.is_none_or(|(_, bd)| d < bd) {
                        best = Some((at, d));
                    }
                }
            }
        }
        best.map(|(at, _)| at)
    }

    /// `CreakingHeartBlockEntity.serverTick`: сердце держит состояние
    /// `dormant`/`active`/`uprooted` (время суток и брёвна по оси) и в
    /// `active` поднимает защитника, если игрок в 32 блоках.
    ///
    /// В ванили у каждого сердца свой `ticker` (`20 + nextInt(5)`); здесь
    /// попытки идут общим шагом 20 тиков, а поиск сердец в 32 блоках вокруг
    /// игроков — раз в 200 тиков (плюс мгновенно по `/setblock`, плагину или
    /// изменению блока).
    fn tick_creaking_hearts(&self) {
        if self.active_dim() != crate::play::Dimension::Overworld {
            return;
        }
        let now = self.game_time.load(Ordering::Relaxed);
        let dim = self.active_dim();
        let players: Vec<[f64; 3]> = {
            let players = self.hub.players.lock().unwrap();
            players
                .values()
                .filter(|p| p.collects && p.dimension == dim)
                .map(|p| p.pos)
                .collect()
        };
        if players.is_empty() {
            return;
        }
        let scan = {
            let last = self.sim().creaking_scan.lock().unwrap();
            *last == 0 || now - *last >= 200
        };
        if scan {
            *self.sim().creaking_scan.lock().unwrap() = now;
            let mut found = Vec::new();
            self.with_world(|w| {
                let mut seen = std::collections::HashSet::new();
                let min_y = self.min_y();
                let is_heart = |s: u32| self.state_name(s) == "minecraft:creaking_heart";
                for player in &players {
                    let base = [
                        player[0].floor() as i32,
                        player[1].floor() as i32,
                        player[2].floor() as i32,
                    ];
                    let (x0, x1) = (base[0] - 32, base[0] + 32);
                    let (y0, y1) = (base[1] - 32, base[1] + 32);
                    let (z0, z1) = (base[2] - 32, base[2] + 32);
                    for cx in (x0 >> 4)..=(x1 >> 4) {
                        for cz in (z0 >> 4)..=(z1 >> 4) {
                            let column = match w.columns.get(&(cx, cz)) {
                                Some((column, _)) => column,
                                None if w.flat => w.template,
                                None => continue,
                            };
                            for (sy, section) in column.sections.iter().enumerate() {
                                let base_y = min_y + sy as i32 * 16;
                                if base_y + 15 < y0 || base_y > y1 {
                                    continue;
                                }
                                // Секции без сердца в палитре пропускаются целиком:
                                // плоский мир в ясную погоду не сканирует 274 тыс. клеток.
                                if !section.any_state(is_heart) {
                                    continue;
                                }
                                for ly in 0..16 {
                                    let y = base_y + ly as i32;
                                    if y < y0 || y > y1 {
                                        continue;
                                    }
                                    for lz in 0..16 {
                                        let z = cz * 16 + lz as i32;
                                        if z < z0 || z > z1 {
                                            continue;
                                        }
                                        for lx in 0..16 {
                                            let x = cx * 16 + lx as i32;
                                            if x < x0 || x > x1 {
                                                continue;
                                            }
                                            if is_heart(section.get(ly * 256 + lz * 16 + lx)) {
                                                let p = [x, y, z];
                                                if seen.insert(p) {
                                                    found.push(p);
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            });
            let mut hearts = self.sim().creaking_hearts.lock().unwrap();
            hearts.retain(|h, _| {
                let hp = [
                    f64::from(h[0]) + 0.5,
                    f64::from(h[1]) + 0.5,
                    f64::from(h[2]) + 0.5,
                ];
                players.iter().any(|p| mb::dist2(hp, *p) <= 64.0 * 64.0)
            });
            for h in found {
                hearts
                    .entry(h)
                    .or_insert(now + mb::creaking_heart_interval(rand::random()));
            }
        }
        // `CreakingHeartBlockEntity.serverTick`: у каждого сердца свой
        // `ticker` (`20 + nextInt(5)`); на нуле — попытка поднять защитника.
        let hearts: Vec<[i32; 3]> = {
            let mut hearts = self.sim().creaking_hearts.lock().unwrap();
            let mut due = Vec::new();
            for (&h, next) in hearts.iter_mut() {
                if now < *next {
                    continue;
                }
                *next = now + mb::creaking_heart_interval(rand::random());
                let hp = [
                    f64::from(h[0]) + 0.5,
                    f64::from(h[1]) + 0.5,
                    f64::from(h[2]) + 0.5,
                ];
                if players.iter().any(|p| mb::dist2(hp, *p) <= 32.0 * 32.0) {
                    due.push(h);
                }
            }
            due
        };
        if hearts.is_empty() {
            return;
        }
        // `gameplay/creaking_active` таймлайна `day`: 12600..23401 — ночь.
        let awake = crate::plants::eyeblossom_open_at(self.day_time.load(Ordering::Relaxed));
        let spawning =
            self.difficulty() != Difficulty::Peaceful && self.vars.flag("spawn_monsters");
        // Защитник: `(id, дом, позиция, persistenceRequired)`. Днём или
        // дальше 34 блоков от сердца `removeProtector(null)` рассыпает его.
        let protectors: Vec<(i32, [i32; 3], [f64; 3], bool)> = {
            let mobs = self.sim().mobs.lock().unwrap();
            mobs.iter()
                .filter(|(_, e)| e.mob.species == Species::Creaking && e.mob.alive())
                .filter_map(|(&id, e)| {
                    e.mob
                        .creaking_home
                        .map(|home| (id, home, e.mob.pos, e.mob.persistent))
                })
                .collect()
        };
        let protector_homes: std::collections::HashSet<[i32; 3]> =
            protectors.iter().map(|p| p.1).collect();
        let mut updates = Vec::new();
        let mut spawns = Vec::new();
        let mut gone = Vec::new();
        self.with_world(|w| {
            let logs_tag = self.survival.block_tags.get("minecraft:pale_oak_logs");
            let air = |q: [i32; 3]| {
                w.block(q)
                    .is_some_and(|s| self.state_name(s).ends_with(":air"))
            };
            let solid = |q: [i32; 3]| {
                w.block(q).is_some_and(|s| {
                    self.survival.placement.sturdy(s, 1) && !self.state_name(s).ends_with("_leaves")
                })
            };
            for heart in hearts {
                let Some(state) = w.block(heart) else {
                    continue;
                };
                if self.state_name(state) != "minecraft:creaking_heart" {
                    gone.push(heart);
                    continue;
                }
                // `CreakingHeartBlock.hasRequiredLogs`: соседи по оси — брёвна
                // из `#minecraft:pale_oak_logs` с той же осью.
                let logs = match self.survival.placement.prop(state, "axis") {
                    Some(axis) => {
                        let dirs: [[i32; 3]; 2] = match axis {
                            "x" => [[-1, 0, 0], [1, 0, 0]],
                            "y" => [[0, -1, 0], [0, 1, 0]],
                            _ => [[0, 0, -1], [0, 0, 1]],
                        };
                        dirs.iter().all(|o| {
                            let q = [heart[0] + o[0], heart[1] + o[1], heart[2] + o[2]];
                            w.block(q).is_some_and(|s| {
                                logs_tag.is_some_and(|t| t.contains(self.state_name(s)))
                                    && self.survival.placement.prop(s, "axis") == Some(axis)
                            })
                        })
                    }
                    None => false,
                };
                let protected = protector_homes.contains(&heart);
                let desired = mb::creaking_heart_state(logs, protected, awake);
                if self.survival.placement.prop(state, "creaking_heart_state") != Some(desired)
                    && let Some(next) =
                        self.survival
                            .placement
                            .with_prop(state, "creaking_heart_state", desired)
                {
                    updates.push((heart, next));
                }
                if !awake || !spawning || protected || !logs {
                    continue;
                }
                // `SpawnUtil.trySpawnMob`: 5 попыток, ±16 XZ, ±8 Y,
                // `ON_TOP_OF_COLLIDER_NO_LEAVES`.
                'spot: for _ in 0..5 {
                    let dx = rand::random::<i32>().rem_euclid(33) - 16;
                    let dy = rand::random::<i32>().rem_euclid(17) - 8;
                    let dz = rand::random::<i32>().rem_euclid(33) - 16;
                    let x = heart[0] + dx;
                    let y = heart[1] + dy;
                    let z = heart[2] + dz;
                    if air([x, y, z]) && air([x, y + 1, z]) && solid([x, y - 1, z]) {
                        spawns.push((
                            [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5],
                            heart,
                        ));
                        break 'spot;
                    }
                }
            }
        });
        if !gone.is_empty() {
            let mut hearts = self.sim().creaking_hearts.lock().unwrap();
            for heart in gone {
                hearts.remove(&heart);
            }
        }
        for (pos, state) in updates {
            self.set_block(pos, state);
        }
        let mut tears = Vec::new();
        for &(id, home, pos, persistent) in &protectors {
            let at = [
                f64::from(home[0]) + 0.5,
                f64::from(home[1]) + 0.5,
                f64::from(home[2]) + 0.5,
            ];
            if (!awake && !persistent) || mb::dist2(pos, at) > 34.0 * 34.0 {
                tears.push(id);
            }
        }
        let mut tear_sounds = Vec::new();
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            for id in tears {
                if let Some(e) = mobs.get_mut(&id)
                    && e.mob.creaking_tearing == 0
                {
                    e.mob.creaking_tearing = 100;
                    tear_sounds.push(e.mob.pos);
                }
            }
        }
        for pos in tear_sounds {
            self.play_sound(
                None,
                "minecraft:entity.creaking.death",
                crate::sounds::HOSTILE,
                pos,
                1.0,
                1.0,
            );
        }
        for (pos, heart) in spawns {
            if self
                .spawn_mob_with(Species::Creaking, pos, 0.0, false, Some("SPAWNER"), |m| {
                    m.creaking_home = Some(heart)
                })
                .is_some()
            {
                self.play_sound(
                    None,
                    "minecraft:entity.creaking.spawn",
                    crate::sounds::HOSTILE,
                    pos,
                    1.0,
                    1.0,
                );
                self.block_sound(
                    None,
                    "minecraft:block.creaking_heart.spawn",
                    heart,
                    1.0,
                    1.0,
                );
            }
        }
    }

    /// Ближайший блок `minecraft:creaking_heart` в кубе ±8.
    fn nearest_creaking_heart(&self, w: &WorldView<'_>, pos: [f64; 3]) -> Option<[i32; 3]> {
        let base = [
            pos[0].floor() as i32,
            pos[1].floor() as i32,
            pos[2].floor() as i32,
        ];
        let mut best: Option<([i32; 3], f64)> = None;
        for dx in -8..=8 {
            for dy in -8..=8 {
                for dz in -8..=8 {
                    let p = [base[0] + dx, base[1] + dy, base[2] + dz];
                    let Some(state) = w.block(p) else {
                        continue;
                    };
                    if self.state_name(state) != "minecraft:creaking_heart" {
                        continue;
                    }
                    let at = [
                        f64::from(p[0]) + 0.5,
                        f64::from(p[1]) + 0.5,
                        f64::from(p[2]) + 0.5,
                    ];
                    let d = mb::dist2(at, pos);
                    if best.is_none_or(|(_, bd)| d < bd) {
                        best = Some((p, d));
                    }
                }
            }
        }
        best.map(|(p, _)| p)
    }

    /// `Hoglin`/`AbstractPiglin.customServerAiStep` → `finishConversion`: вне
    /// `piglin_safe` измерения `timeInOverworld` растёт каждый тик, и на 301-м
    /// хоглин становится зоглином, пиглин и грубый пиглин — зомбифицированным
    /// пиглином. Невосприимчивые (`IsImmuneToZombification`) и без ИИ не
    /// превращаются, счётчик у них обнуляется.
    fn tick_hoglin_zombification(&self) {
        let nether = self.active_dim().environment() == DynamicEnvironment::Nether;
        let mut converted = Vec::new();
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            for (&id, e) in mobs.iter_mut() {
                let (target, sound) = match e.mob.species {
                    Species::Hoglin => (
                        Species::Zoglin,
                        "minecraft:entity.hoglin.converted_to_zombified",
                    ),
                    Species::Piglin => (
                        Species::ZombifiedPiglin,
                        "minecraft:entity.piglin.converted_to_zombified",
                    ),
                    Species::PiglinBrute => (
                        Species::ZombifiedPiglin,
                        "minecraft:entity.piglin_brute.converted_to_zombified",
                    ),
                    _ => continue,
                };
                if !e.mob.alive() {
                    continue;
                }
                if nether || e.mob.immune_to_zombification || e.mob.no_ai {
                    e.mob.hoglin_overworld_time = 0;
                    continue;
                }
                e.mob.hoglin_overworld_time = e.mob.hoglin_overworld_time.saturating_add(1);
                if e.mob.hoglin_overworld_time > 300 {
                    converted.push((id, target, sound));
                }
            }
        }
        let nausea = self.survival.effects.get("minecraft:nausea").copied();
        for (id, target, sound) in converted {
            let Some(old) = self.sim().mobs.lock().unwrap().remove(&id) else {
                continue;
            };
            let old = old.mob;
            self.hub.remove_tracked(&[id]);
            self.play_sound(None, sound, crate::sounds::HOSTILE, old.pos, 1.0, 1.0);
            // `ConversionType.SINGLE`: имя, постоянство, `NoAI`, детёныш,
            // снаряжение с шансами выпадения; `addEffect(NAUSEA, 200)`.
            self.spawn_mob_final(
                target,
                old.pos,
                old.yaw,
                old.age < 0,
                Some("CONVERSION"),
                false,
                |m| {
                    copy_conversion(&old, m);
                    if target == Species::ZombifiedPiglin {
                        m.equipment = old.equipment;
                        m.drop_chances = old.drop_chances;
                    }
                    if let Some(nausea) = nausea {
                        m.add_effect(crate::survival::Effect::plain(nausea, 0, 200));
                    }
                },
            );
        }
    }

    /// `ConversionTracker.tick` (26.x): зомби и кадавр превращаются, держа
    /// глаза в воде (`InWaterTime` 600 тиков, затем `DrownedConversionTime`
    /// 300), скелет — стоя в рыхлом снегу (`FreezingTime` 140, затем
    /// `StrayConversionTime` 300). Вне беды счётчик беды −1 и превращение
    /// снимается; во время превращения таймер убывает и на −1 (301-й тик) моб
    /// сменяется (`convertTo` с `ConversionParams.single(this, true, true)`).
    fn tick_husk_conversion(&self) {
        let mut converts = Vec::new();
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            for (&id, e) in mobs.iter_mut() {
                let m = &mut e.mob;
                let (afflicted, total, target, sound) = match m.species {
                    Species::Zombie => (
                        m.eye_in_water,
                        600,
                        Species::Drowned,
                        "minecraft:entity.zombie.converted_to_drowned",
                    ),
                    Species::Husk => (
                        m.eye_in_water,
                        600,
                        Species::Zombie,
                        "minecraft:entity.husk.converted_to_zombie",
                    ),
                    Species::Skeleton => (
                        m.in_powder_snow,
                        140,
                        Species::Stray,
                        "minecraft:entity.skeleton.converted_to_stray",
                    ),
                    _ => continue,
                };
                if !m.alive() || m.no_ai {
                    continue;
                }
                if !afflicted {
                    m.husk_water_time = -1;
                    m.husk_conversion_time = -1;
                } else if m.husk_conversion_time >= 0 {
                    m.husk_conversion_time -= 1;
                    if m.husk_conversion_time < 0 {
                        converts.push((id, target, sound));
                    }
                } else {
                    m.husk_water_time = m.husk_water_time.saturating_add(1);
                    if m.husk_water_time >= total {
                        m.husk_conversion_time = 300;
                    }
                }
            }
        }
        for (id, target, sound) in converts {
            let Some(old) = self.sim().mobs.lock().unwrap().remove(&id) else {
                continue;
            };
            let old = old.mob;
            self.hub.remove_tracked(&[id]);
            self.spawn_mob_final(
                target,
                old.pos,
                old.yaw,
                old.age < 0,
                Some("CONVERSION"),
                false,
                |m| {
                    copy_conversion(&old, m);
                    m.equipment = old.equipment;
                    m.drop_chances = old.drop_chances;
                },
            );
            // `levelEvent` 1040/1041/1048: громкость 2, высота 1 ± 0.2.
            let pitch = 1.0 + (rand::random::<f32>() - rand::random::<f32>()) * 0.2;
            self.play_sound(None, sound, crate::sounds::HOSTILE, old.pos, 2.0, pitch);
        }
    }

    /// `InfestedBlock.infestedStateByHost`: заражённый вариант блока-хозяина
    /// с переносом `axis` (у deepslate).
    fn infested_state_for(&self, host_state: u32) -> Option<u32> {
        let host = match self.state_name(host_state) {
            "minecraft:stone" => "minecraft:infested_stone",
            "minecraft:cobblestone" => "minecraft:infested_cobblestone",
            "minecraft:stone_bricks" => "minecraft:infested_stone_bricks",
            "minecraft:mossy_stone_bricks" => "minecraft:infested_mossy_stone_bricks",
            "minecraft:cracked_stone_bricks" => "minecraft:infested_cracked_stone_bricks",
            "minecraft:chiseled_stone_bricks" => "minecraft:infested_chiseled_stone_bricks",
            "minecraft:deepslate" => "minecraft:infested_deepslate",
            _ => return None,
        };
        let mut state = *self.survival.block_defaults.get(host)?;
        if let Some(axis) = self.survival.placement.prop(host_state, "axis")
            && let Some(next) = self.survival.placement.with_prop(state, "axis", axis)
        {
            state = next;
        }
        Some(state)
    }

    /// `InfestedBlock.hostStateByInfested`: обычный блок вместо заражённого.
    fn host_state_for(&self, infested_state: u32) -> Option<u32> {
        let host = match self.state_name(infested_state) {
            "minecraft:infested_stone" => "minecraft:stone",
            "minecraft:infested_cobblestone" => "minecraft:cobblestone",
            "minecraft:infested_stone_bricks" => "minecraft:stone_bricks",
            "minecraft:infested_mossy_stone_bricks" => "minecraft:mossy_stone_bricks",
            "minecraft:infested_cracked_stone_bricks" => "minecraft:cracked_stone_bricks",
            "minecraft:infested_chiseled_stone_bricks" => "minecraft:chiseled_stone_bricks",
            "minecraft:infested_deepslate" => "minecraft:deepslate",
            _ => return None,
        };
        let mut state = *self.survival.block_defaults.get(host)?;
        if let Some(axis) = self.survival.placement.prop(infested_state, "axis")
            && let Some(next) = self.survival.placement.with_prop(state, "axis", axis)
        {
            state = next;
        }
        Some(state)
    }

    /// `SilverfishWakeUpFriendsGoal`: через 20 тиков после удара чешуйница
    /// ломает заражённые блоки вокруг (до 10), выпуская сородичей; без
    /// `mob_griefing` блоки просто теряют заражение.
    fn tick_silverfish_wake(&self) {
        let mut wakes = Vec::new();
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            for e in mobs.values_mut() {
                if e.mob.species == Species::Silverfish && e.mob.silverfish_wake_ready {
                    e.mob.silverfish_wake_ready = false;
                    wakes.push(e.mob.pos);
                }
            }
        }
        if wakes.is_empty() {
            return;
        }
        let griefing = self.vars.flag("mob_griefing");
        let mut edits = Vec::new();
        let mut spawns = Vec::new();
        self.with_world(|w| {
            for pos in wakes {
                let base = [
                    pos[0].floor() as i32,
                    pos[1].floor() as i32,
                    pos[2].floor() as i32,
                ];
                let mut broken = 0;
                'scan: for dy in -5..=5 {
                    for dx in -10..=10 {
                        for dz in -10..=10 {
                            if broken >= 10 {
                                break 'scan;
                            }
                            let p = [base[0] + dx, base[1] + dy, base[2] + dz];
                            let Some(state) = w.block(p) else {
                                continue;
                            };
                            let Some(host) = self.host_state_for(state) else {
                                continue;
                            };
                            if griefing {
                                edits.push((p, AIR));
                                spawns.push([
                                    f64::from(p[0]) + 0.5,
                                    f64::from(p[1]),
                                    f64::from(p[2]) + 0.5,
                                ]);
                            } else {
                                edits.push((p, host));
                            }
                            broken += 1;
                            if rand::random::<bool>() {
                                break 'scan;
                            }
                        }
                    }
                }
            }
        });
        for (p, state) in edits {
            self.set_block(p, state);
        }
        for pos in spawns {
            self.spawn_mob(
                Species::Silverfish,
                pos,
                0.0,
                false,
                Some("SILVERFISH_WAKE"),
            );
        }
    }

    fn finish_zombie_villager_conversion(&self, id: i32, m: &Mob) {
        let pos = [
            m.pos[0].floor() as i32,
            m.pos[1].floor() as i32,
            m.pos[2].floor() as i32,
        ];
        self.hub.remove_tracked(&[id]);
        let data = Compound::from([
            ("type".into(), Tag::String(m.villager_kind.clone())),
            (
                "profession".into(),
                Tag::String(m.villager_profession.clone()),
            ),
            ("level".into(), Tag::Int(m.villager_level)),
        ]);
        let mut nbt = Compound::from([
            ("VillagerData".into(), Tag::Compound(data)),
            ("Xp".into(), Tag::Int(m.villager_xp)),
            (
                "UUID".into(),
                Tag::IntArray(
                    (0..4)
                        .rev()
                        .map(|i| (m.uuid >> (32 * i)) as u32 as i32)
                        .collect(),
                ),
            ),
        ]);
        if let Some(offers) = &m.villager_offers_nbt {
            nbt.insert("Offers".into(), offers.clone());
        }
        if let Some(gossips) = &m.villager_gossips_nbt {
            nbt.insert("Gossips".into(), gossips.clone());
        }
        if let Some(villager) = self.summon_villager(m.pos, Some(&nbt)) {
            if let Some(starter) = m.conversion_starter
                && let Some(v) = self.sim().villagers.lock().unwrap().get_mut(&villager)
            {
                v.cured_by(starter);
            }
            self.play_sound(
                None,
                "minecraft:entity.zombie_villager.converted",
                crate::sounds::HOSTILE,
                m.pos,
                1.0,
                1.0,
            );
            self.hub.send(
                None,
                play::level_event(self.ids.level_event, 1027, pos, 0, false),
            );
        }
    }

    /// `Witch.performRangedAttack` по союзному разбойнику: бросок зелья
    /// лечения (`instant_health` при HP ≤ 4, иначе `regeneration`).
    pub(super) fn tick_witch_heals(&self) {
        let raids: Vec<[f64; 3]> = self
            .raids
            .lock()
            .unwrap()
            .iter()
            .map(|r| r.center)
            .collect();
        if raids.is_empty() {
            return;
        }
        let mut throws: Vec<([f64; 3], [f64; 3], bool)> = Vec::new();
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            for entry in mobs.values_mut() {
                if entry.mob.species == Species::Witch && entry.mob.alive() {
                    entry.mob.witch_heal_cooldown = entry.mob.witch_heal_cooldown.saturating_sub(1);
                }
            }
            let raiders: Vec<(i32, [f64; 3], f32, f32)> = mobs
                .iter()
                .filter(|(_, e)| {
                    e.mob.alive() && e.mob.species.is_raider() && e.mob.species != Species::Witch
                })
                .map(|(&id, e)| (id, e.mob.pos, e.mob.health, e.mob.max_health()))
                .collect();
            let ready: Vec<(i32, [f64; 3])> = mobs
                .iter()
                .filter(|(_, e)| {
                    e.mob.species == Species::Witch
                        && e.mob.alive()
                        && e.mob.witch_heal_cooldown == 0
                        && raids
                            .iter()
                            .any(|c| mb::dist2(*c, e.mob.pos) <= 96.0 * 96.0)
                })
                .map(|(&id, e)| (id, e.mob.pos))
                .collect();
            for (witch, wpos) in ready {
                let Some(target) = raiders
                    .iter()
                    .filter(|(_, pos, health, max)| {
                        health < max && mb::dist2(*pos, wpos) <= 10.0 * 10.0
                    })
                    .min_by(|a, b| mb::dist2(a.1, wpos).total_cmp(&mb::dist2(b.1, wpos)))
                else {
                    continue;
                };
                if let Some(entry) = mobs.get_mut(&witch) {
                    entry.mob.witch_heal_cooldown = 60;
                }
                throws.push((wpos, target.1, target.2 <= 4.0));
            }
        }
        for (wpos, tpos, instant) in throws {
            // Радиус splash-зелья — 4 блока, сила падает с расстоянием.
            let allies: Vec<(i32, f64)> = {
                let mobs = self.sim().mobs.lock().unwrap();
                mobs.iter()
                    .filter(|(_, e)| e.mob.alive() && e.mob.species.is_raider())
                    .filter_map(|(&id, e)| {
                        let d = mb::dist2(e.mob.pos, tpos).sqrt();
                        (d <= 4.0).then(|| (id, (1.0 - d / 4.0).clamp(0.0, 1.0)))
                    })
                    .collect()
            };
            for (id, strength) in allies {
                if instant {
                    if let Some(&effect_id) = self.survival.effects.get("minecraft:instant_health")
                    {
                        self.mob_potion_effect(
                            id,
                            survival::Effect::plain(effect_id, 0, 1),
                            survival::instant_effect("minecraft:instant_health", 0),
                            strength,
                        );
                    }
                } else if let Some(&effect_id) = self.survival.effects.get("minecraft:regeneration")
                {
                    let duration = (900.0 * strength).floor() as i32;
                    self.mob_potion_effect(
                        id,
                        survival::Effect::plain(effect_id, 0, duration.max(1)),
                        survival::instant_effect("minecraft:regeneration", 0),
                        strength,
                    );
                }
            }
            self.play_sound(
                None,
                "minecraft:entity.witch.throw",
                crate::sounds::HOSTILE,
                wpos,
                1.0,
                1.0,
            );
        }
    }

    /// Коробки коллизии блока для моба: `getCollisionShape` 26.3.
    ///
    /// Формы берутся из отчёта `shapes.csv` (`BlockPhysics`), а без него —
    /// старый грубый вариант: всё твёрдое — полный куб, жидкости и
    /// заменяемое — ничего.
    pub(super) fn shape_at(&self, s: Option<u32>, c: [i32; 3]) -> &[[f64; 6]] {
        let Some(s) = s else {
            return if c[1] < self.min_y() { mb::FULL } else { &[] };
        };
        if let Some(p) = self.survival.physics.as_deref() {
            return p.boxes_of(s);
        }
        // Без `shapes.csv`: всё твёрдое — полный куб. Флаг считается при
        // сборке мира по именам, сравнения строк здесь нет.
        if chunkwake_world::has_flag(s, chunkwake_world::flags::SOLID) {
            mb::FULL
        } else {
            &[]
        }
    }

    /// Клетка поиска пути: из таблицы состояний, без неё — по форме и воде.
    fn cell_at(&self, s: Option<u32>, c: [i32; 3]) -> mb::path::Cell {
        use mb::path::{Cell, PathType};
        let Some(s) = s else {
            return if c[1] < self.min_y() {
                Cell {
                    kind: PathType::Blocked,
                    flags: Cell::SOLID,
                }
            } else {
                Cell::AIR_CELL
            };
        };
        if let Some(t) = self.survival.path_cells.as_deref()
            && let Some(&cell) = t.get(s as usize)
        {
            return cell;
        }
        if self.water_at(Some(s)) {
            Cell {
                kind: PathType::Water,
                flags: Cell::LAND,
            }
        } else if self.shape_at(Some(s), c).is_empty() {
            Cell::AIR_CELL
        } else {
            Cell {
                kind: PathType::Blocked,
                flags: Cell::SOLID,
            }
        }
    }

    /// Вода ли в блоке (`state_fluid`).
    /// `Dolphin.ItemGoal`/`PlayWithItemsGoal`: подобрать ближайший предмет
    /// в 8 блоках, поносить 100–160 тиков и выбросить.
    fn dolphin_item_tick(&self, m: &mut Mob) {
        if let Some(stack) = m.carried_item {
            if m.play_ticks > 0 {
                m.play_ticks -= 1;
                return;
            }
            m.carried_item = None;
            let vel = [
                rand::random::<f64>() * 0.2 - 0.1,
                0.2,
                rand::random::<f64>() * 0.2 - 0.1,
            ];
            self.drop_item(m.pos, vel, stack, std::time::Duration::ZERO);
            return;
        }
        if let Some(id) = m.item_target_id {
            let hit = {
                let dropped = self.sim().dropped.lock().unwrap();
                dropped.get(&id).map(|d| (d.pos, d.stack))
            };
            let Some((pos, stack)) = hit else {
                m.item_target = None;
                m.item_target_id = None;
                return;
            };
            m.item_target = Some(pos);
            if crate::mobs::dist2(pos, m.pos) < 4.0 {
                self.sim().dropped.lock().unwrap().remove(&id);
                self.hub.remove_tracked(&[id]);
                self.mark_drops_dirty();
                m.item_target = None;
                m.item_target_id = None;
                m.carried_item = Some(stack);
                m.play_ticks = 100 + rand::random::<u32>() % 61;
            }
            return;
        }
        let near = {
            let dropped = self.sim().dropped.lock().unwrap();
            dropped
                .iter()
                .filter(|(_, d)| crate::mobs::dist2(d.pos, m.pos) <= 8.0 * 8.0)
                .min_by(|a, b| {
                    crate::mobs::dist2(a.1.pos, m.pos)
                        .total_cmp(&crate::mobs::dist2(b.1.pos, m.pos))
                })
                .map(|(&id, d)| (id, d.pos))
        };
        if let Some((id, pos)) = near {
            m.item_target_id = Some(id);
            m.item_target = Some(pos);
        }
    }

    /// `BeehiveBlockEntity.addOccupant`: пчела входит в улей, её NBT остаётся
    /// в `bees`; мёд прибавляется на 1 (до 5).
    fn bee_enter_hive(&self, hive: [i32; 3], m: &Mob) {
        let mut be = self
            .block_entity(hive)
            .unwrap_or(chunkwake_world::BlockEntity {
                id: "minecraft:beehive".into(),
                nbt: Compound::new(),
            });
        let mut list = match be.nbt.get("bees") {
            Some(Tag::List(list)) => list.clone(),
            _ => Vec::new(),
        };
        let data = mob_to_nbt(m, &self.survival.effects, &self.item_names);
        list.push(Tag::Compound(Compound::from([(
            "entity_data".into(),
            Tag::Compound(data),
        )])));
        be.nbt.insert("bees".into(), Tag::List(list));
        self.set_block_entity(hive, Some(be));
        if let Some(s) = self.block(hive) {
            let level = self
                .survival
                .placement
                .prop(s, "honey_level")
                .and_then(|v| v.parse::<u8>().ok())
                .unwrap_or(0);
            if level < 5
                && let Some(next) =
                    self.survival
                        .placement
                        .with_prop(s, "honey_level", &(level + 1).to_string())
            {
                self.set_block(hive, next);
            }
        }
    }

    /// Ближайший цветок (`#minecraft:flowers`) в радиусе 5 для `BeePollinateGoal`.
    fn bee_flower(&self, w: &WorldView<'_>, m: &Mob) -> Option<[i32; 3]> {
        let flowers = self.survival.block_tags.get("minecraft:flowers")?;
        let b = [
            m.pos[0].floor() as i32,
            m.pos[1].floor() as i32,
            m.pos[2].floor() as i32,
        ];
        let mut best = None;
        let mut best_d = f64::MAX;
        for dx in -5..=5 {
            for dy in -3..=3 {
                for dz in -5..=5 {
                    let p = [b[0] + dx, b[1] + dy, b[2] + dz];
                    let Some(s) = w.block(p) else { continue };
                    if !flowers.contains(self.state_name(s)) {
                        continue;
                    }
                    let d = f64::from(dx * dx + dy * dy + dz * dz);
                    if d < best_d {
                        best_d = d;
                        best = Some(p);
                    }
                }
            }
        }
        best
    }

    /// `BeeGrowCropGoal`: с шансом 0.3 раз в 20 тиков поднимает на 1 возраст
    /// культуры из `#minecraft:bee_growables`.
    fn bee_grow_crop(&self, w: &WorldView<'_>, m: &Mob) -> bool {
        if !m.has_nectar
            || m.crops_grown >= 10
            || !m.tick_count.is_multiple_of(20)
            || rand::random::<f32>() >= 0.3
        {
            return false;
        }
        let Some(growables) = self.survival.block_tags.get("minecraft:bee_growables") else {
            return false;
        };
        let b = [
            m.pos[0].floor() as i32,
            m.pos[1].floor() as i32,
            m.pos[2].floor() as i32,
        ];
        for dy in 1..=2 {
            let p = [b[0], b[1] - dy, b[2]];
            let Some(s) = w.block(p) else { continue };
            let name = self.state_name(s);
            if !growables.contains(name) {
                continue;
            }
            let Some(age) = self
                .survival
                .placement
                .prop(s, "age")
                .and_then(|v| v.parse::<u8>().ok())
            else {
                continue;
            };
            let Some(next_age) = bee_crop_next_age(name, age) else {
                continue;
            };
            let next = self
                .survival
                .placement
                .with_prop(s, "age", &next_age.to_string());
            if let Some(next) = next {
                self.hub.send(
                    None,
                    play::level_event(self.ids.level_event, 2011, p, 15, false),
                );
                self.set_block(p, next);
                return true;
            }
        }
        false
    }

    pub(super) fn water_at(&self, s: Option<u32>) -> bool {
        let Some(s) = s else { return false };
        match self.mob_cells().get(s as usize) {
            Some(c) => c.water,
            None => crate::fluids::state_fluid(&self.survival.placement, s)
                .is_some_and(|f| f.kind == crate::fluids::Kind::Water),
        }
    }

    /// `FrogAi.TryLaySpawnOnFluidNearLand`: беременная лягушка на земле
    /// ставит икру в соседнюю воду, если сверху свободно.
    pub(super) fn tick_pregnant_frogs(&self) {
        let frogs: Vec<([f64; 3], i32)> = {
            let mobs = self.sim().mobs.lock().unwrap();
            mobs.iter()
                .filter(|(_, e)| {
                    e.mob.alive()
                        && e.mob.species == Species::Frog
                        && e.mob.frog_pregnant
                        && e.mob.on_ground
                        && !e.mob.in_water
                })
                .map(|(&id, e)| (e.mob.pos, id))
                .collect()
        };
        if frogs.is_empty() {
            return;
        }
        let Some(&spawn) = self.survival.block_defaults.get("minecraft:frogspawn") else {
            return;
        };
        let feet = |p: [f64; 3]| {
            [
                p[0].floor() as i32,
                p[1].floor() as i32,
                p[2].floor() as i32,
            ]
        };
        for (pos, id) in frogs {
            let below = feet(pos);
            let below = [below[0], below[1] - 1, below[2]];
            for [dx, dz] in [[0, -1], [1, 0], [0, 1], [-1, 0]] {
                let water = [below[0] + dx, below[1], below[2] + dz];
                if !self.block(water).is_some_and(|s| self.water_at(Some(s))) {
                    continue;
                }
                let site = [water[0], water[1] + 1, water[2]];
                if !self.block(site).is_some_and(|s| {
                    matches!(
                        self.state_name(s),
                        "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air"
                    )
                }) {
                    continue;
                }
                self.set_block(site, spawn);
                self.play_sound(
                    None,
                    "minecraft:entity.frog.lay_spawn",
                    crate::sounds::BLOCKS,
                    pos,
                    1.0,
                    1.0,
                );
                self.emit_vibration(pos, "minecraft:block_place");
                if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&id) {
                    e.mob.frog_pregnant = false;
                }
                break;
            }
        }
    }

    /// `FrogspawnBlock.canSurvive`/`mayPlaceOn`.
    pub(super) fn frogspawn_survives(&self, pos: [i32; 3]) -> bool {
        let below = [pos[0], pos[1] - 1, pos[2]];
        let below_ok = self.block(below).is_some_and(|s| {
            self.water_at(Some(s))
                || self
                    .survival
                    .block_tags
                    .get("minecraft:supports_frogspawn")
                    .is_some_and(|t| t.contains(self.state_name(s)))
        });
        let fluid_free = self
            .block(pos)
            .is_none_or(|s| crate::fluids::state_fluid(&self.survival.placement, s).is_none());
        below_ok && fluid_free
    }

    /// `FrogspawnBlock.hatchFrogspawn`: 2–5 головастиков и звук.
    pub(super) fn hatch_frogspawn(&self, pos: [i32; 3]) {
        let air = self.survival.block_defaults.get("minecraft:air").copied();
        if let Some(air) = air {
            self.set_block(pos, air);
        }
        self.play_sound(
            None,
            "minecraft:block.frogspawn.hatch",
            crate::sounds::BLOCKS,
            [
                f64::from(pos[0]) + 0.5,
                f64::from(pos[1]) + 0.5,
                f64::from(pos[2]) + 0.5,
            ],
            1.0,
            1.0,
        );
        let count = crate::mobs::frogspawn_tadpole_count(rand::random());
        for _ in 0..count {
            let at = [
                f64::from(pos[0]) + crate::mobs::frogspawn_offset(rand::random()),
                f64::from(pos[1]) - 0.5,
                f64::from(pos[2]) + crate::mobs::frogspawn_offset(rand::random()),
            ];
            let yaw = 1.0 + (rand::random::<u32>() % 360) as f32;
            self.spawn_mob_with(Species::Tadpole, at, yaw, false, Some("BREEDING"), |m| {
                m.persistent = true
            });
        }
    }

    /// Лут и опыт умершего моба (`LivingEntity.dropAllDeathLoot`).
    /// `CopperGolem`: поставить статую на месте голема и выронить предмет.
    fn golem_statue(&self, m: &Mob) {
        let pos = [
            m.pos[0].floor() as i32,
            m.pos[1].floor() as i32,
            m.pos[2].floor() as i32,
        ];
        let pl = &self.survival.placement;
        let water = self
            .block(pos)
            .and_then(|s| crate::fluids::state_fluid(pl, s))
            .is_some_and(|f| f.kind == crate::fluids::Kind::Water);
        let replaceable = self.block(pos).is_some_and(|s| {
            matches!(
                self.state_name(s),
                "minecraft:air" | "minecraft:water" | "minecraft:cave_air" | "minecraft:void_air"
            )
        });
        if replaceable
            && let Some(mut st) = pl.default_state("minecraft:oxidized_copper_golem_statue")
        {
            let pose =
                ["standing", "sitting", "running", "star"][rand::random::<u32>() as usize % 4];
            for (key, value) in [
                ("copper_golem_pose", pose),
                ("facing", statue_facing(m.yaw)),
                ("waterlogged", if water { "true" } else { "false" }),
            ] {
                if let Some(next) = pl.with_prop(st, key, value) {
                    st = next;
                }
            }
            self.set_block(pos, st);
        }
        if let Some(stack) = m.item(0) {
            self.drop_item(m.pos, [0.0; 3], stack, items::BLOCK_DELAY);
        }
    }

    fn mob_loot(&self, id: i32, e: &MobEntry) {
        // Моб умер в режиме размножения: его запись в `love_cause` больше
        // никому не нужна. ID не переиспользуются, без этого каждая смерть
        // оставляла в карте запись навсегда.
        self.love_cause.lock().unwrap().remove(&id);
        let m = &e.mob;
        // `CopperGolem` antenna: `setGuaranteedDrop` — выпадает всегда.
        if let Some(antenna) = m.antenna {
            self.drop_item(m.pos, [0.0; 3], antenna, items::BLOCK_DELAY);
        }
        // `WitherBoss.die`: взрыв силой 7 (`ExplosionInteraction.MOB`).
        if m.species == Species::Wither {
            self.explode_mob(
                [m.pos[0], m.pos[1] + m.size().1 / 2.0, m.pos[2]],
                7.0,
                "minecraft:wither",
            );
        }
        // Детёныши животных ничего не роняют; детёныш зомби — как взрослый.
        if let Some((uuid, _)) = e.killer {
            // Убийство капитана рейда (`Raider.isCaptain`): Bad Omen I на
            // 100 минут, затем у деревни он станет Raid Omen.
            if m.raid_leader
                && let Some(&bad_omen) = self.survival.effects.get("minecraft:bad_omen")
            {
                self.push_control(
                    uuid,
                    Control::Effect {
                        effect: survival::Effect::plain(bad_omen, 0, 120_000),
                        force: false,
                        command: false,
                    },
                );
            }
            // `Raider.die` → `Raid.addHeroOfTheVillage`.
            self.raid_hero(uuid, m.uuid);
            self.award_stat(uuid, "minecraft:killed", m.species.name(), 1);
            self.award_stat(uuid, "minecraft:custom", "minecraft:mob_kills", 1);
            let killer_pos = self.live.lock().unwrap().get(&uuid).map(|l| l.pos);
            self.advancement_player_killed_entity(
                uuid,
                m.species.name(),
                m.pos,
                killer_pos,
                e.killer_damage,
            );
        }
        if m.is_baby() && m.species.is_animal() {
            return;
        }
        let weapon = e.killer.and_then(|(_, slot)| (slot >= 0).then_some(slot));
        let held: Slot = e.killer.and_then(|(uuid, _)| {
            let live = self.live.lock().unwrap();
            let l = live.get(&uuid)?;
            weapon.and_then(|s| l.slots[s as usize])
        });
        let level = |n: &str| {
            held.map_or(0, |s| {
                chunkwake_protocol::components::stack_level(s.extra, n)
            })
        };
        let tool = held.map(|s| self.item_name(s.item));
        let color = SHEEP_COLORS[m.color as usize % 16];
        let sheared = m.sheared;
        let on_fire = e.environment.burning > 0;
        let size = m.cube_size;
        let props = move |k: &str| match k {
            "color" => Some(color.to_owned()),
            "sheared" => Some(sheared.to_string()),
            "on_fire" => Some(on_fire.to_string()),
            "size" => Some(size.to_string()),
            _ => None,
        };
        let smelt = |name: &str| {
            let item = self.item_id(name)?;
            let c = self.survival.recipes.cooking(0, item)?;
            Some(self.item_name(c.result.0).to_owned())
        };
        let no_prop = |_: &str| None;
        let ctx = crate::loot::Ctx {
            prop: &no_prop,
            table: m.species.loot(),
            block: "",
            tool,
            level: &level,
            entity: Some(&props),
            killed_by_player: e.killer.is_some(),
            smelt: &smelt,
        };
        let center = [m.pos[0], m.pos[1] + m.size().1 / 2.0, m.pos[2]];
        let origin = m.pos.map(|v| v.floor() as i32);
        let mut drops: Vec<Stack> =
            crate::loot::roll(&self.survival.loot, &ctx, &mut rand::thread_rng())
                .into_iter()
                .filter_map(|drop| {
                    let item = self.item_id(&drop.name)?;
                    let extra = self.loot_extra(&drop, Some(origin))?;
                    let mut stack = Stack::new(item, drop.count.min(self.max_stack(item).max(1)));
                    stack.extra = extra;
                    Some(stack)
                })
                .collect();
        let mut xp = if e.killer.is_some() {
            m.xp(rand::random())
        } else {
            0
        };
        // `Mob.dropCustomDeathLoot`: экипировка по `drop_chances` (с бонусом
        // Добычи 0.01 за уровень); без убийцы — только «сохраняемые» (> 1).
        let killed_by_player = e.killer.is_some();
        let looting = level("minecraft:looting");
        for (slot, _) in mb::EQUIPMENT_SLOTS.iter().enumerate() {
            let Some(stack) = m.item(slot) else { continue };
            let mut chance = m.drop_chance(slot);
            if chance == 0.0 {
                continue;
            }
            let preserve = chance > 1.0;
            if !killed_by_player && !preserve {
                continue;
            }
            chance += 0.01 * looting as f32;
            if rand::random::<f32>() >= chance {
                continue;
            }
            let mut stack = stack;
            if !preserve {
                let max_damage = self
                    .survival
                    .items
                    .get(stack.item as usize)
                    .map_or(0, |i| i.max_damage);
                if max_damage > 0 {
                    let span = (max_damage - 3).max(1) as u32;
                    let inner = rand::random::<u32>() % span;
                    let back = rand::random::<u32>() % (1 + inner);
                    stack.damage = max_damage - back as i32;
                }
            }
            drops.push(stack);
        }
        // `AbstractChestedHorse.dropEquipment`: сундук выпадает вместе с ослом/мулом.
        if matches!(
            m.species,
            Species::Donkey | Species::Mule | Species::Llama | Species::TraderLlama
        ) && m.chested
            && let Some(chest) = self.item_id("minecraft:chest")
        {
            drops.push(Stack::new(chest, 1));
            // `AbstractHorse.dropEquipment`: всё содержимое инвентаря.
            drops.extend(m.chest_items.iter().flatten().copied());
        }
        // `AbstractHorse.dropEquipment`: седло и броня лежат в инвентаре
        // и выпадают всегда.
        if crate::mobs::mount_can_equip_saddle(m.species)
            && m.horse_saddle
            && let Some(saddle) = self.item_id("minecraft:saddle")
        {
            drops.push(Stack::new(saddle, 1));
        }
        if crate::mobs::mount_supports_body_armor(m.species)
            && let Some(armor) = m.body_armor
        {
            drops.push(armor);
        }
        // `Creeper.killedEntity`: заряженный крипер выбивает голову первого
        // убитого вида из `charged_creeper/*`, если включён `mob_drops`.
        if e.charged_creeper_kill
            && self.vars.flag("mob_drops")
            && let Some(head) = mb::charged_creeper_head(m.species)
            && let Some(item) = self.item_id(head)
        {
            drops.push(Stack::new(item, 1));
        }
        // `EntityDeathEvent`: плагин меняет дроп и опыт.
        if let Some(reply) = self.sync_event(Event::MobDeath, || {
            let mut arg = format!(
                "{id} {} {} {} {} {xp}",
                m.species.short(),
                m.pos[0],
                m.pos[1],
                m.pos[2]
            );
            for s in &drops {
                arg.push('\n');
                arg.push_str(&crate::stack_nbt::to_line(*s, self.item_name(s.item)));
            }
            arg
        }) && !reply.trim().is_empty()
        {
            let mut lines = reply.lines();
            xp = lines
                .next()
                .and_then(|v| v.trim().parse().ok())
                .unwrap_or(xp);
            drops = live::parse_stacks(lines, |n| self.item_id(n));
        }
        for stack in drops {
            let vel = items::pop_velocity(rand::random(), rand::random());
            self.drop_item(center, vel, stack, items::BLOCK_DELAY);
        }
        if xp > 0 {
            self.spawn_orbs_with(
                m.pos,
                xp,
                crate::orbs::REASON_ENTITY_DEATH,
                Some(Uuid::from_u128(m.uuid)),
                e.killer.map(|(uuid, _)| uuid),
            );
        }
        // `SculkCatalystBlockEntity`: смерть моба рядом со скалк-катализатором.
        let charge = m.xp(rand::random()).max(1);
        self.sculk_catalyst_death(m.pos, charge);
    }

    /// `Creeper.readAdditionalSaveData`: только `powered`, `Fuse`,
    /// `ExplosionRadius` и `ignited`; отсутствующие ключи не сбрасывают поля
    /// (`/data merge`).
    fn creeper_from_nbt(m: &mut Mob, c: &Compound) {
        if let Some(Tag::Byte(b)) = c.get("powered") {
            m.powered = *b != 0;
        }
        if let Some(Tag::Short(f)) = c.get("Fuse") {
            m.max_swell = i32::from(*f);
        }
        if let Some(Tag::Byte(r)) = c.get("ExplosionRadius") {
            m.explosion_radius = i32::from(*r);
        }
        if let Some(Tag::Byte(b)) = c.get("ignited") {
            m.ignited = *b != 0;
        }
    }

    /// Поля мобов из NBT: `/summon <entity> <pos> <nbt>` и
    /// `/data merge entity`. Повторяет `LivingEntity.readAdditionalSaveData`
    /// и `Mob.readAdditionalSaveData`: `Pos`/`Rotation` применяет вызывающий.
    /// Возвращает изменённые слоты снаряжения для `set_equipment`.
    pub(super) fn apply_mob_nbt(&self, m: &mut Mob, nbt: &Compound) -> Vec<(u8, Option<Stack>)> {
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
        if let Some(Tag::Byte(baby)) = nbt.get("IsBaby") {
            m.age = if *baby != 0 { mb::BABY_AGE } else { 0 };
        }
        if let Some(age) = nbt.get("Age").and_then(Tag::as_i64) {
            m.age = age as i32;
        }
        read_nautilus(m, nbt);
        if let Some(love) = nbt.get("InLove").and_then(Tag::as_i64) {
            m.love = love as i32;
        }
        if let Some(Tag::Byte(persistent)) = nbt.get("PersistenceRequired") {
            m.persistent = *persistent != 0;
        }
        if let Some(Tag::Byte(no_ai)) = nbt.get("NoAI") {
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
        if m.species == Species::Bee
            && let Some(anger) = nbt
                .get("AngerTime")
                .or_else(|| nbt.get("anger_time"))
                .and_then(crate::play::commands::snbt::number)
        {
            m.anger_time = anger.max(0.0) as u32;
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
        if m.species == Species::Rabbit
            && let Some(Tag::Int(v)) = nbt.get("MoreCarrotTicks")
        {
            m.more_carrot_ticks = *v;
        }
        if m.species == Species::Mooshroom {
            if let Some(Tag::String(kind)) = nbt.get("Type") {
                m.mooshroom_brown = kind == "brown";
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
        if let Some(Tag::List(list)) = nbt.get("active_effects") {
            m.effects.clear();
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
                m.add_effect(crate::survival::Effect {
                    id,
                    amplifier,
                    duration,
                    ambient: matches!(e.get("ambient"), Some(Tag::Byte(v)) if *v != 0),
                    particles: !matches!(e.get("show_particles"), Some(Tag::Byte(v)) if *v == 0),
                    show_icon: !matches!(e.get("show_icon"), Some(Tag::Byte(v)) if *v == 0),
                    age: 0,
                });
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
            if eq.get("saddle").is_some_and(|t| {
                t.as_compound()
                    .and_then(|c| c.get("id"))
                    .is_some_and(|id| id == &Tag::String("minecraft:saddle".into()))
            }) {
                m.horse_saddle = true;
                if let Some(saddle) = self.item_id("minecraft:saddle") {
                    changed.push((7, Some(Stack::new(saddle, 1))));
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
        if m.species == Species::Enderman
            && let Some(Tag::Compound(state)) = nbt.get("carriedBlockState")
            && let Some(Tag::String(name)) = state.get("Name")
        {
            m.carried_block = self
                .survival
                .block_defaults
                .get(name)
                .map(|state| *state as i32);
        }
        changed
    }

    /// Урон удара игрока: `base × (0.2 + scale²·0.8)`, крит ×1.5,
    /// бонус чар (`magicBoost`) масштабируется отдельно.
    pub(super) fn melee_damage(base: f32, bonus: f32, scale: f32, crit: bool) -> f32 {
        let scale = scale.clamp(0.0, 1.0);
        let mut damage = base * (0.2 + scale * scale * 0.8);
        if crit {
            damage *= 1.5;
        }
        damage + bonus * scale
    }

    /// `Player.doSweepAttack`: `1 + sweeping_damage_ratio × item_damage`
    /// плюс бонус чар, затем всё умножается на заряд. Sweeping Edge даёт
    /// `level / (level + 1)` (`minecraft:sweeping_edge` в данных 26.3).
    /// `MaceItem.getAttackDamageBonus` без чар: 4×падение до 3 блоков,
    /// 12 + 2×(h−3) до 8, дальше 22 + (h−8).
    pub(super) fn mace_smash_bonus(fall: f32) -> f32 {
        if fall <= 3.0 {
            4.0 * fall
        } else if fall <= 8.0 {
            12.0 + 2.0 * (fall - 3.0)
        } else {
            22.0 + fall - 8.0
        }
    }

    /// Бонус булавы с Density: `getAttackDamageBonus` плюс
    /// `smash_damage_per_fallen_block × fall` (`0.5 × уровень`).
    pub(super) fn mace_smash_damage(fall: f32, density: i32) -> f32 {
        Self::mace_smash_bonus(fall) + 0.5 * density.max(0) as f32 * fall
    }

    pub(super) fn sweep_damage(item_damage: f32, sharpness: f32, sweeping: i32, scale: f32) -> f32 {
        let ratio = if sweeping > 0 {
            f64::from(sweeping) / f64::from(sweeping + 1)
        } else {
            0.0
        };
        let base = 1.0 + ratio as f32 * item_damage + sharpness;
        base * scale.clamp(0.0, 1.0)
    }

    /// Заряд и крит удара: `Player.attack` передаёт их в урон и эффекты.
    pub(super) fn melee_hit(
        &self,
        uuid: Uuid,
        held: Slot,
        vitals: &Vitals,
        passenger: bool,
        gliding: bool,
    ) -> MeleeHit {
        let speed = 4.0
            + held
                .and_then(|s| self.survival.items.get(s.item as usize))
                .map_or(0.0, |i| i.attack_speed);
        let scale = vitals.attack_scale(speed);
        let (pos, on_ground) = self
            .hub
            .players
            .lock()
            .unwrap()
            .get(&uuid)
            .map_or(([0.0; 3], true), |p| (p.pos, p.on_ground));
        // `fallDistance > 0`: крит только на падении, не на подъёме прыжка.
        let crit = scale > 0.9
            && vitals.fall_distance() > 0.0
            && !on_ground
            && !self.standing_in_water(pos)
            && !self.on_climbable(pos)
            && self.effect_amp(vitals, "minecraft:blindness").is_none()
            && !vitals.sprinting
            && !passenger;
        MeleeHit {
            scale,
            crit,
            gliding,
        }
    }

    /// `Entity.onClimbable`: лестницы, лианы и подмостки.
    fn on_climbable(&self, feet: [f64; 3]) -> bool {
        let p = [
            feet[0].floor() as i32,
            feet[1].floor() as i32,
            feet[2].floor() as i32,
        ];
        [p, [p[0], p[1] + 1, p[2]]].iter().any(|&q| {
            self.block(q).is_some_and(|s| {
                matches!(
                    self.state_name(s),
                    "minecraft:ladder"
                        | "minecraft:vine"
                        | "minecraft:scaffolding"
                        | "minecraft:twisting_vines"
                        | "minecraft:twisting_vines_plant"
                        | "minecraft:weeping_vines"
                        | "minecraft:weeping_vines_plant"
                        | "minecraft:cave_vines"
                        | "minecraft:cave_vines_plant"
                )
            })
        })
    }

    /// Удар игрока по мобу (`Player.attack`). Возвращает слот оружия, если оно износилось.
    /// `MaceItem.smashAttack`: звук, частицы и отбрасывание живых в радиусе
    /// 3.5 блока; сила `(3.5 − d) × 0.7`, на падении > 5 — вдвое.
    fn mace_smash(&self, target: i32, user: [f64; 3], fall: f32, on_ground: bool) {
        let heavy = fall > 5.0;
        let sound = if on_ground {
            if heavy {
                "minecraft:item.mace.smash_ground_heavy"
            } else {
                "minecraft:item.mace.smash_ground"
            }
        } else {
            "minecraft:item.mace.smash_air"
        };
        self.play_sound(None, sound, crate::sounds::PLAYERS, user, 1.0, 1.0);
        let mut mobs = self.sim().mobs.lock().unwrap();
        let Some(at) = mobs.get(&target).map(|e| e.mob.pos) else {
            return;
        };
        self.hub.send(
            None,
            play::level_event(
                self.ids.level_event,
                2013,
                [
                    at[0].floor() as i32,
                    at[1].floor() as i32,
                    at[2].floor() as i32,
                ],
                750,
                false,
            ),
        );
        let multiplier = if heavy { 2.0 } else { 1.0 };
        for (&id, e) in mobs.iter_mut() {
            if id == target || !e.mob.alive() {
                continue;
            }
            let d = [
                e.mob.pos[0] - at[0],
                e.mob.pos[1] - at[1],
                e.mob.pos[2] - at[2],
            ];
            let dist = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            if dist > 3.5 || dist < 1e-4 {
                continue;
            }
            let power = (3.5 - dist) * 0.7 * multiplier;
            e.mob.vel[0] += d[0] / dist * power;
            e.mob.vel[1] += 0.7;
            e.mob.vel[2] += d[2] / dist * power;
        }
    }

    /// `LivingEntity.getAttackRangeWith`: компонент предмета или
    /// `AttackRange.defaultFor` (дальность взаимодействия).
    fn attack_range_for(&self, held: Slot) -> chunkwake_data::world::AttackRangeInfo {
        held.and_then(|s| self.survival.items.get(s.item as usize))
            .and_then(|i| i.attack_range)
            .unwrap_or(chunkwake_data::world::AttackRangeInfo::ENTITY)
    }

    /// `AttackRange.isInRange` для рамки цели: расстояние от глаз до ближайшей
    /// точки AABB в пределах `[min − margin, max + margin]`.
    fn in_attack_range(
        &self,
        eye: [f64; 3],
        pos: [f64; 3],
        size: (f64, f64),
        range: chunkwake_data::world::AttackRangeInfo,
        creative: bool,
        mob: bool,
    ) -> bool {
        let min = f64::from(range.effective_min(creative, mob) - range.hitbox_margin);
        let max = f64::from(range.effective_max(creative, mob) + range.hitbox_margin);
        let d2: f64 = (0..3)
            .map(|i| {
                let lo = match i {
                    0 | 2 => pos[i] - size.0 / 2.0,
                    1 => pos[i],
                    _ => unreachable!(),
                };
                let hi = match i {
                    0 | 2 => pos[i] + size.0 / 2.0,
                    1 => pos[i] + size.1,
                    _ => unreachable!(),
                };
                let c = eye[i].clamp(lo, hi);
                (eye[i] - c).powi(2)
            })
            .sum();
        let d = d2.sqrt();
        d >= min.max(0.0) && d <= max
    }

    /// Первый блок на луче (`ClipContext.Block.COLLIDER`).
    fn ray_blocked(&self, eye: [f64; 3], dir: [f64; 3], max: f64) -> Option<f64> {
        let mut d = 0.0;
        while d <= max {
            let c = [
                (eye[0] + dir[0] * d).floor() as i32,
                (eye[1] + dir[1] * d).floor() as i32,
                (eye[2] + dir[2] * d).floor() as i32,
            ];
            if self
                .block(c)
                .is_some_and(|s| !self.shape_at(Some(s), c).is_empty())
            {
                return Some(d);
            }
            d += 0.1;
        }
        None
    }

    /// `LivingEntity.stabAttack` для набора целей: урон `deals_damage`,
    /// отбрасывание `deals_knockback`, звук удара и анимация.
    #[allow(clippy::too_many_arguments)]
    fn stab_targets(
        &self,
        uuid: Uuid,
        eye: [f64; 3],
        yaw: f32,
        slot: usize,
        ids: &[i32],
        damage: f32,
        deals_knockback: bool,
        knockback_level: i32,
    ) -> usize {
        let power = 0.4 + 0.5 * f64::from(knockback_level.max(0));
        let (sin, cos) = f64::from(yaw).to_radians().sin_cos();
        let mut hits = Vec::new();
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            for &id in ids {
                let Some(e) = mobs.get_mut(&id) else { continue };
                if !e.mob.alive() {
                    continue;
                }
                let mut died = false;
                let mut hit = mb::hurt(
                    &mut e.mob,
                    damage,
                    mb::Source::at(eye, Some(uuid.as_u128())),
                    mb::KNOCKBACK,
                )
                .is_some_and(|d| {
                    died = d;
                    true
                });
                if died {
                    e.killer = Some((uuid, slot as i32));
                    e.killer_damage = None;
                }
                if deals_knockback {
                    // `causeExtraKnockback(target, 0.4 + getKnockback)`.
                    mb::knockback(&mut e.mob, power, sin, -cos);
                    hit = true;
                }
                if hit {
                    hits.push((
                        id,
                        died,
                        e.mob.pos,
                        e.mob.sound(if died { "death" } else { "hurt" }),
                        e.mob.volume(),
                        e.mob.is_baby(),
                        sound_source(e.mob.species),
                    ));
                }
            }
        }
        for (id, died, pos, sound, volume, baby, source) in &hits {
            self.hub
                .send_about(*id, play::hurt_animation(self.ids.hurt_animation, *id, yaw));
            self.refresh_mob(*id);
            self.play_sound(None, sound, *source, *pos, *volume, mob_pitch(*baby));
            self.emit_vibration_from(*pos, "minecraft:entity_damage", uuid);
            if *died {
                self.emit_vibration_from(*pos, "minecraft:entity_die", uuid);
                self.hub
                    .send_about(*id, inv::entity_event(self.ids.entity_event, *id, 3));
            }
        }
        hits.len()
    }

    /// `PiercingWeapon.attack`: удар копьём вдоль взгляда по всем целям в
    /// `attack_range`; урон — `ATTACK_DAMAGE` без заряда атаки.
    pub(super) fn piercing_attack(
        &self,
        uuid: Uuid,
        inv: &mut Inventory,
        vitals: &mut Vitals,
        creative: bool,
    ) -> bool {
        let slot = inv.held_slot();
        let Some(stack) = inv.slots[slot] else {
            return false;
        };
        let Some(item) = self.survival.items.get(stack.item as usize) else {
            return false;
        };
        let Some(piercing) = item.piercing else {
            return false;
        };
        let Some((feet, yaw, pitch)) = self.player_at(uuid) else {
            return false;
        };
        let eye = super::eye_of(feet);
        let dir = crate::arrows::aim(f64::from(yaw), f64::from(pitch), 0.0);
        let range = item.attack_range.unwrap_or_default();
        let margin = f64::from(range.hitbox_margin);
        let min = (f64::from(range.effective_min(creative, false)) - margin).max(0.0);
        let max = f64::from(range.effective_max(creative, false)) + margin;
        let blocked = self.ray_blocked(eye, dir, max);
        let mut targets = Vec::new();
        {
            let mobs = self.sim().mobs.lock().unwrap();
            for (&id, e) in mobs.iter() {
                if !e.mob.alive() {
                    continue;
                }
                let size = e.mob.size();
                let Some(t) = ray_aabb(eye, dir, e.mob.pos, size, margin) else {
                    continue;
                };
                if t < min || t > max || blocked.is_some_and(|b| b < t) {
                    continue;
                }
                targets.push((t, id));
            }
        }
        targets.sort_by(|a, b| a.0.total_cmp(&b.0));
        let level = |n: &str| chunkwake_protocol::components::stack_level(stack.extra, n);
        let sharp = level("minecraft:sharpness");
        let bonus = if sharp > 0 {
            0.5 * sharp as f32 + 0.5
        } else {
            0.0
        };
        let ids: Vec<i32> = targets.into_iter().map(|(_, id)| id).collect();
        let hit = self.stab_targets(
            uuid,
            eye,
            yaw,
            slot,
            &ids,
            1.0 + item.attack + bonus,
            piercing.deals_knockback,
            level("minecraft:knockback"),
        );
        if hit > 0
            && !creative
            && let Some(mut worn) = inv.slots[slot]
        {
            for _ in 0..hit {
                if self.wear_one(&mut worn) {
                    inv.slots[slot] = None;
                    break;
                }
            }
            if inv.slots[slot].is_some() {
                inv.slots[slot] = Some(worn);
            }
        }
        if hit > 0
            && let Some(s) = piercing.hit_sound
        {
            self.play_sound(None, s, crate::sounds::PLAYERS, eye, 1.0, 1.0);
        }
        if let Some(s) = piercing.sound {
            self.play_sound(None, s, crate::sounds::PLAYERS, eye, 1.0, 1.0);
        }
        vitals.reset_attack();
        hit > 0
    }

    /// `KineticWeapon.damageEntities`: пока копьё удерживают, цели вдоль
    /// взгляда получают урон `ATTACK_DAMAGE + floor(относительная скорость ×
    /// damage_multiplier)` и отбрасывание/снятие с транспорта по условиям.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn kinetic_strike(
        &self,
        uuid: Uuid,
        entity: i32,
        inv: &mut Inventory,
        ticks_used: i32,
        attacker_speed: f64,
        creative: bool,
        recent: &mut HashMap<i32, Instant>,
    ) -> bool {
        let slot = inv.held_slot();
        let Some(stack) = inv.slots[slot] else {
            return false;
        };
        let Some(item) = self.survival.items.get(stack.item as usize) else {
            return false;
        };
        let Some(kinetic) = item.kinetic else {
            return false;
        };
        if ticks_used < kinetic.delay_ticks {
            return false;
        }
        let ticks = ticks_used - kinetic.delay_ticks;
        let factor = 1.0;
        let Some((feet, yaw, pitch)) = self.player_at(uuid) else {
            return false;
        };
        let eye = super::eye_of(feet);
        let dir = crate::arrows::aim(f64::from(yaw), f64::from(pitch), 0.0);
        let range = item.attack_range.unwrap_or_default();
        let margin = f64::from(range.hitbox_margin);
        let min = (f64::from(range.effective_min(creative, false)) - margin).max(0.0);
        let max = f64::from(range.effective_max(creative, false)) + margin;
        let blocked = self.ray_blocked(eye, dir, max);
        let cooldown = Duration::from_millis((kinetic.contact_cooldown_ticks.max(0) as u64) * 50);
        let base = 1.0 + item.attack;
        let level = |n: &str| chunkwake_protocol::components::stack_level(stack.extra, n);
        let sharp = level("minecraft:sharpness");
        let bonus = if sharp > 0 {
            0.5 * sharp as f32 + 0.5
        } else {
            0.0
        };
        let mut chosen: Vec<(i32, f32, bool, bool)> = Vec::new();
        {
            let mobs = self.sim().mobs.lock().unwrap();
            for (&id, e) in mobs.iter() {
                if !e.mob.alive() {
                    continue;
                }
                let size = e.mob.size();
                let Some(t) = ray_aabb(eye, dir, e.mob.pos, size, margin) else {
                    continue;
                };
                if t < min || t > max || blocked.is_some_and(|b| b < t) {
                    continue;
                }
                if recent.get(&id).is_some_and(|at| at.elapsed() < cooldown) {
                    continue;
                }
                // `rememberStabbedEntity` — до проверки условий.
                recent.insert(id, Instant::now());
                let target_speed = (0..3).map(|i| dir[i] * e.mob.vel[i] * 20.0).sum::<f64>();
                let relative = (attacker_speed - target_speed).max(0.0);
                let knockback = kinetic
                    .knockback
                    .is_some_and(|c| c.test(ticks, attacker_speed, relative, factor));
                let damage = kinetic
                    .damage
                    .is_some_and(|c| c.test(ticks, attacker_speed, relative, factor));
                if !knockback && !damage {
                    continue;
                }
                let amount =
                    f64::from(base) + (relative * f64::from(kinetic.damage_multiplier)).floor();
                chosen.push((id, (amount as f32) + bonus, damage, knockback));
            }
        }
        if chosen.is_empty() {
            return false;
        }
        let (sin, cos) = f64::from(yaw).to_radians().sin_cos();
        let power = 0.4 + 0.5 * f64::from(level("minecraft:knockback").max(0));
        let mut hits = Vec::new();
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            for (id, damage, deals_damage, deals_knockback) in chosen {
                let Some(e) = mobs.get_mut(&id) else { continue };
                if !e.mob.alive() {
                    continue;
                }
                let mut died = false;
                let mut hit = false;
                if deals_damage
                    && let Some(d) = mb::hurt(
                        &mut e.mob,
                        damage,
                        mb::Source::at(eye, Some(uuid.as_u128())),
                        mb::KNOCKBACK,
                    )
                {
                    died = d;
                    hit = true;
                    if died {
                        e.killer = Some((uuid, slot as i32));
                        e.killer_damage = None;
                    }
                }
                if deals_knockback {
                    mb::knockback(&mut e.mob, power, sin, -cos);
                    hit = true;
                }
                if hit {
                    hits.push((
                        id,
                        died,
                        e.mob.pos,
                        e.mob.sound(if died { "death" } else { "hurt" }),
                        e.mob.volume(),
                        e.mob.is_baby(),
                        sound_source(e.mob.species),
                    ));
                }
            }
        }
        for (id, died, pos, sound, volume, baby, source) in &hits {
            self.hub
                .send_about(*id, play::hurt_animation(self.ids.hurt_animation, *id, yaw));
            self.refresh_mob(*id);
            self.play_sound(None, sound, *source, *pos, *volume, mob_pitch(*baby));
            self.emit_vibration_from(*pos, "minecraft:entity_damage", uuid);
            if *died {
                self.emit_vibration_from(*pos, "minecraft:entity_die", uuid);
                self.hub
                    .send_about(*id, inv::entity_event(self.ids.entity_event, *id, 3));
            }
        }
        if !hits.is_empty() {
            if !creative && let Some(mut worn) = inv.slots[slot] {
                for _ in 0..hits.len() {
                    if self.wear_one(&mut worn) {
                        inv.slots[slot] = None;
                        break;
                    }
                }
                if inv.slots[slot].is_some() {
                    inv.slots[slot] = Some(worn);
                }
            }
            self.hub
                .send_about(entity, play::animate(self.ids.animate, entity, 2));
            if let Some(s) = kinetic.hit_sound {
                // `makeLocalHitSound`: звук только атакующему.
                self.player_sound(uuid, s, 1.0, 1.0);
            }
        }
        !hits.is_empty()
    }

    /// Игрок по ID сущности (для PvP): UUID, позиция, «на земле», режим.
    fn player_entity(&self, id: i32) -> Option<(Uuid, [f64; 3], bool, i32)> {
        self.hub
            .players
            .lock()
            .unwrap()
            .iter()
            .find(|(_, p)| p.entity_id == id)
            .map(|(uuid, p)| (*uuid, p.pos, p.on_ground, p.entry.game_mode))
    }

    /// `Player.attack` по другому игроку: тот же расчёт урона, что по мобу,
    /// но получатель — сессия защищающегося (`Control::Hurt`).
    pub(super) fn attack_player(
        &self,
        uuid: Uuid,
        target: i32,
        inv: &mut Inventory,
        vitals: &mut Vitals,
        hit: MeleeHit,
        creative: bool,
    ) -> Option<usize> {
        let (target_uuid, target_pos, target_ground, mode) = self.player_entity(target)?;
        if target_uuid == uuid || matches!(mode, 1 | 3) {
            return None;
        }
        // `Player.skipAttackInteraction` → `canHarmPlayer`: союзника без
        // friendly fire не бьём; заряд и прочность при этом не тратятся.
        let (attacker_name, target_name) = {
            let players = self.hub.players.lock().unwrap();
            (
                players.get(&uuid)?.entry.name.clone(),
                players.get(&target_uuid)?.entry.name.clone(),
            )
        };
        if !self.can_harm_player(&attacker_name, &target_name) {
            return None;
        }
        let (pos, yaw, _) = self.player_at(uuid)?;
        let on_ground = self
            .hub
            .players
            .lock()
            .unwrap()
            .get(&uuid)
            .is_some_and(|p| p.on_ground);
        let slot = inv.held_slot();
        let held = inv.slots[slot];
        let item = held.and_then(|s| self.survival.items.get(s.item as usize));
        if !self.in_attack_range(
            super::eye_of(pos),
            target_pos,
            (0.6, 1.8),
            self.attack_range_for(held),
            creative,
            false,
        ) {
            return None;
        }
        let level = |n: &str| {
            held.map_or(0, |s| {
                chunkwake_protocol::components::stack_level(s.extra, n)
            })
        };
        let base = 1.0 + item.map_or(0.0, |i| i.attack);
        let sharp = level("minecraft:sharpness");
        let bonus = if sharp > 0 {
            0.5 * sharp as f32 + 0.5
        } else {
            0.0
        };
        let full = hit.scale > 0.9;
        let sprint_knock = vitals.sprinting && full;
        let sword = held.is_some_and(|s| {
            self.survival
                .item_tags
                .get("minecraft:swords")
                .is_some_and(|set| set.contains(self.item_name(s.item)))
        });
        let sweep = full && !hit.crit && !sprint_knock && on_ground && sword;
        let sweeping = level("minecraft:sweeping_edge");
        let mut damage = Self::melee_damage(base, bonus, hit.scale, hit.crit);
        let fall = vitals.fall_distance() as f32;
        let smash = held.is_some_and(|s| self.item_name(s.item) == "minecraft:mace")
            && fall > 1.5
            && !hit.gliding;
        if smash {
            damage += Self::mace_smash_damage(fall, level("minecraft:density"))
                * if hit.crit { 1.5 } else { 1.0 };
        }
        let full = hit.scale > 0.9;
        let sprint_knock = vitals.sprinting && full;
        let power = 0.4
            + 0.5 * f64::from(level("minecraft:knockback"))
            + if sprint_knock { 0.5 } else { 0.0 };
        let name = self
            .hub
            .players
            .lock()
            .unwrap()
            .get(&uuid)
            .map_or("Player".to_owned(), |p| p.entry.name.clone());
        let disable = item
            .and_then(|i| i.weapon)
            .map_or(0.0, |w| w.disable_blocking_for_seconds);
        if !self.push_control(
            target_uuid,
            Control::Hurt(
                damage,
                Cause::Player(survival::intern_name(&name)),
                Some(pos),
                disable,
                level("minecraft:breach"),
            ),
        ) {
            return None;
        }
        if let Some(l) = self.live.lock().unwrap().get_mut(&target_uuid) {
            l.last_hurt_by = Some(uuid.as_u128());
            l.last_hurt_by_at = self.game_time.load(Ordering::Relaxed);
        }
        // `causeExtraKnockback`: толчок от атакующего (20 тиков/с клиент).
        let (dx, dz) = (target_pos[0] - pos[0], target_pos[2] - pos[2]);
        let len = (dx * dx + dz * dz).sqrt();
        if len > 1e-6 {
            let vel = [
                -dx / len * power,
                if target_ground { 0.4 } else { 0.0 },
                -dz / len * power,
            ];
            self.hub.send(
                None,
                play::set_entity_motion(self.ids.set_entity_motion, target, vel),
            );
        }
        if sweep {
            self.play_sound(
                None,
                "minecraft:entity.player.attack.sweep",
                crate::sounds::PLAYERS,
                pos,
                1.0,
                1.0,
            );
            self.sweep_attack(
                uuid,
                target_pos,
                (0.6, 1.8),
                pos,
                yaw,
                SweepHit {
                    scale: hit.scale,
                    slot,
                    item_damage: base,
                    sharpness: bonus,
                    sweeping,
                    breach: level("minecraft:breach"),
                },
                None,
                Some(target_uuid),
            );
        }
        if smash {
            vitals.reset_fall(pos);
        }
        if creative {
            return None;
        }
        let mut worn = held?;
        let wear = item
            .and_then(|i| i.weapon)
            .map_or(1, |w| w.item_damage_per_attack.max(1));
        for _ in 0..wear {
            if self.wear_one(&mut worn) {
                inv.slots[slot] = None;
                return Some(slot);
            }
        }
        inv.slots[slot] = Some(worn);
        Some(slot)
    }

    pub(super) async fn attack_mob(
        &self,
        uuid: Uuid,
        target: i32,
        inv: &mut Inventory,
        creative: bool,
        vitals: &mut Vitals,
        hit: MeleeHit,
    ) -> Option<usize> {
        let scale = hit.scale;
        let crit = hit.crit;
        let (pos, yaw, on_ground) = {
            let players = self.hub.players.lock().unwrap();
            let p = players.get(&uuid)?;
            (p.pos, p.yaw, p.on_ground)
        };
        let slot = inv.held_slot();
        let held = inv.slots[slot];
        let item = held.and_then(|s| self.survival.items.get(s.item as usize));
        let level = |n: &str| {
            held.map_or(0, |s| {
                chunkwake_protocol::components::stack_level(s.extra, n)
            })
        };
        let base = 1.0 + item.map_or(0.0, |i| i.attack);
        let sharp = level("minecraft:sharpness");
        let bonus = if sharp > 0 {
            0.5 * sharp as f32 + 0.5
        } else {
            0.0
        };
        let mut damage = Self::melee_damage(base, bonus, scale, crit);
        // `MaceItem`: бонус за падение не масштабируется зарядом, но крит
        // умножает его вместе с базовым уроном.
        let mace = held.is_some_and(|s| self.item_name(s.item) == "minecraft:mace");
        let fall = vitals.fall_distance() as f32;
        let smash = mace && fall > 1.5 && !hit.gliding;
        if smash {
            let density = level("minecraft:density");
            let bonus = Self::mace_smash_damage(fall, density);
            damage += bonus * if crit { 1.5 } else { 1.0 };
        }
        let full = scale > 0.9;
        let sprinting = vitals.sprinting;
        let sprint_knock = sprinting && full;
        let sword = held.is_some_and(|s| {
            self.survival
                .item_tags
                .get("minecraft:swords")
                .is_some_and(|set| set.contains(self.item_name(s.item)))
        });
        let sweep = full && !crit && !sprint_knock && on_ground && sword;
        let sweeping = level("minecraft:sweeping_edge");
        // `Villager` хранится отдельно от `mobs`: ближний бой, репутация и
        // смерть — через `hurt_villager`.
        let villager_pos = self
            .sim()
            .villagers
            .lock()
            .unwrap()
            .get(&target)
            .map(|v| v.pos);
        if let Some(vpos) = villager_pos {
            if damage <= 0.0
                || !self.in_attack_range(
                    super::eye_of(pos),
                    vpos,
                    (0.6, 1.95),
                    self.attack_range_for(held),
                    creative,
                    false,
                )
            {
                return None;
            }
            vitals.reset_attack();
            self.hurt_villager(target, damage, Some(uuid));
            self.advancement_player_hurt_entity(
                uuid,
                "minecraft:villager",
                "minecraft:player",
                "minecraft:player_attack",
            );
            if !creative && let Some(mut worn) = held {
                let wear = item
                    .and_then(|i| i.weapon)
                    .map_or(1, |w| w.item_damage_per_attack.max(1));
                for _ in 0..wear {
                    if self.wear_one(&mut worn) {
                        inv.slots[slot] = None;
                        return Some(slot);
                    }
                }
                inv.slots[slot] = Some(worn);
            }
            return Some(slot);
        }
        let species = self.sim().mobs.lock().unwrap().get(&target)?.mob.species;
        let (target_box_pos, target_box_size) = {
            let mobs = self.sim().mobs.lock().unwrap();
            let e = mobs.get(&target)?;
            // `AttackRange.isInRange`: дальность предмета в руке (у копья —
            // 4.5, у обычного удара — 3.0), а не прежние 6 блоков.
            if !self.in_attack_range(
                super::eye_of(pos),
                e.mob.pos,
                e.mob.size(),
                self.attack_range_for(held),
                creative,
                false,
            ) {
                return None;
            }
            (e.mob.pos, e.mob.size())
        };
        // `Player.onAttack`: заряд сбрасывается до расчёта урона.
        vitals.reset_attack();
        match self
            .plugin_event(Event::MobDamage, uuid, || {
                format!("{target} {} {damage} {}", species.short(), u8::from(crit))
            })
            .await
            .as_deref()
            .map(str::trim)
        {
            Some("c") => return None,
            Some(r) if r.starts_with("d ") => damage = r[2..].parse().unwrap_or(damage),
            _ => {}
        }
        if damage <= 0.0 {
            return None;
        }
        // `LivingEntity.getKnockback` = (атрибут + чары) / 2; база 0.4 уже
        // применяется в `hurt`, это — добавка `causeExtraKnockback`.
        let extra =
            0.25 * level("minecraft:knockback") as f64 + if sprint_knock { 0.5 } else { 0.0 };
        let (result, mpos, species, baby, sound, target_ground, dealt) = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let e = mobs.get_mut(&target)?;
            let health_before = e.mob.health;
            // Обидчика монстр берёт целью сам (`HurtByTargetGoal`), творческого — нет.
            let r = mb::hurt(
                &mut e.mob,
                damage,
                mb::Source::at(pos, Some(uuid.as_u128())),
                mb::KNOCKBACK,
            );
            if r.is_some() && extra > 0.0 {
                let dx = pos[0] - e.mob.pos[0];
                let dz = pos[2] - e.mob.pos[2];
                mb::knockback(&mut e.mob, extra, dx, dz);
            }
            if r == Some(true) {
                e.killer = Some((uuid, slot as i32));
            }
            let died = r == Some(true);
            let sound = (
                e.mob.sound(if died { "death" } else { "hurt" }),
                e.mob.volume(),
            );
            (
                r,
                e.mob.pos,
                e.mob.species,
                e.mob.is_baby(),
                sound,
                e.mob.on_ground,
                (health_before - e.mob.health).max(0.0),
            )
        };
        // `hurt` вернул None — урон не прошёл, триггер не шлём.
        let died = result?;
        self.advancement_player_hurt_entity(
            uuid,
            species.name(),
            "minecraft:player",
            "minecraft:player_attack",
        );
        if dealt > 0.0 {
            self.award_stat(
                uuid,
                "minecraft:custom",
                "minecraft:damage_dealt",
                (dealt * 10.0).round() as i32,
            );
        }
        if smash {
            self.mace_smash(target, pos, fall, target_ground);
            vitals.reset_fall(pos);
        }
        self.emit_vibration_from(mpos, "minecraft:entity_damage", uuid);
        if died {
            self.emit_vibration_from(mpos, "minecraft:entity_die", uuid);
        }
        self.hub.send_about(
            target,
            play::hurt_animation(self.ids.hurt_animation, target, yaw),
        );
        let packets = {
            let mobs = self.sim().mobs.lock().unwrap();
            mobs.get(&target).map(|e| self.mob_packets(target, &e.mob))
        };
        if let Some(data) = packets.and_then(|p| p.into_iter().nth(2)) {
            self.hub.send_about(target, data);
        }
        self.play_sound(
            None,
            &sound.0,
            sound_source(species),
            mpos,
            sound.1,
            mob_pitch(baby),
        );
        if sprint_knock {
            self.play_sound(
                None,
                "minecraft:entity.player.attack.knockback",
                crate::sounds::PLAYERS,
                pos,
                1.0,
                1.0,
            );
        }
        if crit {
            self.play_sound(
                None,
                "minecraft:entity.player.attack.crit",
                crate::sounds::PLAYERS,
                pos,
                1.0,
                1.0,
            );
            self.hub
                .send_about(target, play::animate(self.ids.animate, target, 1));
        } else if !sweep {
            self.play_sound(
                None,
                if full {
                    "minecraft:entity.player.attack.strong"
                } else {
                    "minecraft:entity.player.attack.weak"
                },
                crate::sounds::PLAYERS,
                pos,
                1.0,
                1.0,
            );
        } else {
            self.play_sound(
                None,
                "minecraft:entity.player.attack.sweep",
                crate::sounds::PLAYERS,
                pos,
                1.0,
                1.0,
            );
            self.sweep_attack(
                uuid,
                target_box_pos,
                target_box_size,
                pos,
                yaw,
                SweepHit {
                    scale,
                    slot,
                    item_damage: base,
                    sharpness: bonus,
                    sweeping,
                    breach: level("minecraft:breach"),
                },
                Some(target),
                None,
            );
        }
        // `EnchantmentHelper` бонус (Острота и т.п.) — «магический крит».
        if bonus > 0.0 {
            self.hub
                .send_about(target, play::animate(self.ids.animate, target, 2));
        }
        if died {
            self.hub
                .send_about(target, inv::entity_event(self.ids.entity_event, target, 3));
        }
        if creative {
            return None;
        }
        let mut s = inv.slots[slot]?;
        // `Weapon.itemDamagePerAttack`: у топора 2 за удар.
        let wear = item
            .and_then(|i| i.weapon)
            .map_or(1, |w| w.item_damage_per_attack.max(1));
        for _ in 0..wear {
            if self.wear_one(&mut s) {
                inv.slots[slot] = None;
                break;
            }
        }
        if inv.slots[slot].is_some() {
            inv.slots[slot] = Some(s);
        }
        Some(slot)
    }

    /// Применить один эффект зелья к мобу (`AreaEffectCloud`): `None` —
    /// не instant, добавляет `active_effects`; иначе лечит/ранит.
    pub(super) fn mob_potion_effect(
        &self,
        id: i32,
        effect: survival::Effect,
        instant: survival::Instant,
        strength: f64,
    ) -> bool {
        let mut hit = None;
        let mut healed = false;
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let Some(entry) = mobs.get_mut(&id) else {
                return false;
            };
            if !entry.mob.alive() {
                return false;
            }
            let undead = entry.mob.species.is_undead();
            let amount = |base: f32| crate::potions::splash_instant_amount(base, strength);
            let hurt = |entry: &mut MobEntry, amount: f32| {
                mb::hurt(&mut entry.mob, amount, mb::Source::default(), 0.0)
            };
            let mut died_now = None;
            match instant {
                survival::Instant::Heal(base) => {
                    if undead {
                        died_now = hurt(entry, amount(base));
                    } else {
                        entry.mob.health =
                            (entry.mob.health + amount(base)).min(entry.mob.max_health());
                        healed = true;
                    }
                }
                survival::Instant::Harm(base) => {
                    if undead {
                        entry.mob.health =
                            (entry.mob.health + amount(base)).min(entry.mob.max_health());
                        healed = true;
                    } else {
                        died_now = hurt(entry, amount(base));
                    }
                }
                survival::Instant::Eat(..) => return false,
                survival::Instant::None => {
                    entry.mob.add_effect(effect);
                    return true;
                }
            }
            if let Some(died) = died_now {
                hit = Some((died, entry.mob.sound(if died { "death" } else { "hurt" })));
            }
        }
        if healed {
            // `LivingEntity.setHealth` синхронизирует `DATA_HEALTH_ID`.
            self.refresh_mob(id);
        }
        if let Some((died, sound)) = hit {
            let mobs = self.sim().mobs.lock().unwrap();
            if let Some(entry) = mobs.get(&id) {
                let pos = entry.mob.pos;
                let volume = entry.mob.volume();
                let baby = entry.mob.is_baby();
                let species = entry.mob.species;
                drop(mobs);
                self.play_sound(
                    None,
                    &sound,
                    sound_source(species),
                    pos,
                    volume,
                    mob_pitch(baby),
                );
                self.hub
                    .send_about(id, play::hurt_animation(self.ids.hurt_animation, id, 0.0));
                self.refresh_mob(id);
                self.emit_vibration(pos, "minecraft:entity_damage");
                if died {
                    self.emit_vibration(pos, "minecraft:entity_die");
                    self.hub
                        .send_about(id, inv::entity_event(self.ids.entity_event, id, 3));
                }
            }
        }
        true
    }

    /// `ThrownSplashPotion.onHitAsPotion` для мобов: те же эффекты и
    /// масштаб по расстоянию, но в `Mob.effects`.
    pub(super) fn splash_mobs(&self, effects: &[survival::Effect], pos: [f64; 3]) {
        let instant: Vec<(survival::Effect, survival::Instant)> = effects
            .iter()
            .map(|e| {
                (
                    *e,
                    survival::instant_effect(
                        self.effect_name(e.id).unwrap_or_default(),
                        e.amplifier,
                    ),
                )
            })
            .collect();
        let mut hits = Vec::new();
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            for (&id, entry) in mobs.iter_mut() {
                if !entry.mob.alive() {
                    continue;
                }
                let p = entry.mob.pos;
                let (_, height) = entry.mob.size();
                let distance = ((p[0] - pos[0]).powi(2)
                    + (p[1] + height * 0.5 - pos[1]).powi(2)
                    + (p[2] - pos[2]).powi(2))
                .sqrt();
                if distance > 4.0 {
                    continue;
                }
                let strength = crate::potions::splash_strength(distance, false);
                let undead = entry.mob.species.is_undead();
                for (effect, instant) in &instant {
                    let hurt = |entry: &mut MobEntry, amount: f32| {
                        mb::hurt(&mut entry.mob, amount, mb::Source::default(), 0.0)
                    };
                    match *instant {
                        survival::Instant::Heal(amount) => {
                            let amount = crate::potions::splash_instant_amount(amount, strength);
                            if undead {
                                if let Some(died) = hurt(entry, amount) {
                                    hits.push((
                                        id,
                                        (
                                            entry.mob.sound(if died { "death" } else { "hurt" }),
                                            entry.mob.pos,
                                            entry.mob.volume(),
                                            entry.mob.is_baby(),
                                            sound_source(entry.mob.species),
                                        ),
                                        died,
                                    ));
                                }
                            } else {
                                entry.mob.health =
                                    (entry.mob.health + amount).min(entry.mob.max_health());
                            }
                            continue;
                        }
                        survival::Instant::Harm(amount) => {
                            let amount = crate::potions::splash_instant_amount(amount, strength);
                            if undead {
                                entry.mob.health =
                                    (entry.mob.health + amount).min(entry.mob.max_health());
                            } else if let Some(died) = hurt(entry, amount) {
                                hits.push((
                                    id,
                                    (
                                        entry.mob.sound(if died { "death" } else { "hurt" }),
                                        entry.mob.pos,
                                        entry.mob.volume(),
                                        entry.mob.is_baby(),
                                        sound_source(entry.mob.species),
                                    ),
                                    died,
                                ));
                            }
                            continue;
                        }
                        survival::Instant::None => {}
                        survival::Instant::Eat(..) => continue,
                    }
                    let mut effect = *effect;
                    if effect.duration > 1 {
                        effect.duration = (effect.duration as f64 * strength).round() as i32;
                    }
                    if effect.duration < 20 {
                        continue;
                    }
                    entry.mob.add_effect(effect);
                }
            }
        }
        for (id, (name, p, volume, baby, source), died) in hits {
            self.hub
                .send_about(id, play::hurt_animation(self.ids.hurt_animation, id, 0.0));
            self.refresh_mob(id);
            self.play_sound(None, &name, source, p, volume, mob_pitch(baby));
            self.emit_vibration(p, "minecraft:entity_damage");
            if died {
                self.emit_vibration(p, "minecraft:entity_die");
                self.hub
                    .send_about(id, inv::entity_event(self.ids.entity_event, id, 3));
            }
        }
    }

    /// `Player.doSweepAttack`: `1 + sweeping_damage_ratio × урон` всем живым
    /// вокруг цели, кроме самой цели и союзников. Бьёт и мобов, и игроков.
    #[allow(clippy::too_many_arguments)]
    fn sweep_attack(
        &self,
        uuid: Uuid,
        target_pos: [f64; 3],
        target_size: (f64, f64),
        pos: [f64; 3],
        yaw: f32,
        sweep: SweepHit,
        exclude_mob: Option<i32>,
        exclude_player: Option<Uuid>,
    ) {
        let amount = Self::sweep_damage(
            sweep.item_damage,
            sweep.sharpness,
            sweep.sweeping,
            sweep.scale,
        );
        let slot = sweep.slot;
        let Some(name) = self
            .hub
            .players
            .lock()
            .unwrap()
            .get(&uuid)
            .map(|p| p.entry.name.clone())
        else {
            return;
        };
        let cause = Cause::Player(survival::intern_name(&name));
        let mut hits = Vec::new();
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            for (&id, e) in mobs.iter_mut() {
                if Some(id) == exclude_mob || !e.mob.alive() {
                    continue;
                }
                let p = e.mob.pos;
                let size = e.mob.size();
                // AABB цели, раздутый на (1.0, 0.25, 1.0).
                if (p[0] - target_pos[0]).abs() > target_size.0 / 2.0 + 1.0 + size.0 / 2.0
                    || (p[2] - target_pos[2]).abs() > target_size.0 / 2.0 + 1.0 + size.0 / 2.0
                    || p[1] > target_pos[1] + target_size.1 + 0.25
                    || p[1] + size.1 < target_pos[1] - 0.25
                {
                    continue;
                }
                let d2: f64 = (0..3).map(|i| (p[i] - pos[i]).powi(2)).sum();
                if d2 >= 9.0 {
                    continue;
                }
                // `LivingEntity.hurtServer` вместе с `knockback(0.4)`.
                let r = mb::hurt(
                    &mut e.mob,
                    amount,
                    mb::Source::at(pos, Some(uuid.as_u128())),
                    mb::KNOCKBACK,
                );
                if let Some(died) = r {
                    if died {
                        e.killer = Some((uuid, slot as i32));
                        e.killer_damage = None;
                    }
                    hits.push((
                        id,
                        (
                            e.mob.sound(if died { "death" } else { "hurt" }),
                            p,
                            e.mob.volume(),
                            e.mob.is_baby(),
                            sound_source(e.mob.species),
                        ),
                        died,
                    ));
                }
            }
        }
        for (id, (name, p, volume, baby, source), died) in hits {
            self.hub
                .send_about(id, play::hurt_animation(self.ids.hurt_animation, id, yaw));
            self.refresh_mob(id);
            self.play_sound(None, &name, source, p, volume, mob_pitch(baby));
            self.emit_vibration_from(p, "minecraft:entity_damage", uuid);
            if died {
                self.emit_vibration_from(p, "minecraft:entity_die", uuid);
            }
        }
        // Игроки в той же области: урон считается в их сессии.
        let mut hits = Vec::new();
        {
            let players = self.hub.players.lock().unwrap();
            for (&other, p) in players.iter() {
                if Some(other) == exclude_player
                    || other == uuid
                    || matches!(p.entry.game_mode, 1 | 3)
                {
                    continue;
                }
                // `Player.attack`: разящий удар не задевает союзников.
                if self.allied(&name, &p.entry.name) {
                    continue;
                }
                let at = p.pos;
                let (width, height) = (0.6, 1.8);
                if (at[0] - target_pos[0]).abs() > target_size.0 / 2.0 + 1.0 + width / 2.0
                    || (at[2] - target_pos[2]).abs() > target_size.0 / 2.0 + 1.0 + width / 2.0
                    || at[1] > target_pos[1] + target_size.1 + 0.25
                    || at[1] + height < target_pos[1] - 0.25
                {
                    continue;
                }
                let d2: f64 = (0..3).map(|i| (at[i] - pos[i]).powi(2)).sum();
                if d2 >= 9.0 {
                    continue;
                }
                hits.push((p.entity_id, other, at, p.on_ground));
            }
        }
        for (id, other, at, on_ground) in hits {
            if !self.push_control(
                other,
                Control::Hurt(amount, cause, Some(pos), 0.0, sweep.breach),
            ) {
                continue;
            }
            let (dx, dz) = (at[0] - pos[0], at[2] - pos[2]);
            let len = (dx * dx + dz * dz).sqrt();
            if len > 1e-6 {
                let vel = [
                    -dx / len * 0.4,
                    if on_ground { 0.4 } else { 0.0 },
                    -dz / len * 0.4,
                ];
                self.hub.send(
                    None,
                    play::set_entity_motion(self.ids.set_entity_motion, id, vel),
                );
            }
            self.hub
                .send_about(id, play::hurt_animation(self.ids.hurt_animation, id, yaw));
            self.emit_vibration_from(at, "minecraft:entity_damage", uuid);
        }
        // Частицы `sweep_attack` перед игроком.
        if let Some(&particle) = self
            .particle_types
            .lock()
            .unwrap()
            .get("minecraft:sweep_attack")
        {
            let a = f64::from(yaw).to_radians();
            let at = [pos[0] - a.sin(), pos[1] + 0.5, pos[2] + a.cos()];
            self.hub.send(
                None,
                play::level_particles(
                    self.ids.level_particles,
                    particle,
                    false,
                    at,
                    [-(a.sin() as f32), 0.0, a.cos() as f32],
                    0.0,
                    0,
                ),
            );
        }
    }

    /// Яйцо призыва `<вид>_spawn_egg` по клику на блок: моб на грани `face`.
    pub(super) fn use_spawn_egg(&self, item: &str, block: [i32; 3], face: i32, yaw: f32) -> bool {
        let Some(species) = item
            .strip_prefix("minecraft:")
            .and_then(|n| n.strip_suffix("_spawn_egg"))
            .and_then(Species::from_name)
        else {
            return false;
        };
        let d = play::direction_offset(face).unwrap_or([0, 1, 0]);
        let at = [block[0] + d[0], block[1] + d[1], block[2] + d[2]];
        let pos = [at[0] as f64 + 0.5, at[1] as f64, at[2] as f64 + 0.5];
        self.spawn_mob(species, pos, yaw + 180.0, false, Some("SPAWNER_EGG"));
        true
    }
}

/// Пересечение луча с AABB сущности (`ProjectileUtil.getEntityHitResult`);
/// возвращает расстояние до входа в рамку.
fn ray_aabb(
    eye: [f64; 3],
    dir: [f64; 3],
    pos: [f64; 3],
    size: (f64, f64),
    margin: f64,
) -> Option<f64> {
    let min = [
        pos[0] - size.0 / 2.0 - margin,
        pos[1] - margin,
        pos[2] - size.0 / 2.0 - margin,
    ];
    let max = [
        pos[0] + size.0 / 2.0 + margin,
        pos[1] + size.1 + margin,
        pos[2] + size.0 / 2.0 + margin,
    ];
    let mut near = 0.0f64;
    let mut far = f64::INFINITY;
    for i in 0..3 {
        if dir[i].abs() < 1e-9 {
            if eye[i] < min[i] || eye[i] > max[i] {
                return None;
            }
            continue;
        }
        let inv = 1.0 / dir[i];
        let mut t1 = (min[i] - eye[i]) * inv;
        let mut t2 = (max[i] - eye[i]) * inv;
        if t1 > t2 {
            std::mem::swap(&mut t1, &mut t2);
        }
        near = near.max(t1);
        far = far.min(t2);
        if near > far {
            return None;
        }
    }
    (far >= 0.0).then_some(near.max(0.0))
}

/// Категория звуков моба (`Mob.getSoundSource`): монстры — `HOSTILE`.
fn sound_source(species: Species) -> i32 {
    if species.is_monster() {
        crate::sounds::HOSTILE
    } else {
        crate::sounds::NEUTRAL
    }
}

/// Звук моба: детёныш выше на 0.5 (`LivingEntity.getVoicePitch`).
fn mob_pitch(baby: bool) -> f32 {
    let r = (rand::random::<f32>() - rand::random::<f32>()) * 0.2;
    if baby { r + 1.5 } else { r + 1.0 }
}

pub(super) const SHEEP_COLORS: [&str; 16] = [
    "white",
    "orange",
    "magenta",
    "light_blue",
    "yellow",
    "lime",
    "pink",
    "gray",
    "light_gray",
    "cyan",
    "purple",
    "blue",
    "brown",
    "green",
    "red",
    "black",
];

/// `Sheep.getRandomSheepColor`: белая 81.836%, серые/чёрная по 5%, коричневая 3%, розовая 0.164%.
/// Текст из компонента `minecraft:custom_name` (строка или `{"text": …}`).
fn tag_name(json: &str) -> Option<String> {
    match serde_json::from_str::<serde_json::Value>(json).ok()? {
        serde_json::Value::String(s) => Some(s),
        serde_json::Value::Object(o) => o
            .get("text")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned),
        _ => None,
    }
}

fn sheep_color(r: f64) -> u8 {
    let r = r * 100.0;
    if r < 5.0 {
        15
    } else if r < 10.0 {
        7
    } else if r < 15.0 {
        8
    } else if r < 18.0 {
        12
    } else if r < 18.164 {
        6
    } else {
        0
    }
}

/// `Animal.getSpeedUpSecondsWhenFeeding`: еда ускоряет рост детёныша на 10 %.
fn feed_baby(age: i32) -> i32 {
    let secs = (-age / 20) as f32 * 0.1;
    (age + secs as i32 * 20).min(0)
}

/// Чем закончилось взаимодействие с мобом.
pub(super) enum MobUse {
    /// Изменились слоты инвентаря игрока.
    Slots(Vec<usize>),
    /// Открыть окно верхового животного (`openHorseInventory`).
    Mount,
    /// Сесть верхом (`startRiding`).
    Ride,
}

impl PlayPlan {
    /// Правый клик по мобу (`Mob.interact` → `Animal.mobInteract`): еда, ножницы, ведро.
    /// Возвращает слоты, которые надо переслать; `None` — клик ни на что не повлиял.
    /// `Cat.isFood`: тег `minecraft:cat_food` (сырая/готовая рыба).
    fn cat_food(&self, name: &str) -> bool {
        self.survival
            .item_tags
            .get("minecraft:cat_food")
            .is_some_and(|tag| tag.contains(name))
            || matches!(name, "minecraft:cod" | "minecraft:salmon")
    }

    /// `ItemTags.CAT_COLLAR_DYES`: краситель ошейника кошки.
    fn cat_collar_dye(&self, name: &str) -> bool {
        self.survival
            .item_tags
            .get("minecraft:cat_collar_dyes")
            .is_some_and(|tag| tag.contains(name))
    }

    /// `ItemTags.WOLF_COLLAR_DYES`: краситель ошейника волка.
    fn wolf_collar_dye(&self, name: &str) -> bool {
        self.survival
            .item_tags
            .get("minecraft:wolf_collar_dyes")
            .is_some_and(|tag| tag.contains(name))
    }

    /// `SuspiciousEffectHolder`: цветок → эффект подозрительного супа.
    fn suspicious_stew_effect(&self, item: &str) -> Option<(i32, i32)> {
        let (effect, duration) = match item {
            "minecraft:poppy" | "minecraft:torchflower" => ("minecraft:night_vision", 100),
            "minecraft:dandelion" | "minecraft:blue_orchid" => ("minecraft:saturation", 7),
            "minecraft:allium" => ("minecraft:fire_resistance", 80),
            "minecraft:azure_bluet" | "minecraft:closed_eyeblossom" => ("minecraft:blindness", 160),
            "minecraft:red_tulip"
            | "minecraft:orange_tulip"
            | "minecraft:white_tulip"
            | "minecraft:pink_tulip" => ("minecraft:weakness", 140),
            "minecraft:oxeye_daisy" => ("minecraft:regeneration", 160),
            "minecraft:cornflower" => ("minecraft:jump_boost", 120),
            "minecraft:lily_of_the_valley" => ("minecraft:poison", 240),
            "minecraft:wither_rose" => ("minecraft:wither", 160),
            "minecraft:open_eyeblossom" => ("minecraft:night_vision", 100),
            _ => return None,
        };
        Some((*self.survival.effects.get(effect)?, duration))
    }

    pub(super) async fn interact_mob(
        &self,
        uuid: Uuid,
        target: i32,
        hand: i32,
        inv: &mut Inventory,
        creative: bool,
        sneaking: bool,
    ) -> Option<MobUse> {
        let slot = Self::hand_index(inv, hand)?;
        let species = self.sim().mobs.lock().unwrap().get(&target)?.mob.species;
        let hand_name = if hand == 1 { "OFF_HAND" } else { "HAND" };
        if self
            .cancelled(Event::InteractEntity, uuid, || {
                format!("{target} {} {hand_name}", species.short())
            })
            .await
        {
            return None;
        }
        // `mobs` не должен оставаться под замком на время рассылки вибрации:
        // `dispatch_vibration` сам берёт `mobs` (поиск слушателей-стражей).
        let target_pos = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let m = &mut mobs.get_mut(&target)?.mob;
            if m.species.is_nautilus() || m.species == Species::CamelHusk {
                m.persistent = true;
            }
            m.pos
        };
        self.emit_vibration_from(target_pos, "minecraft:entity_interact", uuid);
        // `AbstractHorse.openCustomInventoryScreen`: инвентарь открывается
        // на Shift+ПКМ ещё до обработки предмета в руке.
        {
            let mobs = self.sim().mobs.lock().unwrap();
            let m = &mobs.get(&target)?.mob;
            if m.alive()
                && matches!(
                    m.species,
                    Species::Horse
                        | Species::SkeletonHorse
                        | Species::ZombieHorse
                        | Species::Donkey
                        | Species::Mule
                        | Species::Llama
                        | Species::TraderLlama
                        | Species::Camel
                        | Species::CamelHusk
                        | Species::Nautilus
                        | Species::ZombieNautilus
                )
                && (m.tamed || m.species.is_camel())
                && !m.is_baby()
                && sneaking
            {
                return Some(MobUse::Mount);
            }
        }
        if inv.slots[slot].is_none() {
            // `CopperGolem.mobInteract`: пустая рука забирает предмет из
            // главной руки и бросает его в сторону игрока.
            if species == Species::CopperGolem {
                let thrown = {
                    let mut mobs = self.sim().mobs.lock().unwrap();
                    let entry = mobs.get_mut(&target)?;
                    let m = &mut entry.mob;
                    if !m.alive() {
                        return None;
                    }
                    m.equipment[0].take().map(|held| {
                        let at = [m.pos[0], m.pos[1] + m.eye_height() - 0.3, m.pos[2]];
                        (held, at, m.pos)
                    })
                };
                let (held, at, from) = thrown?;
                let feet = self.player_at(uuid).map_or(from, |(feet, _, _)| feet);
                let d = [feet[0] - from[0], feet[1] - from[1], feet[2] - from[2]];
                let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                let vel = if len > 0.0 {
                    [d[0] / len * 0.3, d[1] / len * 0.3, d[2] / len * 0.3]
                } else {
                    [0.0; 3]
                };
                self.drop_item(at, vel, held, items::BLOCK_DELAY);
                self.refresh_mob(target);
                return Some(MobUse::Slots(Vec::new()));
            }
            let mut mobs = self.sim().mobs.lock().unwrap();
            let free = mobs.get(&target)?.player_seat(&mobs, target).is_some();
            let entry = mobs.get_mut(&target)?;
            let rider = entry.rider;
            let m = &mut entry.mob;
            // `AbstractHorse.mobInteract`: пустая рука на дикой взрослой
            // лошади сажает игрока для приручения (`RunAroundLikeCrazy`).
            if m.alive()
                && rider.is_none()
                && !sneaking
                && !m.tamed
                && !m.is_baby()
                && crate::mobs::horse_tameable(m.species)
            {
                return Some(MobUse::Ride);
            }
            // `AbstractHorse.mobInteract` → `doPlayerRide`: пустая рука на
            // приручённой лошади с седлом сажает игрока верхом. У верблюда
            // два места (`Camel.getMaxPassengers`), поэтому занятое переднее
            // не мешает второму игроку сесть назад.
            if m.alive()
                && crate::mobs::horse_can_be_ridden(m.species, m.tamed, m.horse_saddle, m.is_baby())
                && free
            {
                return Some(MobUse::Ride);
            }
            // `Allay.mobInteract`: пустая рука забирает предмет из рук.
            if m.alive() && m.species == Species::Allay {
                let at = m.pos;
                let held = m.equipment[0].take();
                if held.is_some() {
                    // `Allay.mobInteract`: забрали предмет — забываем
                    // `LIKED_PLAYER` и блок нот, аллей снова просто гуляет.
                    m.allay_liked = None;
                    m.allay_note_block = None;
                    m.allay_throw_cooldown = 0;
                }
                drop(mobs);
                if let Some(st) = held {
                    if let Some(left) = inv.add_stack(st, st.count)
                        && let Some((feet, yaw, pitch)) = self.player_at(uuid)
                    {
                        self.throw(uuid, feet, yaw, pitch, left);
                    }
                    self.refresh_mob(target);
                    self.play_sound(
                        Some(uuid),
                        "minecraft:entity.allay.item_taken",
                        crate::sounds::NEUTRAL,
                        at,
                        2.0,
                        1.0,
                    );
                    return Some(MobUse::Slots((0..inv.slots.len()).collect()));
                }
                return None;
            }
            // `Wolf`/`Cat`/`Parrot.mobInteract`: пустая рука у владельца
            // переключает «сидеть».
            if !m.alive()
                || !matches!(m.species, Species::Wolf | Species::Cat | Species::Parrot)
                || !m.tamed
                || m.owner != Some(uuid.as_u128())
            {
                return None;
            }
            m.sitting = !m.sitting;
            drop(mobs);
            self.refresh_mob_meta(target);
            return Some(MobUse::Slots(Vec::new()));
        }
        let stack = inv.slots[slot]?;
        if species.is_nautilus()
            && let Some(result) = self.feed_nautilus(uuid, target, inv, slot, creative)
        {
            return Some(result);
        }
        let name = self.item_name(stack.item).to_owned();
        if name == "minecraft:shears"
            && matches!(species, Species::Sheep | Species::Bogged)
            && self
                .cancelled(Event::Shear, uuid, || format!("{target} {hand_name}"))
                .await
        {
            return None;
        }
        enum Act {
            Love(Option<(String, [f64; 3], f32, f32)>),
            Grow(Option<(String, [f64; 3], f32, f32)>),
            Shear([f64; 3], u8),
            ShearBogged([f64; 3]),
            Milk([f64; 3], &'static str),
            Dye([f64; 3]),
            Name([f64; 3]),
            Ignite([f64; 3], bool),
            Admire([f64; 3]),
            Tame(bool, Species),
            Sit,
            FeedCat(String, [f64; 3]),
            FeedWolf([f64; 3]),
            FishBucket(&'static str, &'static str, [f64; 3]),
            EquipBody,
            RepairBody([f64; 3]),
            Wax([f64; 3]),
            Scrape([f64; 3]),
            Chest([f64; 3], &'static str),
            Cure([f64; 3]),
            /// `MushroomCow`: миска супа (корова остаётся).
            MooshroomStew([f64; 3], Option<(i32, i32)>),
            /// `MushroomCow`: бурая корова съела цветок.
            MooshroomEat([f64; 3], bool),
            /// `MushroomCow.shear`: снять грибы и превратить в корову.
            MooshroomShear([f64; 3]),
            /// `Armadillo.brushOffScute`: щётка снимает scute.
            Brush([f64; 3]),
            /// `Ocelot.mobInteract`: рыба до доверия (1/3) и частицы.
            OcelotTame(bool, [f64; 3]),
            /// `Panda.mobInteract`: бамбук усаживает и запускает еду.
            PandaEat([f64; 3]),
            /// `Panda.mobInteract`: встать со спины.
            PandaStand,
            /// `Allay.mobInteract`: взять предмет в руку.
            AllayGive([f64; 3]),
            /// `Allay.mobInteract`: дублирование за аметистовый осколок.
            AllayDuplicate([f64; 3]),
            /// `AbstractHorse`/`Strider`: надеть седло (`EquipmentSlot.SADDLE`).
            HorseSaddle([f64; 3], &'static str),
            /// `AbstractHorse`: надеть лошадиную броню (`EquipmentSlot.BODY`).
            HorseArmor([f64; 3]),
            /// `AgeableMob`: золотой одуванчик заморозил/разморозил рост.
            GoldenDandelion([f64; 3], bool),
            /// `Parrot.mobInteract`: печенье — яд 900 тиков и смерть.
            PoisonParrot([f64; 3]),
            /// `SnowGolem.shear`: срезать тыкву с головы.
            ShearSnowGolem([f64; 3]),
            /// `SulfurCube.mobInteract`: огниво или огненный заряд взводит фитиль.
            SulfurPrime([f64; 3], bool),
            /// `SulfurCube.shear`: предмет тела падает, ножницы тратят прочность.
            SulfurShear([f64; 3], Stack),
            /// `SulfurCube.equipItem`: проглотить предмет, прежний выбросить.
            SulfurSwallow([f64; 3], Option<Stack>),
            /// `Bucketable.bucketMobPickup`: ведро воды забирает куб.
            SulfurBucket([f64; 3], i32, bool, Option<Stack>),
            /// `IronGolem.mobInteract`: железный слиток лечит на 25 HP.
            RepairIronGolem([f64; 3]),
        }
        let act = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let camel_free = species == Species::CamelHusk
                && mobs.get(&target)?.player_seat(&mobs, target).is_some();
            let m = &mut mobs.get_mut(&target)?.mob;
            if !m.alive() {
                return None;
            }
            // `SkeletonHorse.mobInteract`: неприрученная лошадь-ловушка не
            // реагирует на предметы (`InteractionResult.PASS`).
            if m.species == Species::SkeletonHorse && !m.tamed {
                return None;
            }
            // `AbstractChestedHorse.mobInteract`: приседание на приручённом
            // взрослом осле уходит в `AbstractHorse.mobInteract` — еда и
            // надевание сундука не срабатывают.
            if matches!(
                m.species,
                Species::Donkey | Species::Mule | Species::Llama | Species::TraderLlama
            ) && m.tamed
                && !m.is_baby()
                && sneaking
            {
                return None;
            }
            if name == "minecraft:golden_dandelion"
                && (m.is_baby() || m.species == Species::Tadpole)
                && m.species.can_age_lock()
                && m.age_lock_particle_timer == 0
            {
                // `AgeableMob.mobInteract`: второй одуванчик возобновляет рост;
                // при любом переключении возраст сбрасывается на
                // `getBabyStartAge`, таймер частиц (и кулдаун) — 40 тиков;
                // заморозка ставит `PersistenceRequired` (`setPersistenceRequired`).
                m.age_locked = !m.age_locked;
                m.age = m.species.baby_start_age();
                m.age_lock_particle_timer = 40;
                if m.age_locked {
                    m.persistent = true;
                }
                Act::GoldenDandelion(m.pos, m.age_locked)
            } else if matches!(
                m.species,
                Species::Donkey | Species::Mule | Species::Llama | Species::TraderLlama
            ) && name == "minecraft:chest"
                && crate::mobs::accepts_donkey_chest(m)
            {
                m.chested = true;
                let sound = match m.species {
                    Species::Mule => "minecraft:entity.mule.chest",
                    Species::Llama | Species::TraderLlama => "minecraft:entity.llama.chest",
                    _ => "minecraft:entity.donkey.chest",
                };
                Act::Chest(m.pos, sound)
            } else if crate::mobs::mount_can_equip_saddle(m.species)
                && name == "minecraft:saddle"
                && (m.tamed
                    || matches!(
                        m.species,
                        Species::Strider
                            | Species::Camel
                            | Species::CamelHusk
                            | Species::ZombieHorse
                    ))
                && !m.is_baby()
                && !m.horse_saddle
            {
                m.horse_saddle = true;
                let sound = match m.species {
                    Species::Strider => "minecraft:entity.strider.saddle",
                    Species::Camel => "minecraft:entity.camel.saddle",
                    Species::CamelHusk => "minecraft:entity.camel_husk.saddle",
                    Species::Nautilus | Species::ZombieNautilus if m.eye_in_water => {
                        "minecraft:item.nautilus_saddle_underwater_equip"
                    }
                    Species::Nautilus | Species::ZombieNautilus => {
                        "minecraft:item.nautilus_saddle_equip"
                    }
                    _ => "minecraft:entity.horse.saddle",
                };
                Act::HorseSaddle(m.pos, sound)
            } else if crate::mobs::mount_armor_acceptable(m.species, &name)
                && (m.tamed || matches!(m.species, Species::Horse | Species::ZombieHorse))
                && !m.is_baby()
                && m.body_armor.is_none()
            {
                // `Llama.mobInteract`: ковёр занимает `body`-слот ламы.
                m.body_armor = Some(Stack { count: 1, ..stack });
                Act::HorseArmor(m.pos)
            } else if m.species == Species::Allay
                && name == "minecraft:amethyst_shard"
                && m.allay_dancing
                && m.allay_can_duplicate
            {
                m.allay_can_duplicate = false;
                m.allay_duplication_cooldown = 6000;
                Act::AllayDuplicate(m.pos)
            } else if m.species == Species::Allay && m.equipment[0].is_none() {
                m.equipment[0] = Some(Stack { count: 1, ..stack });
                // `Allay.setLikedPlayer` через `LIKED_PLAYER`: аллей несёт
                // собранное этому игроку, пока предмет не заберут.
                m.allay_liked = Some(uuid.as_u128());
                m.allay_note_block = None;
                Act::AllayGive(m.pos)
            } else if m.species == Species::Panda && m.panda_flag(crate::mobs::PANDA_ON_BACK) {
                m.set_panda_flag(crate::mobs::PANDA_ON_BACK, false);
                Act::PandaStand
            } else if m.species == Species::Panda && m.species.is_food(&name) {
                if m.is_baby() {
                    m.age = feed_baby(m.age);
                    Act::Grow(None)
                } else if m.can_fall_in_love() {
                    m.love = 600;
                    self.love_cause.lock().unwrap().insert(target, uuid);
                    Act::Love(None)
                } else if !m.panda_flag(crate::mobs::PANDA_SITTING)
                    && !self.standing_in_water(m.pos)
                {
                    m.set_panda_flag(crate::mobs::PANDA_SITTING, true);
                    m.panda_eat = 40;
                    Act::PandaEat(m.pos)
                } else {
                    return None;
                }
            } else if m.species == Species::Ocelot && !m.ocelot_trusting && m.species.is_food(&name)
            {
                // `Ocelot.mobInteract`: еда до доверия тратится всегда,
                // доверие — с шансом 1/3; иначе дым без доверия.
                let trusted = rand::random::<u32>().is_multiple_of(3);
                if trusted {
                    m.ocelot_trusting = true;
                }
                Act::OcelotTame(trusted, m.pos)
            } else if m.species == Species::Parrot
                && !m.tamed
                && self
                    .survival
                    .item_tags
                    .get("minecraft:parrot_food")
                    .is_some_and(|tag| tag.contains(name.as_str()))
            {
                // `Parrot.mobInteract`: зёрна приручают с шансом `nextInt(10)==0`.
                let tamed = mb::parrot_tame_roll(rand::random());
                if tamed {
                    m.tamed = true;
                    m.owner = Some(uuid.as_u128());
                }
                Act::Tame(tamed, Species::Parrot)
            } else if m.species == Species::Parrot
                && self
                    .survival
                    .item_tags
                    .get("minecraft:parrot_poisonous_food")
                    .is_some_and(|tag| tag.contains(name.as_str()))
            {
                if let Some(&poison) = self.survival.effects.get("minecraft:poison") {
                    m.add_effect(crate::survival::Effect::plain(poison, 0, 900));
                }
                if !creative {
                    let _ = mb::hurt(
                        m,
                        f32::MAX,
                        mb::Source {
                            from: Some(m.pos),
                            attacker: Some(uuid.as_u128()),
                            projectile: false,
                        },
                        0.0,
                    );
                }
                Act::PoisonParrot(m.pos)
            } else if m.species == Species::CamelHusk {
                if !self
                    .survival
                    .item_tags
                    .get("minecraft:camel_husk_food")
                    .is_some_and(|tag| tag.contains(name.as_str()))
                {
                    return (!sneaking && camel_free).then_some(MobUse::Ride);
                }
                if m.health >= m.max_health() {
                    return None;
                }
                m.health = (m.health + 2.0).min(m.max_health());
                Act::Grow(Some((m.sound("eat"), m.pos, 1.0, 1.0)))
            } else if m.species.is_food(&name) {
                // `Animal.playEatingSound`: у вида свой звук, громкость и pitch.
                let (sound, volume, pitch) = m.eat_sound();
                let eat = Some((sound, m.pos, volume, pitch));
                if m.is_baby() {
                    m.age = feed_baby(m.age);
                    Act::Grow(eat)
                } else if m.can_fall_in_love() {
                    m.love = 600;
                    // `Animal.setInLove(player)`: запоминаем, кто покормил.
                    self.love_cause.lock().unwrap().insert(target, uuid);
                    Act::Love(eat)
                } else {
                    return None;
                }
            } else if m.species == Species::Mooshroom
                && !m.is_baby()
                && m.mooshroom_brown
                && let Some(effect) = self.suspicious_stew_effect(&name)
            {
                // `MushroomCow.mobInteract`: бурая корова запоминает цветок.
                let fresh = m.mooshroom_stew_effect.is_none();
                if fresh {
                    m.mooshroom_stew_effect = Some(effect);
                }
                Act::MooshroomEat(m.pos, fresh)
            } else if m.species == Species::Mooshroom && !m.is_baby() && name == "minecraft:bowl" {
                // `MushroomCow.mobInteract`: миска → тушёные грибы или
                // подозрительный суп, корова остаётся.
                let effect = m.mooshroom_stew_effect.take();
                Act::MooshroomStew(m.pos, effect)
            } else if m.species == Species::Mooshroom && !m.is_baby() && name == "minecraft:shears"
            {
                Act::MooshroomShear(m.pos)
            } else if m.species == Species::Armadillo && !m.is_baby() && name == "minecraft:brush" {
                Act::Brush(m.pos)
            } else if name == "minecraft:shears" && m.species == Species::SnowGolem && m.has_pumpkin
            {
                m.has_pumpkin = false;
                Act::ShearSnowGolem(m.eye())
            } else if m.species == Species::IronGolem
                && name == "minecraft:iron_ingot"
                && m.health < m.max_health()
            {
                m.health = (m.health + 25.0).min(m.max_health());
                Act::RepairIronGolem(m.pos)
            } else if name == "minecraft:shears"
                && m.species == Species::Sheep
                && !m.sheared
                && !m.is_baby()
            {
                m.sheared = true;
                Act::Shear(m.pos, m.color)
            } else if name == "minecraft:shears"
                && m.species == Species::Bogged
                && !m.sheared
                && !m.is_baby()
            {
                m.sheared = true;
                Act::ShearBogged(m.pos)
            } else if name == "minecraft:bucket" && m.species == Species::Goat && !m.is_baby() {
                Act::Milk(
                    m.pos,
                    if m.goat_screaming {
                        "minecraft:entity.goat.screaming.milk"
                    } else {
                        "minecraft:entity.goat.milk"
                    },
                )
            } else if name == "minecraft:bucket" && m.species == Species::Cow && !m.is_baby() {
                Act::Milk(m.pos, "minecraft:entity.cow.milk")
            } else if m.species == Species::Sheep
                && !m.sheared
                && let Some(color) = name
                    .strip_prefix("minecraft:")
                    .and_then(|n| n.strip_suffix("_dye"))
                    .and_then(|c| {
                        chunkwake_protocol::components::DYE_COLORS
                            .iter()
                            .position(|d| *d == c)
                    })
            {
                let color = color as u8;
                if color == m.color {
                    return None;
                }
                m.color = color;
                Act::Dye(m.pos)
            } else if name == "minecraft:name_tag" {
                let extra = chunkwake_protocol::components::get(stack.extra);
                let json = extra.custom_name.as_deref()?;
                let text = tag_name(json)?;
                m.custom_name = Some(text);
                if m.species == Species::Vindicator && m.custom_name.as_deref() == Some("Johnny") {
                    m.vindicator_johnny = true;
                }
                m.persistent = true;
                Act::Name(m.pos)
            } else if m.species == Species::SulfurCube && m.sulfur.primed() {
                // `mobInteract`: взведённый куб не берёт предметы и не стрижётся.
                return None;
            } else if m.species == Species::SulfurCube
                && m.sulfur.can_explode(true)
                && matches!(
                    name.as_str(),
                    "minecraft:flint_and_steel" | "minecraft:fire_charge"
                )
            {
                if mb::sulfur::prime_time(m, false, 0.0) {
                    m.out.retain(|o| !matches!(o, mb::goals::Out::SulfurPrime));
                }
                Act::SulfurPrime(m.pos, name == "minecraft:fire_charge")
            } else if name == "minecraft:water_bucket" && m.species == Species::SulfurCube {
                let body = m.body_armor.take();
                Act::SulfurBucket(m.pos, m.age, m.age_locked, body)
            } else if m.species == Species::SulfurCube
                && name == "minecraft:shears"
                && let Some(body) = mb::sulfur::eject_body(m)
            {
                self.sulfur_refresh(m, None);
                Act::SulfurShear(m.pos, body)
            } else if m.species == Species::SulfurCube
                && !m.is_baby()
                && mb::sulfur::can_swallow(&name, &self.survival.item_tags)
            {
                if m.body_armor.is_some_and(|b| self.item_name(b.item) == name) {
                    return None;
                }
                let old = m.body_armor.take();
                m.body_armor = Some(Stack { count: 1, ..stack });
                self.sulfur_refresh(m, Some(&name));
                Act::SulfurSwallow(m.pos, old)
            } else if m.species == Species::Creeper
                && matches!(
                    name.as_str(),
                    "minecraft:flint_and_steel" | "minecraft:fire_charge"
                )
            {
                // `Creeper.mobInteract`: `#creeper_igniters` поджигают.
                m.ignited = true;
                Act::Ignite(m.pos, name == "minecraft:fire_charge")
            } else if name == "minecraft:water_bucket"
                && let Some((bucket, sound)) = bucket_of(m.species)
            {
                // `Bucketable.bucketMobPickup`: ведро воды превращается в ведро
                // с мобом, сам моб исчезает.
                Act::FishBucket(bucket, sound, m.pos)
            } else if m.species == Species::Wolf
                && m.tamed
                && m.owner == Some(uuid.as_u128())
                && !m.is_baby()
                && name == "minecraft:wolf_armor"
                && m.body_armor.is_none()
            {
                // `Wolf.mobInteract`: надеть броню на приручённого волка.
                m.body_armor = Some(Stack { count: 1, ..stack });
                Act::EquipBody
            } else if m.species == Species::Wolf
                && m.tamed
                && m.sitting
                && name == "minecraft:armadillo_scute"
                && let Some(armor) = m.body_armor.as_mut()
                && armor.damage > 0
            {
                // `Wolf.mobInteract`: починка на `maxDamage * 0.125` за щиток.
                let max = self.item_max_damage(armor.item);
                let unit = (max as f32 * 0.125) as i32;
                armor.damage = (armor.damage - unit).max(0);
                Act::RepairBody(m.pos)
            } else if m.species == Species::Wolf
                && m.tamed
                && m.owner == Some(uuid.as_u128())
                && self.wolf_collar_dye(&name)
            {
                // `Wolf.mobInteract`: краситель меняет ошейник владельца.
                let color = name
                    .strip_prefix("minecraft:")
                    .and_then(|n| n.strip_suffix("_dye"))
                    .and_then(|c| {
                        chunkwake_protocol::components::DYE_COLORS
                            .iter()
                            .position(|d| *d == c)
                    })
                    .map(|c| c as u8);
                let color = color?;
                if color == m.wolf_collar {
                    return None;
                }
                m.wolf_collar = color;
                m.persistent = true;
                Act::Dye(m.pos)
            } else if m.species == Species::Wolf && !m.is_baby() && name == "minecraft:bone" {
                // `Wolf.mobInteract` → `tryToTame`: кость тратится всегда,
                // приручение - с шансом 1/3.
                if m.tamed {
                    return None;
                }
                let tamed = rand::random::<u32>().is_multiple_of(3);
                if tamed {
                    m.tamed = true;
                    m.owner = Some(uuid.as_u128());
                    m.sitting = true;
                }
                Act::Tame(tamed, Species::Wolf)
            } else if m.species == Species::Wolf
                && self
                    .survival
                    .item_tags
                    .get("minecraft:wolf_food")
                    .is_some_and(|tag| tag.contains(name.as_str()))
            {
                if !m.tamed {
                    return None;
                }
                if m.health < m.max_health() {
                    m.health = (m.health + 4.0).min(m.max_health());
                    Act::FeedWolf(m.pos)
                } else if m.is_baby() {
                    m.age = feed_baby(m.age);
                    Act::Grow(None)
                } else if m.can_fall_in_love() {
                    m.love = 600;
                    self.love_cause.lock().unwrap().insert(target, uuid);
                    Act::Love(None)
                } else {
                    return None;
                }
            } else if m.species == Species::Cat && !m.is_baby() && self.cat_food(&name) {
                // `Cat.mobInteract`: приручение `#minecraft:cat_food` с шансом
                // 1/3; владелец лечит кошку или переключает «сидеть».
                if m.tamed {
                    if m.owner != Some(uuid.as_u128()) {
                        return None;
                    }
                    if m.health < m.max_health() {
                        m.health = (m.health + 1.0).min(m.max_health());
                        let eat = m.sound("eat");
                        Act::FeedCat(eat, m.pos)
                    } else {
                        m.sitting = !m.sitting;
                        Act::Sit
                    }
                } else {
                    let tamed = rand::random::<u32>().is_multiple_of(3);
                    if tamed {
                        m.tamed = true;
                        m.owner = Some(uuid.as_u128());
                        m.sitting = true;
                    }
                    Act::Tame(tamed, Species::Cat)
                }
            } else if m.species == Species::Cat
                && m.tamed
                && m.owner == Some(uuid.as_u128())
                && self.cat_collar_dye(&name)
            {
                let color = name
                    .strip_prefix("minecraft:")
                    .and_then(|n| n.strip_suffix("_dye"))
                    .and_then(|c| {
                        chunkwake_protocol::components::DYE_COLORS
                            .iter()
                            .position(|d| *d == c)
                    })
                    .map(|c| c as u8);
                let color = color?;
                if color == m.cat_collar {
                    return None;
                }
                m.cat_collar = color;
                m.persistent = true;
                Act::Dye(m.pos)
            } else if m.species == Species::Cat
                && m.tamed
                && m.owner == Some(uuid.as_u128())
                && !self.cat_collar_dye(&name)
            {
                // `Cat.mobInteract`: любой другой предмет у владельца
                // (кроме красителя ошейника) переключает посадку.
                m.sitting = !m.sitting;
                Act::Sit
            } else if m.species == Species::CopperGolem
                && name == "minecraft:honeycomb"
                && m.next_weather_age != -2
            {
                // `CopperGolem.mobInteract`: воск останавливает окисление.
                m.next_weather_age = -2;
                Act::Wax(m.pos)
            } else if m.species == Species::CopperGolem
                && m.next_weather_age == -2
                && self
                    .survival
                    .item_tags
                    .get("minecraft:axes")
                    .is_some_and(|tag| tag.contains(name.as_str()))
            {
                // Топор снимает воск (`#minecraft:axes`).
                m.next_weather_age = -1;
                Act::Scrape(m.pos)
            } else if m.species == Species::ZombieVillager
                && name == "minecraft:golden_apple"
                && self
                    .survival
                    .effects
                    .get("minecraft:weakness")
                    .is_some_and(|weakness| m.effects.iter().any(|e| e.id == *weakness))
            {
                // `ZombieVillager.mobInteract`: золотое яблоко при слабости
                // запускает обращение; время 3600..6000 тиков.
                let time = zombie_villager_conversion_time(rand::random());
                m.conversion_time = time;
                m.conversion_starter = Some(uuid.as_u128());
                if let Some(weakness) = self.survival.effects.get("minecraft:weakness") {
                    m.effects.retain(|e| e.id != *weakness);
                }
                if let Some(strength) = self.survival.effects.get("minecraft:strength") {
                    let amp = self.difficulty().id().saturating_sub(1);
                    m.effects
                        .push(crate::survival::Effect::plain(*strength, amp, time));
                }
                Act::Cure(m.pos)
            } else if m.species == Species::Piglin
                && !m.is_baby()
                && name == "minecraft:gold_ingot"
                && m.piglin_admiring == 0
                && m.piglin_admiring_disabled == 0
                && m.item(1).is_none()
            {
                // `PiglinAi.mobInteract` → `canAdmire`: взрослый пиглин
                // берёт золото в левую руку и любуется им (`ADMIRING_ITEM`),
                // через 119 тиков — бартер.
                m.piglin_admiring = crate::mobs::PIGLIN_ADMIRE_TICKS;
                m.set_item(1, Some(Stack { count: 1, ..stack }));
                m.nav.stop();
                m.target = None;
                Act::Admire(m.pos)
            } else if m.species.is_nautilus()
                && m.tamed
                && !m.is_baby()
                && !sneaking
                && !self
                    .survival
                    .item_tags
                    .get("minecraft:nautilus_food")
                    .is_some_and(|tag| tag.contains(name.as_str()))
            {
                return Some(MobUse::Ride);
            } else {
                return None;
            }
        };
        let mut slots = vec![slot];
        let mut remove = None;
        match act {
            Act::Love(eat) => {
                if !creative {
                    inv.consume_at(slot);
                }
                self.hub
                    .send_about(target, inv::entity_event(self.ids.entity_event, target, 18));
                if let Some((sound, pos, volume, pitch)) = eat {
                    self.play_sound(None, &sound, crate::sounds::NEUTRAL, pos, volume, pitch);
                }
            }
            Act::Grow(eat) => {
                if !creative {
                    inv.consume_at(slot);
                }
                if let Some((sound, pos, volume, pitch)) = eat {
                    self.play_sound(None, &sound, crate::sounds::NEUTRAL, pos, volume, pitch);
                }
                if species == Species::CamelHusk {
                    self.refresh_mob(target);
                }
            }
            Act::PandaEat(pos) => {
                if !creative {
                    inv.consume_at(slot);
                }
                self.play_sound(
                    None,
                    "minecraft:entity.panda.eat",
                    crate::sounds::NEUTRAL,
                    pos,
                    1.0,
                    1.0,
                );
                self.refresh_mob_meta(target);
            }
            Act::PandaStand => self.refresh_mob_meta(target),
            Act::AllayGive(pos) => {
                if !creative {
                    inv.consume_at(slot);
                }
                self.play_sound(
                    Some(uuid),
                    "minecraft:entity.allay.item_given",
                    crate::sounds::NEUTRAL,
                    pos,
                    2.0,
                    1.0,
                );
                self.refresh_mob(target);
            }
            Act::AllayDuplicate(pos) => {
                if !creative {
                    inv.consume_at(slot);
                }
                self.spawn_mob(Species::Allay, pos, 0.0, false, None);
                self.hub
                    .send_about(target, inv::entity_event(self.ids.entity_event, target, 18));
                self.play_sound(
                    Some(uuid),
                    "minecraft:block.amethyst_block.chime",
                    crate::sounds::NEUTRAL,
                    pos,
                    2.0,
                    1.0,
                );
                self.refresh_mob_meta(target);
            }
            Act::Shear(pos, color) => {
                self.shear_drops(target, pos, color, crate::sounds::PLAYERS);
                if !creative {
                    let mut s = stack;
                    inv.slots[slot] = (!self.wear_one(&mut s)).then_some(s);
                }
            }
            Act::ShearBogged(pos) => {
                self.shear_bogged(target, pos, crate::sounds::PLAYERS);
                if !creative {
                    let mut s = stack;
                    inv.slots[slot] = (!self.wear_one(&mut s)).then_some(s);
                }
            }
            Act::SulfurPrime(pos, charge) => {
                self.play_sound(
                    None,
                    "minecraft:entity.tnt.primed",
                    crate::sounds::NEUTRAL,
                    pos,
                    1.0,
                    1.0,
                );
                self.emit_vibration(pos, "minecraft:prime_fuse");
                let tool = if charge {
                    "minecraft:item.firecharge.use"
                } else {
                    "minecraft:item.flintandsteel.use"
                };
                self.play_sound(
                    None,
                    tool,
                    crate::sounds::BLOCKS,
                    pos,
                    1.0,
                    rand::random::<f32>() * 0.4 + 0.8,
                );
                if !creative {
                    let mut s = stack;
                    inv.slots[slot] = if charge {
                        (s.count > 1).then(|| Stack {
                            count: s.count - 1,
                            ..s
                        })
                    } else {
                        (!self.wear_one(&mut s)).then_some(s)
                    };
                }
                self.refresh_mob_meta(target);
            }
            Act::SulfurShear(pos, body) => {
                self.play_sound(
                    None,
                    mb::sulfur::SULFUR_SOUND_EJECT,
                    crate::sounds::PLAYERS,
                    pos,
                    1.0,
                    1.0,
                );
                self.emit_vibration_from(pos, "minecraft:shear", uuid);
                self.drop_item(pos, [0.0; 3], body, items::BLOCK_DELAY);
                self.sulfur_sync_body(target);
                if !creative {
                    let mut s = stack;
                    inv.slots[slot] = (!self.wear_one(&mut s)).then_some(s);
                }
            }
            Act::SulfurSwallow(pos, old) => {
                if let Some(old) = old {
                    self.drop_item(pos, [0.0; 3], old, items::BLOCK_DELAY);
                }
                self.play_sound(
                    None,
                    mb::sulfur::SULFUR_SOUND_ABSORB,
                    crate::sounds::NEUTRAL,
                    pos,
                    1.0,
                    1.0,
                );
                self.emit_vibration(pos, "minecraft:entity_interact");
                if !creative {
                    inv.consume_at(slot);
                }
                self.sulfur_sync_body(target);
            }
            Act::SulfurBucket(pos, age, locked, body) => {
                let bucket = "minecraft:sulfur_cube_bucket";
                let Some(fish_stack) = self.sulfur_bucket_stack(age, locked, body) else {
                    return None;
                };
                self.play_sound(
                    None,
                    "minecraft:item.bucket.fill_sulfur_cube",
                    crate::sounds::NEUTRAL,
                    pos,
                    1.0,
                    1.0,
                );
                if creative || stack.count > 1 {
                    if !creative {
                        inv.consume_at(slot);
                    }
                    if let Some(i) = inv.slots.iter().position(Option::is_none) {
                        inv.slots[i] = Some(fish_stack);
                        slots = vec![slot, i];
                    } else if let Some((feet, yaw, pitch)) = self.player_at(uuid) {
                        slots = vec![slot];
                        self.throw(uuid, feet, yaw, pitch, fish_stack);
                    }
                } else {
                    inv.slots[slot] = Some(fish_stack);
                }
                self.advancement_filled_bucket(uuid, bucket);
                remove = Some(target);
            }
            Act::ShearSnowGolem(pos) => {
                self.play_sound(
                    None,
                    "minecraft:entity.snow_golem.shear",
                    crate::sounds::PLAYERS,
                    pos,
                    1.0,
                    1.0,
                );
                if let Some(item) = self.item_id("minecraft:carved_pumpkin") {
                    self.drop_item(pos, [0.0; 3], Stack::new(item, 1), items::BLOCK_DELAY);
                }
                if !creative {
                    let mut s = stack;
                    inv.slots[slot] = (!self.wear_one(&mut s)).then_some(s);
                }
                self.emit_vibration_from(pos, "minecraft:shear", uuid);
                self.refresh_mob_meta(target);
            }
            Act::RepairIronGolem(pos) => {
                if !creative {
                    inv.consume_at(slot);
                }
                self.play_sound(
                    Some(uuid),
                    "minecraft:entity.iron_golem.repair",
                    crate::sounds::NEUTRAL,
                    pos,
                    1.0,
                    1.0,
                );
                self.refresh_mob(target);
            }
            Act::Ignite(pos, charge) => {
                let sound = if charge {
                    "minecraft:item.firecharge.use"
                } else {
                    "minecraft:item.flintandsteel.use"
                };
                let pitch = rand::random::<f32>() * 0.4 + 0.8;
                self.play_sound(None, sound, crate::sounds::HOSTILE, pos, 1.0, pitch);
                if !creative {
                    let mut s = stack;
                    inv.slots[slot] = if charge {
                        (s.count > 1).then(|| Stack {
                            count: s.count - 1,
                            ..s
                        })
                    } else {
                        (!self.wear_one(&mut s)).then_some(s)
                    };
                }
            }
            Act::FishBucket(bucket, sound, pos) => {
                let fish = self.item_id(bucket)?;
                self.play_sound(None, sound, crate::sounds::NEUTRAL, pos, 1.0, 1.0);
                // `ItemUtils.createFilledResult(.., false)`: в креативе ведро
                // воды не тратится, а ведро с мобом всё равно кладётся.
                if creative || stack.count > 1 {
                    if !creative {
                        inv.consume_at(slot);
                    }
                    let (mut changed, left) = inv.add(fish, 1, 1);
                    changed.push(slot);
                    slots = changed;
                    if left > 0
                        && let Some((feet, yaw, pitch)) = self.player_at(uuid)
                    {
                        self.throw(uuid, feet, yaw, pitch, Stack::new(fish, 1));
                    }
                } else {
                    inv.slots[slot] = Some(Stack::new(fish, 1));
                }
                self.advancement_filled_bucket(uuid, bucket);
                remove = Some(target);
            }
            Act::EquipBody => {
                if !creative {
                    inv.consume_at(slot);
                }
                self.refresh_mob(target);
            }
            Act::HorseSaddle(pos, sound) => {
                if !creative {
                    inv.consume_at(slot);
                }
                self.play_sound(None, sound, crate::sounds::NEUTRAL, pos, 0.8, 1.0);
                if let Some(saddle) = self.item_id("minecraft:saddle") {
                    self.hub.send_about(
                        target,
                        play::set_equipment(
                            self.ids.set_equipment,
                            target,
                            &[(7, Some(Stack::new(saddle, 1)))],
                        ),
                    );
                }
                self.refresh_mob(target);
            }
            Act::HorseArmor(pos) => {
                if !creative {
                    inv.consume_at(slot);
                }
                let sound = if species.is_nautilus() {
                    "minecraft:item.armor.equip_nautilus"
                } else if name.ends_with("leather_horse_armor") || name.ends_with("_carpet") {
                    // Лошадиная броня и ковёр ламы — шерстяной звук.
                    "minecraft:item.armor.equip_leather"
                } else if name.ends_with("copper_horse_armor") {
                    "minecraft:item.armor.equip_copper"
                } else if name.ends_with("golden_horse_armor") {
                    "minecraft:item.armor.equip_gold"
                } else if name.ends_with("chainmail_horse_armor") {
                    "minecraft:item.armor.equip_chain"
                } else if name.ends_with("iron_horse_armor") {
                    "minecraft:item.armor.equip_iron"
                } else if name.ends_with("diamond_horse_armor") {
                    "minecraft:item.armor.equip_diamond"
                } else {
                    "minecraft:item.armor.equip_netherite"
                };
                self.play_sound(None, sound, crate::sounds::PLAYERS, pos, 1.0, 1.0);
                if let Some(armor) = self
                    .sim()
                    .mobs
                    .lock()
                    .unwrap()
                    .get(&target)
                    .and_then(|e| e.mob.body_armor)
                {
                    self.hub.send_about(
                        target,
                        play::set_equipment(self.ids.set_equipment, target, &[(6, Some(armor))]),
                    );
                }
                self.refresh_mob(target);
            }
            Act::GoldenDandelion(pos, locked) => {
                if !creative {
                    inv.consume_at(slot);
                }
                let sound_pos = [
                    pos[0].floor() + 0.5,
                    pos[1].floor() + 0.5,
                    pos[2].floor() + 0.5,
                ];
                self.play_sound(
                    None,
                    if locked {
                        "minecraft:item.golden_dandelion.use"
                    } else {
                        "minecraft:item.golden_dandelion.unuse"
                    },
                    crate::sounds::PLAYERS,
                    sound_pos,
                    1.0,
                    1.0,
                );
                self.refresh_mob_meta(target);
            }
            Act::Chest(pos, sound) => {
                self.play_sound(None, sound, crate::sounds::NEUTRAL, pos, 0.8, 1.0);
                if !creative {
                    inv.consume_at(slot);
                }
                self.refresh_mob(target);
            }
            Act::Cure(pos) => {
                if !creative {
                    inv.consume_at(slot);
                }
                self.hub
                    .send_about(target, inv::entity_event(self.ids.entity_event, target, 16));
                self.play_sound(
                    None,
                    "minecraft:entity.zombie_villager.cure",
                    crate::sounds::HOSTILE,
                    pos,
                    1.0,
                    1.0,
                );
                self.refresh_mob(target);
            }
            Act::Wax(pos) => {
                self.play_sound(
                    None,
                    "minecraft:item.honeycomb.wax_on",
                    crate::sounds::BLOCKS,
                    pos,
                    1.0,
                    1.0,
                );
                self.hub.send(
                    None,
                    play::level_event(
                        self.ids.level_event,
                        3003,
                        [
                            pos[0].floor() as i32,
                            pos[1].floor() as i32,
                            pos[2].floor() as i32,
                        ],
                        0,
                        false,
                    ),
                );
                if !creative {
                    inv.consume_at(slot);
                }
            }
            Act::Scrape(pos) => {
                self.play_sound(
                    None,
                    "minecraft:item.axe.scrape",
                    crate::sounds::PLAYERS,
                    pos,
                    1.0,
                    1.0,
                );
                self.hub.send(
                    None,
                    play::level_event(
                        self.ids.level_event,
                        3004,
                        [
                            pos[0].floor() as i32,
                            pos[1].floor() as i32,
                            pos[2].floor() as i32,
                        ],
                        0,
                        false,
                    ),
                );
                if !creative {
                    let mut s = stack;
                    inv.slots[slot] = (!self.wear_one(&mut s)).then_some(s);
                }
            }
            Act::RepairBody(pos) => {
                // В ванили ремонт всегда тратит щиток (`shrink(1)`).
                inv.consume_at(slot);
                self.play_sound(
                    None,
                    "minecraft:item.wolf_armor.repair",
                    crate::sounds::NEUTRAL,
                    pos,
                    1.0,
                    1.0,
                );
                self.refresh_mob(target);
            }
            Act::Tame(tamed, species) => {
                if !creative {
                    inv.consume_at(slot);
                }
                // `EntityEvent`: 7 - сердечки (приручён), 6 - дым (не вышло).
                self.hub.send_about(
                    target,
                    inv::entity_event(self.ids.entity_event, target, if tamed { 7 } else { 6 }),
                );
                if tamed {
                    self.advancement_tame_animal(
                        uuid,
                        species.name(),
                        false,
                        &inv.slots,
                        inv.selected,
                    );
                }
                self.refresh_mob_meta(target);
            }
            Act::PoisonParrot(_pos) => {
                if !creative {
                    inv.consume_at(slot);
                }
                self.refresh_mob_effects(target);
            }
            Act::OcelotTame(trusted, pos) => {
                if !creative {
                    inv.consume_at(slot);
                }
                // `Ocelot.spawnTrustingParticles`: 7 сердечек или дыма около
                // центра моба, `gaussian * 0.02` скорости.
                if let Some(particle) = self.particle_id(if trusted {
                    "minecraft:heart"
                } else {
                    "minecraft:smoke"
                }) {
                    for _ in 0..7 {
                        let gaussian = || {
                            let u = rand::random::<f64>() + rand::random::<f64>() - 1.0;
                            let v = rand::random::<f64>() + rand::random::<f64>() - 1.0;
                            u * 1.732_050_807_568_877 + v * 0.5
                        };
                        let at = [
                            pos[0] + (rand::random::<f64>() - 0.5) * 0.6,
                            pos[1] + rand::random::<f64>() * 0.7 + 0.5,
                            pos[2] + (rand::random::<f64>() - 0.5) * 0.6,
                        ];
                        self.hub.send(
                            None,
                            play::level_particles(
                                self.ids.level_particles,
                                particle,
                                false,
                                at,
                                [
                                    (gaussian() * 0.02) as f32,
                                    (gaussian() * 0.02) as f32,
                                    (gaussian() * 0.02) as f32,
                                ],
                                0.0,
                                1,
                            ),
                        );
                    }
                }
                // `EntityEvent`: 41 — доверие, 40 — дым (не вышло).
                self.hub.send_about(
                    target,
                    inv::entity_event(self.ids.entity_event, target, if trusted { 41 } else { 40 }),
                );
                self.refresh_mob_meta(target);
            }
            Act::Sit => {
                self.refresh_mob_meta(target);
            }
            Act::FeedCat(sound, pos) => {
                if !creative {
                    inv.consume_at(slot);
                }
                self.play_sound(None, &sound, crate::sounds::NEUTRAL, pos, 1.0, 1.0);
                self.refresh_mob_meta(target);
            }
            Act::FeedWolf(pos) => {
                if !creative {
                    inv.consume_at(slot);
                }
                self.play_sound(
                    None,
                    "minecraft:entity.generic.eat",
                    crate::sounds::NEUTRAL,
                    pos,
                    1.0,
                    1.0,
                );
                self.refresh_mob(target);
            }
            Act::Admire(pos) => {
                if !creative {
                    inv.consume_at(slot);
                }
                self.play_sound(
                    None,
                    "minecraft:entity.piglin.admiring_item",
                    crate::sounds::NEUTRAL,
                    pos,
                    1.0,
                    1.0,
                );
                if let Some(gold) = self
                    .sim()
                    .mobs
                    .lock()
                    .unwrap()
                    .get(&target)
                    .and_then(|e| e.mob.item(1))
                {
                    self.hub.send_about(
                        target,
                        play::set_equipment(self.ids.set_equipment, target, &[(5, Some(gold))]),
                    );
                }
                self.refresh_mob(target);
            }
            Act::MooshroomStew(pos, effect) => {
                self.play_sound(
                    None,
                    if effect.is_some() {
                        "minecraft:entity.mooshroom.milk_suspiciously"
                    } else {
                        "minecraft:entity.mooshroom.milk"
                    },
                    crate::sounds::NEUTRAL,
                    pos,
                    1.0,
                    1.0,
                );
                let stew = if let Some((effect, duration)) = effect {
                    let extra = chunkwake_protocol::components::intern(
                        chunkwake_protocol::components::Extra {
                            suspicious: vec![chunkwake_protocol::components::PotionEffect {
                                effect,
                                amplifier: 0,
                                duration,
                                ambient: false,
                                show_particles: true,
                                show_icon: true,
                            }],
                            ..Default::default()
                        },
                    );
                    Stack {
                        item: self.item_id("minecraft:suspicious_stew")?,
                        count: 1,
                        damage: 0,
                        extra,
                    }
                } else {
                    Stack::new(self.item_id("minecraft:mushroom_stew")?, 1)
                };
                // `ItemUtils.createFilledResult`: миска заменяется супом, в
                // креативе остаётся в руке.
                if creative || stack.count > 1 {
                    if !creative {
                        inv.consume_at(slot);
                    }
                    if !(creative && inv.slots.iter().flatten().any(|s| s.item == stew.item))
                        && let Some(left) = inv.add_stack(stew, 1)
                        && let Some((feet, yaw, pitch)) = self.player_at(uuid)
                    {
                        self.throw(uuid, feet, yaw, pitch, left);
                    }
                    slots = (0..inv.slots.len()).collect();
                } else {
                    inv.slots[slot] = Some(stew);
                }
            }
            Act::MooshroomEat(pos, fresh) => {
                // `MushroomCow.mobInteract`: уже запомненный эффект — только
                // дым и без расхода; иначе предмет съедается, эффект
                // запоминается, зелье-частицы и `mooshroom.eat`.
                if fresh && !creative {
                    inv.consume_at(slot);
                }
                if fresh {
                    if let Some(particle) = self.particle_id("minecraft:effect") {
                        let mut body = chunkwake_protocol::Writer::new();
                        body.i32(-1).f32(1.0);
                        self.hub.send(
                            None,
                            play::level_particles_with(
                                self.ids.level_particles,
                                particle,
                                Some(&body.buf),
                                false,
                                [pos[0], pos[1] + 0.5, pos[2]],
                                [0.5, 0.0, 0.5],
                                0.0,
                                4,
                            ),
                        );
                    }
                    self.play_sound(
                        None,
                        "minecraft:entity.mooshroom.eat",
                        crate::sounds::NEUTRAL,
                        pos,
                        2.0,
                        1.0,
                    );
                } else if let Some(particle) = self.particle_id("minecraft:smoke") {
                    self.hub.send(
                        None,
                        play::level_particles(
                            self.ids.level_particles,
                            particle,
                            false,
                            [pos[0], pos[1] + 0.5, pos[2]],
                            [0.5, 0.0, 0.5],
                            0.0,
                            2,
                        ),
                    );
                }
                self.refresh_mob_meta(target);
            }
            Act::MooshroomShear(pos) => {
                self.play_sound(
                    None,
                    "minecraft:entity.mooshroom.shear",
                    crate::sounds::PLAYERS,
                    pos,
                    1.0,
                    1.0,
                );
                if let Some(mushroom) = self.item_id("minecraft:red_mushroom") {
                    for _ in 0..5 {
                        let vel = [
                            (rand::random::<f64>() - rand::random::<f64>()) * 0.1,
                            rand::random::<f64>() * 0.05,
                            (rand::random::<f64>() - rand::random::<f64>()) * 0.1,
                        ];
                        self.drop_item(
                            [pos[0], pos[1] + 1.0, pos[2]],
                            vel,
                            Stack::new(mushroom, 1),
                            items::BLOCK_DELAY,
                        );
                    }
                }
                self.play_sound(
                    None,
                    "minecraft:entity.mooshroom.convert",
                    crate::sounds::NEUTRAL,
                    pos,
                    1.0,
                    1.0,
                );
                self.mooshroom_to_cow(target);
                if !creative {
                    let mut s = stack;
                    inv.slots[slot] = (!self.wear_one(&mut s)).then_some(s);
                }
            }
            Act::Brush(pos) => {
                self.play_sound(
                    None,
                    "minecraft:entity.armadillo.brush",
                    crate::sounds::PLAYERS,
                    pos,
                    1.0,
                    1.0,
                );
                if let Some(scute) = self.item_id("minecraft:armadillo_scute") {
                    let vel = [
                        (rand::random::<f64>() - rand::random::<f64>()) * 0.1,
                        rand::random::<f64>() * 0.05,
                        (rand::random::<f64>() - rand::random::<f64>()) * 0.1,
                    ];
                    self.drop_item(
                        [pos[0], pos[1] + 0.5, pos[2]],
                        vel,
                        Stack::new(scute, 1),
                        items::BLOCK_DELAY,
                    );
                }
                if !creative {
                    let max = self.item_max_damage(stack.item);
                    let unbreaking = chunkwake_protocol::components::stack_level(
                        stack.extra,
                        "minecraft:unbreaking",
                    );
                    let mut s = stack;
                    if unbreaking == 0
                        || rand::random::<u32>().is_multiple_of(unbreaking as u32 + 1)
                    {
                        s.damage += 16;
                    }
                    inv.slots[slot] = (max > 0 && s.damage < max).then_some(s);
                }
            }
            Act::Milk(pos, sound) => {
                self.play_sound(None, sound, crate::sounds::PLAYERS, pos, 1.0, 1.0);
                let milk = Stack::new(self.item_id("minecraft:milk_bucket")?, 1);
                // `ItemUtils.createFilledResult`: в креативе ведро остаётся, молоко — если его нет.
                if creative || stack.count > 1 {
                    if !creative {
                        inv.consume_at(slot);
                    }
                    if !(creative && inv.slots.iter().flatten().any(|s| s.item == milk.item))
                        && let Some(left) = inv.add_stack(milk, 1)
                        && let Some((feet, yaw, pitch)) = self.player_at(uuid)
                    {
                        self.throw(uuid, feet, yaw, pitch, left);
                    }
                    slots = (0..inv.slots.len()).collect();
                } else {
                    inv.slots[slot] = Some(milk);
                }
            }
            Act::Dye(pos) => {
                self.refresh_mob(target);
                self.play_sound(
                    Some(uuid),
                    "minecraft:item.dye.use",
                    crate::sounds::PLAYERS,
                    pos,
                    1.0,
                    1.0,
                );
                inv.consume_at(slot);
            }
            Act::Name(pos) => {
                self.refresh_mob(target);
                self.play_sound(
                    Some(uuid),
                    "minecraft:item.name_tag.use",
                    crate::sounds::PLAYERS,
                    pos,
                    1.0,
                    1.0,
                );
                inv.consume_at(slot);
            }
        }
        if let Some(id) = remove {
            self.remove_entity(id);
        }
        Some(MobUse::Slots(slots))
    }

    /// `Sheep.shear`: звук, 1–3 шерсти своего цвета, новые метаданные.
    fn shear_drops(&self, id: i32, pos: [f64; 3], color: u8, source: i32) {
        self.play_sound(None, "minecraft:entity.sheep.shear", source, pos, 1.0, 1.0);
        let wool = format!("minecraft:{}_wool", SHEEP_COLORS[color as usize % 16]);
        if let Some(wool) = self.item_id(&wool) {
            for _ in 0..1 + rand::random::<u32>() % 3 {
                let vel = [
                    (rand::random::<f64>() - rand::random::<f64>()) * 0.1,
                    rand::random::<f64>() * 0.05,
                    (rand::random::<f64>() - rand::random::<f64>()) * 0.1,
                ];
                let at = [pos[0], pos[1] + 1.0, pos[2]];
                self.drop_item(at, vel, Stack::new(wool, 1), items::BLOCK_DELAY);
            }
        }
        self.refresh_mob(id);
    }

    /// `MushroomCow.shear` → `convertTo(COW)`: имя, постоянство, `NoAI`,
    /// возраст и эффекты переходят, старый лут не выпадает.
    fn mooshroom_to_cow(&self, id: i32) {
        let Some(old) = self.sim().mobs.lock().unwrap().remove(&id) else {
            return;
        };
        let old = old.mob;
        self.hub.remove_tracked(&[id]);
        self.spawn_mob_final(
            Species::Cow,
            old.pos,
            old.yaw,
            old.age < 0,
            Some("CONVERSION"),
            false,
            |m| copy_conversion(&old, m),
        );
    }

    /// `Bogged.shear`: два гриба (бурый или красный каждый), звук стрижки.
    fn shear_bogged(&self, id: i32, pos: [f64; 3], source: i32) {
        self.play_sound(None, "minecraft:entity.bogged.shear", source, pos, 1.0, 1.0);
        for _ in 0..2 {
            let name = if rand::random::<bool>() {
                "minecraft:brown_mushroom"
            } else {
                "minecraft:red_mushroom"
            };
            if let Some(item) = self.item_id(name) {
                let vel = [
                    (rand::random::<f64>() - rand::random::<f64>()) * 0.1,
                    rand::random::<f64>() * 0.05,
                    (rand::random::<f64>() - rand::random::<f64>()) * 0.1,
                ];
                let at = [pos[0], pos[1] + 1.0, pos[2]];
                self.drop_item(at, vel, Stack::new(item, 1), items::BLOCK_DELAY);
            }
        }
        self.refresh_mob(id);
    }

    /// Раздатчик с ножницами (`ShearsDispenseItemBehavior`): первая взрослая
    /// нестриженая овца или боггед в блоке `front`. `true` — постриг.
    pub(super) fn dispense_shear(&self, front: [i32; 3]) -> bool {
        let lo = front.map(f64::from);
        let hit = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            mobs.iter_mut().find_map(|(&id, e)| {
                let m = &mut e.mob;
                let (w, h) = m.size();
                let inside = m.pos[0] + w / 2.0 > lo[0]
                    && m.pos[0] - w / 2.0 < lo[0] + 1.0
                    && m.pos[2] + w / 2.0 > lo[2]
                    && m.pos[2] - w / 2.0 < lo[2] + 1.0
                    && m.pos[1] + h > lo[1]
                    && m.pos[1] < lo[1] + 1.0;
                (inside
                    && m.alive()
                    && matches!(m.species, Species::Sheep | Species::Bogged)
                    && !m.sheared
                    && !m.is_baby())
                .then(|| {
                    m.sheared = true;
                    (id, m.pos, m.color, m.species)
                })
            })
        };
        let Some((id, pos, color, species)) = hit else {
            return false;
        };
        if species == Species::Bogged {
            self.shear_bogged(id, pos, crate::sounds::BLOCKS);
        } else {
            self.shear_drops(id, pos, color, crate::sounds::BLOCKS);
        }
        true
    }

    /// Раздатчик с яйцом призыва: моб в центре блока перед ним.
    pub(super) fn dispense_egg(&self, item: &str, front: [i32; 3], yaw: f32) -> bool {
        let Some(species) = item
            .strip_prefix("minecraft:")
            .and_then(|n| n.strip_suffix("_spawn_egg"))
            .and_then(Species::from_name)
        else {
            return false;
        };
        let pos = [
            front[0] as f64 + 0.5,
            front[1] as f64,
            front[2] as f64 + 0.5,
        ];
        self.spawn_mob(species, pos, yaw, false, Some("DISPENSE_EGG"));
        true
    }

    /// Архетип тела серного куба и пакет слота `body`.
    fn sulfur_bucket_stack(&self, age: i32, locked: bool, body: Option<Stack>) -> Option<Stack> {
        let item = self.item_id("minecraft:sulfur_cube_bucket")?;
        let mut extra = chunkwake_protocol::components::Extra::default();
        if let Some(body) = body {
            extra.sulfur_content = Some(Stack { count: 1, ..body });
        }
        let tag = Compound::from([
            ("age".into(), Tag::Int(age)),
            ("age_locked".into(), Tag::Byte(i8::from(locked))),
        ]);
        extra.bucket_entity = Some(crate::stack_nbt::compound_to_net(&tag));
        Some(Stack {
            item,
            count: 1,
            damage: 0,
            extra: chunkwake_protocol::components::intern(extra),
        })
    }

    fn sulfur_bucket_load(&self, extra_id: u32) -> mb::sulfur::BucketLoad {
        let extra = chunkwake_protocol::components::get(extra_id);
        let tag = extra
            .bucket_entity
            .as_deref()
            .and_then(crate::stack_nbt::net_to_compound);
        let age = tag
            .as_ref()
            .and_then(|c| c.get("age"))
            .and_then(Tag::as_i64)
            .unwrap_or(0) as i32;
        let age_locked = tag
            .as_ref()
            .and_then(|c| c.get("age_locked"))
            .and_then(Tag::as_i64)
            .unwrap_or(0)
            != 0;
        let body = extra.sulfur_content;
        let body_name = body.map(|s| self.item_name(s.item).to_owned());
        mb::sulfur::BucketLoad {
            age,
            age_locked,
            body,
            body_name,
        }
    }

    /// Вылить `sulfur_cube_bucket`: куб с возрастом и предметом тела.
    pub(crate) fn spawn_sulfur_from_bucket(&self, pos: [f64; 3], extra_id: u32) -> Option<i32> {
        let load = self.sulfur_bucket_load(extra_id);
        let tags = self.survival.item_tags.clone();
        let dir = self.survival.data_dir.clone();
        self.spawn_mob_with(
            Species::SulfurCube,
            pos,
            0.0,
            false,
            Some("BUCKET"),
            move |m| {
                let arches = mb::sulfur::ensure_archetypes(&dir);
                mb::sulfur::apply_bucket(m, &load, &tags, arches);
            },
        )
    }

    fn sulfur_refresh(&self, m: &mut mb::Mob, item: Option<&str>) {
        let list = mb::sulfur::ensure_archetypes(&self.survival.data_dir);
        mb::sulfur::refresh_equipment(m, item, &self.survival.item_tags, list);
    }

    fn sulfur_sync_body(&self, id: i32) {
        let armor = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .get(&id)
            .and_then(|e| e.mob.body_armor);
        self.hub.send_about(
            id,
            play::set_equipment(self.ids.set_equipment, id, &[(6, armor)]),
        );
        self.refresh_mob(id);
    }

    /// Разослать метаданные моба заново (стрижка, рост).
    pub(super) fn refresh_mob(&self, id: i32) {
        let data = {
            let mobs = self.sim().mobs.lock().unwrap();
            mobs.get(&id).map(|e| self.mob_packets(id, &e.mob))
        };
        if let Some(d) = data.and_then(|p| p.into_iter().nth(2)) {
            self.hub.send_about(id, d);
        }
    }

    /// Синхронизируемые поля вида (`MobMeta`) после приручения/посадки.
    pub(super) fn refresh_mob_meta(&self, id: i32) {
        let fields = {
            let mobs = self.sim().mobs.lock().unwrap();
            mobs.get(&id)
                .map(|e| MobMeta::of(&e.mob).fields(e.mob.species, None))
        };
        if let Some(fields) = fields
            && !fields.is_empty()
        {
            self.hub
                .send_about(id, play::entity_meta(self.ids.set_entity_data, id, &fields));
        }
        self.refresh_mob(id);
    }

    /// `DATA_EFFECT_PARTICLES`/`DATA_EFFECT_AMBIENCE_ID` после правки эффектов.
    pub(super) fn refresh_mob_effects(&self, id: i32) {
        let effects = {
            let mobs = self.sim().mobs.lock().unwrap();
            let Some(e) = mobs.get(&id) else {
                return;
            };
            e.mob.effects.clone()
        };
        let (colors, ambient) = self.effect_particles(&effects);
        if let Some(&particle) = self
            .particle_types
            .lock()
            .unwrap()
            .get("minecraft:entity_effect")
        {
            self.hub.send_about(
                id,
                play::entity_meta(
                    self.ids.set_entity_data,
                    id,
                    &[
                        (10, play::Meta::Particles { particle, colors }),
                        (11, play::Meta::Bool(ambient)),
                    ],
                ),
            );
        }
        self.refresh_mob(id);
    }

    /// `FireworkRocketEntity.dealExplosionDamage` по мобу: урон `fireworks`,
    /// анимация, метаданные и звук.
    pub(super) fn firework_hurt_mob(
        &self,
        id: i32,
        damage: f32,
        pos: [f64; 3],
        owner: Option<Uuid>,
    ) {
        let (sound, volume, baby, source, died) = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let Some(e) = mobs.get_mut(&id) else {
                return;
            };
            let died = crate::mobs::hurt(
                &mut e.mob,
                damage,
                crate::mobs::Source::at(pos, owner.map(|u| u.as_u128())),
                0.0,
            ) == Some(true);
            (
                e.mob.sound(if died { "death" } else { "hurt" }),
                e.mob.volume(),
                e.mob.is_baby(),
                sound_source(e.mob.species),
                died,
            )
        };
        self.hub
            .send_about(id, play::hurt_animation(self.ids.hurt_animation, id, 0.0));
        self.refresh_mob(id);
        self.play_sound(None, &sound, source, pos, volume, mob_pitch(baby));
        self.emit_vibration(pos, "minecraft:entity_damage");
        if died {
            self.emit_vibration(pos, "minecraft:entity_die");
        }
    }

    /// Поведение животных поверх ИИ: яйца куриц и взросление детёнышей.
    pub(super) fn tick_animals(&self) {
        let simulated = self.simulated_set();
        if simulated.is_empty()
            && self.hub.players.lock().unwrap().is_empty()
            && self.sim().forced.lock().unwrap().is_empty()
        {
            return;
        }
        let mut eggs = Vec::new();
        let mut grown = Vec::new();
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            for (&id, e) in mobs.iter_mut() {
                let m = &mut e.mob;
                if !m.alive() {
                    continue;
                }
                // Вне симуляции животное не стареет и не несётся.
                if !simulated.is_empty()
                    && !simulated.contains(&(
                        (m.pos[0].floor() as i32) >> 4,
                        (m.pos[2].floor() as i32) >> 4,
                    ))
                {
                    continue;
                }
                if m.age == -1 {
                    grown.push(id);
                }
                // `Chicken.aiStep`: яйцо раз в 6000–11999 тиков.
                if let Some(item) = m.tick_chicken_egg() {
                    eggs.push((m.pos, m.uuid, item));
                }
            }
        }
        for (pos, source, item) in eggs {
            let Some(egg) = self.item_id(item) else {
                continue;
            };
            self.drop_item(pos, [0.0; 3], Stack::new(egg, 1), items::BLOCK_DELAY);
            self.play_sound(
                None,
                "minecraft:entity.chicken.egg",
                crate::sounds::NEUTRAL,
                pos,
                1.0,
                mob_pitch(false),
            );
            self.emit_vibration_from(pos, "minecraft:entity_place", Uuid::from_u128(source));
        }
        for id in grown {
            self.refresh_mob(id);
        }
    }

    /// `BreakDoorGoal`: дверь сломана — обе половины, `block_update` зрителям,
    /// звук удара (`levelEvent 1021`) и частицы разрушения (`2001`).
    fn break_mob_door(&self, pos: [i32; 3]) {
        let Some(state) = self.block(pos) else {
            return;
        };
        let name = self.state_name(state).to_owned();
        if !name.ends_with("_door") {
            return;
        }
        let Some(offset) = self.survival.placement.partner(state) else {
            return;
        };
        let other = [pos[0] + offset[0], pos[1] + offset[1], pos[2] + offset[2]];
        let Some(air) = self.survival.block_defaults.get("minecraft:air").copied() else {
            return;
        };
        let mut changed = vec![(pos, state)];
        if let Some(s) = self.block(other)
            && self.survival.placement.name(s) == Some(name.as_str())
        {
            changed.push((other, s));
        }
        let _edit = self.world_edit.lock().unwrap();
        for (p, _) in changed {
            self.set_block(p, air);
            self.hub.send(
                None,
                play::block_update(self.ids.block_update, p, air as i32),
            );
        }
        // Ваниль: `levelEvent 2001` только в точке `removeBlock` (верхняя
        // половина), вторая убирается `updateShape`.
        self.hub.send(
            None,
            play::level_event(self.ids.level_event, 2001, pos, state as i32, false),
        );
        self.hub.send(
            None,
            play::level_event(self.ids.level_event, 1021, pos, 0, false),
        );
    }

    /// События целей за тик ([`mb::goals::Out`]): пары, еда овцы, зов на обидчика.
    fn apply_mob_outs(&self, outs: Vec<(i32, mb::goals::Out)>) {
        use mb::goals::Out;
        let mut births = Vec::new();
        for (id, out) in outs {
            match out {
                // `Animal.spawnChildFromBreeding`: оба на 5 минут без любви,
                // детёныш на месте того, у кого сработала цель.
                Out::Breed(partner) => {
                    let mut mobs = self.sim().mobs.lock().unwrap();
                    let ready =
                        |e: Option<&MobEntry>| e.is_some_and(|e| e.mob.alive() && e.mob.love > 0);
                    if !ready(mobs.get(&id)) || !ready(mobs.get(&partner)) {
                        continue;
                    }
                    let cause = {
                        let mut causes = self.love_cause.lock().unwrap();
                        let cause = causes.remove(&id).or_else(|| causes.get(&partner).copied());
                        causes.remove(&partner);
                        cause
                    };
                    let mut at = None;
                    for k in [id, partner] {
                        if let Some(e) = mobs.get_mut(&k) {
                            e.mob.love = 0;
                            e.mob.age = 6000;
                            // `Frog.spawnChildFromBreeding`: ребёнок не спавнится,
                            // лягушка получает `IS_PREGNANT` и позже мечет икру.
                            if k == id && e.mob.species == Species::Frog {
                                e.mob.frog_pregnant = true;
                            }
                            at.get_or_insert((e.mob.species, e.mob.pos));
                        }
                    }
                    if let Some((species, pos)) = at
                        && species != Species::Frog
                    {
                        births.push((species, pos, id, partner, cause));
                    }
                }
                // `Creeper.tick`: шипение и игровое событие `prime_fuse`.
                Out::Primed => {
                    let pos = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.pos);
                    if let Some(pos) = pos {
                        self.play_sound(
                            None,
                            "minecraft:entity.creeper.primed",
                            crate::sounds::HOSTILE,
                            pos,
                            1.0,
                            0.5,
                        );
                        self.emit_vibration(pos, "minecraft:prime_fuse");
                    }
                }
                // Взрыв разобран в тике: моб уже убран.
                Out::Explode(_) => {}
                // `CubeMobMoveControl.tick` и `Slime.tick`: прыжок (`getSoundPitch`:
                // ×1.4 у маленького, ×0.8 у большого) и шлепок при приземлении.
                Out::CubeSound { jump } => {
                    let mob = self
                        .sim()
                        .mobs
                        .lock()
                        .unwrap()
                        .get(&id)
                        .map(|e| (e.mob.pos, e.mob.cube_size, e.mob.volume()));
                    let Some((pos, size, volume)) = mob else {
                        continue;
                    };
                    let small = if size <= 1 { "_small" } else { "" };
                    let r = (rand::random::<f32>() - rand::random::<f32>()) * 0.2 + 1.0;
                    let name = if jump {
                        format!("minecraft:entity.slime.jump{small}")
                    } else {
                        format!("minecraft:entity.slime.squish{small}")
                    };
                    let pitch = mb::cube::sound_pitch(jump, size, r);
                    self.play_sound(None, &name, crate::sounds::HOSTILE, pos, volume, pitch);
                    if !jump {
                        self.emit_vibration(pos, "minecraft:bounce");
                    }
                }
                Out::Shoot { target, power } => {
                    self.mob_shoot(id, Uuid::from_u128(target), power, false)
                }
                Out::ShootCrossbow { target } => {
                    self.mob_shoot(id, Uuid::from_u128(target), 1.0, true)
                }
                Out::LlamaSpit { target } => self.mob_llama_spit(id, Uuid::from_u128(target)),
                Out::LlamaJoinCaravan { head } => self.llama_join_caravan(id, head),
                Out::LlamaLeaveCaravan { head } => self.llama_leave_caravan(id, head),
                Out::Reinforce { attacker } => {
                    self.zombie_reinforcements(id, Uuid::from_u128(attacker))
                }
                Out::Pickup { item } => self.mob_pickup(id, item),
                // `CatRelaxOnOwnerGoal.stop`: утренний подарок из
                // `gameplay/cat_morning_gift` после случайного телепорта.
                Out::CatMorningGift => self.cat_morning_gift(id),
                // `LongDistancePatrolGoal.tick`: спутники лидера в 16 блоках
                // (`getBoundingBox().inflate(16)`) получают его точку пути.
                Out::PatrolTarget(to) => self.share_patrol_target(id, to),
                Out::RaiderShout { target, attacking } => self.raider_shout(id, target, attacking),
                Out::RaiderAmbient => self.raider_ambient(id),
                Out::RaidRecruit => self.raid_recruit(id),
                Out::RaiderCelebrate => self.raider_celebrate(id),
                Out::RaidBannerPickup(item) => self.raid_banner_pickup(id, item),
                Out::BlazeFireball { target } => {
                    self.mob_blaze_fireball(id, Uuid::from_u128(target))
                }
                Out::GhastWarn => {
                    let pos = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.pos);
                    if let Some(pos) = pos {
                        let at = [
                            pos[0].floor() as i32,
                            pos[1].floor() as i32,
                            pos[2].floor() as i32,
                        ];
                        self.hub.send(
                            None,
                            play::level_event(self.ids.level_event, 1015, at, 0, false),
                        );
                    }
                }
                Out::GhastFireball { target } => {
                    self.mob_ghast_fireball(id, Uuid::from_u128(target))
                }
                Out::ShulkerBullet { target } => {
                    self.mob_shulker_bullet(id, Uuid::from_u128(target))
                }
                Out::BreezeWindCharge { target } => {
                    self.mob_breeze_wind_charge(id, Uuid::from_u128(target))
                }
                // `BreezeAi.SlideToTargetSink.start`: звук скольжения.
                Out::BreezeSlide => {
                    let pos = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.pos);
                    if let Some(pos) = pos {
                        self.play_sound(
                            None,
                            "minecraft:entity.breeze.slide",
                            crate::sounds::HOSTILE,
                            pos,
                            1.0,
                            1.0,
                        );
                    }
                }
                // `Breeze.tick`: 1 частица блока в наземных позах, 20 в слайде.
                Out::BreezeGroundParticles(count) => {
                    self.breeze_ground_particles(id, count);
                }
                // `Breeze.emitJumpTrailParticles`: след из 3 частиц.
                Out::BreezeJumpTrail => self.breeze_jump_trail(id),
                // `Breeze.playWhirlSound`: звук вихря раз в 1..=80 тиков.
                Out::BreezeWhirl => self.breeze_whirl(id),
                // `Phantom.PhantomAttackStrategyGoal.tick`: звук пикирования.
                Out::PhantomSwoop => {
                    let data = self
                        .sim()
                        .mobs
                        .lock()
                        .unwrap()
                        .get(&id)
                        .map(|e| (e.mob.pos, e.mob.sound("swoop")));
                    if let Some((pos, sound)) = data {
                        self.play_sound(
                            None,
                            &sound,
                            crate::sounds::HOSTILE,
                            pos,
                            10.0,
                            0.95 + rand::random::<f32>() * 0.1,
                        );
                    }
                }
                // `Phantom.PhantomSweepAttackGoal.tick`: укус (`levelEvent 1039`).
                Out::PhantomBite => {
                    let pos = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.pos);
                    if let Some(pos) = pos {
                        let at = [
                            pos[0].floor() as i32,
                            pos[1].floor() as i32,
                            pos[2].floor() as i32,
                        ];
                        self.hub.send(
                            None,
                            play::level_event(self.ids.level_event, 1039, at, 0, false),
                        );
                    }
                }
                // `Phantom.PhantomSweepAttackGoal`: `Cat.hiss()` у кошки в
                // 16 блоках от пикирующего фантома.
                Out::CatHiss(cat_id) => {
                    let data = self
                        .sim()
                        .mobs
                        .lock()
                        .unwrap()
                        .get(&cat_id)
                        .map(|e| (e.mob.pos, e.mob.sound("hiss")));
                    if let Some((pos, sound)) = data {
                        self.play_sound(None, &sound, crate::sounds::NEUTRAL, pos, 0.6, 1.0);
                    }
                }
                // `Armadillo`: звуки roll/land/unroll_*.
                Out::ArmadilloSound(name) => {
                    let pos = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.pos);
                    if let Some(pos) = pos {
                        self.play_sound(None, name, crate::sounds::NEUTRAL, pos, 1.0, 1.0);
                    }
                }
                // `Armadillo.customServerAiStep`: подарок из `armadillo_shed`.
                Out::GoatSound(name) => {
                    let pos = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.pos);
                    if let Some(pos) = pos {
                        self.play_sound(None, name, crate::sounds::NEUTRAL, pos, 1.0, 1.0);
                    }
                }
                Out::FrogTongue(uuid) => {
                    let mut mobs = self.sim().mobs.lock().unwrap();
                    let target = uuid.and_then(|u| {
                        mobs.iter()
                            .find(|(_, other)| other.mob.uuid == u)
                            .map(|(&other_id, _)| other_id)
                    });
                    if let Some(e) = mobs.get_mut(&id) {
                        e.mob.frog_tongue_target = target.unwrap_or(-1);
                    }
                }
                Out::SnifferDig => {
                    let pos = {
                        let mut mobs = self.sim().mobs.lock().unwrap();
                        let Some(e) = mobs.get_mut(&id) else {
                            continue;
                        };
                        let pos = e.mob.pos;
                        let dig = [
                            pos[0].floor() as i32,
                            pos[1].floor() as i32 - 1,
                            pos[2].floor() as i32,
                        ];
                        crate::mobs::remember_sniff(&mut e.mob, dig);
                        pos
                    };
                    let name = if rand::random::<bool>() {
                        "minecraft:torchflower_seeds"
                    } else {
                        "minecraft:pitcher_pod"
                    };
                    if let Some(item) = self.item_id(name) {
                        let vel = [
                            (rand::random::<f64>() - rand::random::<f64>()) * 0.1,
                            0.15,
                            (rand::random::<f64>() - rand::random::<f64>()) * 0.1,
                        ];
                        self.drop_item(
                            [pos[0], pos[1] + 0.5, pos[2]],
                            vel,
                            Stack::new(item, 1),
                            items::BLOCK_DELAY,
                        );
                    }
                    self.play_sound(
                        None,
                        "minecraft:entity.sniffer.drop_seed",
                        crate::sounds::NEUTRAL,
                        pos,
                        1.0,
                        1.0,
                    );
                }
                Out::HorseStand => {
                    let pos = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.pos);
                    if let Some(pos) = pos {
                        self.play_sound(
                            None,
                            "minecraft:entity.horse.angry",
                            crate::sounds::NEUTRAL,
                            pos,
                            1.0,
                            1.0,
                        );
                    }
                }
                Out::SnifferHappy => {
                    let pos = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.pos);
                    if let Some(pos) = pos {
                        self.play_sound(
                            None,
                            "minecraft:entity.sniffer.happy",
                            crate::sounds::NEUTRAL,
                            pos,
                            1.0,
                            1.0,
                        );
                    }
                }
                Out::TurtleEgg(at) => {
                    if let Some(&egg) = self.survival.block_defaults.get("minecraft:turtle_egg")
                        && self
                            .block(at)
                            .is_some_and(|s| self.state_name(s) == "minecraft:air")
                    {
                        // `TurtleLayEggGoal`: `EGGS = random.nextInt(4) + 1`.
                        let eggs = 1 + rand::random::<u32>() % 4;
                        let state = self
                            .survival
                            .placement
                            .with_prop(egg, "eggs", &eggs.to_string())
                            .unwrap_or(egg);
                        self.set_block(at, state);
                        self.hub.send(
                            None,
                            play::block_update(self.ids.block_update, at, state as i32),
                        );
                    }
                }
                // `AllayAi.GoAndGiveItemsToTarget`: бросаем всё, кроме
                // предмета в руке, в сторону блока нот или игрока.
                Out::AllayThrow(target) => {
                    let (pos, thrown) = {
                        let mut mobs = self.sim().mobs.lock().unwrap();
                        let Some(e) = mobs.get_mut(&id) else {
                            continue;
                        };
                        if e.mob.species != Species::Allay {
                            continue;
                        }
                        let Some(held) = e.mob.equipment[0] else {
                            continue;
                        };
                        if held.count <= 1 {
                            continue;
                        }
                        e.mob.equipment[0] = Some(Stack { count: 1, ..held });
                        (
                            e.mob.pos,
                            Stack {
                                count: held.count - 1,
                                ..held
                            },
                        )
                    };
                    let d = [target[0] - pos[0], target[1] - pos[1], target[2] - pos[2]];
                    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(1.0e-4);
                    self.drop_item(
                        [pos[0], pos[1] + 0.5, pos[2]],
                        [d[0] / len * 0.5, d[1] / len * 0.5 + 0.1, d[2] / len * 0.5],
                        thrown,
                        Duration::from_millis(500),
                    );
                    let pitch = crate::mobs::ALLAY_THROW_PITCHES
                        [rand::random::<usize>() % crate::mobs::ALLAY_THROW_PITCHES.len()];
                    self.play_sound(
                        None,
                        "minecraft:entity.allay.item_thrown",
                        crate::sounds::NEUTRAL,
                        pos,
                        0.25,
                        pitch,
                    );
                    self.refresh_mob(id);
                }
                // `Allay.pickUpItem` → `InventoryCarrier.pickUpItem`: стопка
                // того же вида уходит в единственный слот (до max stack),
                // остаток остаётся на земле.
                Out::AllayPickup(gid) => {
                    let stack = {
                        let dropped = self.sim().dropped.lock().unwrap();
                        dropped.get(&gid).map(|d| d.stack)
                    };
                    let Some(stack) = stack else {
                        continue;
                    };
                    let max = self.max_stack(stack.item);
                    let added = {
                        let mut mobs = self.sim().mobs.lock().unwrap();
                        let Some(e) = mobs.get_mut(&id) else {
                            continue;
                        };
                        if e.mob.species != Species::Allay {
                            continue;
                        }
                        let Some(held) = e.mob.equipment[0] else {
                            continue;
                        };
                        if !held.same_kind(&stack) {
                            continue;
                        }
                        let take = (max - held.count).min(stack.count);
                        if take <= 0 {
                            continue;
                        }
                        e.mob.equipment[0] = Some(Stack {
                            count: held.count + take,
                            ..held
                        });
                        take
                    };
                    if added == stack.count {
                        self.sim().dropped.lock().unwrap().remove(&gid);
                        self.mark_drops_dirty();
                        self.hub.remove_tracked(&[gid]);
                    } else {
                        let mut dropped = self.sim().dropped.lock().unwrap();
                        if let Some(d) = dropped.get_mut(&gid) {
                            d.stack.count -= added;
                            let stack = d.stack;
                            drop(dropped);
                            self.hub.send_about(
                                gid,
                                chunkwake_protocol::inventory::set_entity_item(
                                    self.ids.set_entity_data,
                                    gid,
                                    Some(stack),
                                ),
                            );
                        }
                    }
                    self.refresh_mob(id);
                }
                Out::AgeLockParticle { locked, pos } => {
                    let name = if locked {
                        "minecraft:pause_mob_growth"
                    } else {
                        "minecraft:reset_mob_growth"
                    };
                    if let Some(particle) = self.particle_id(name) {
                        self.hub.send(
                            None,
                            play::level_particles(
                                self.ids.level_particles,
                                particle,
                                false,
                                pos,
                                [0.0; 3],
                                0.0,
                                1,
                            ),
                        );
                    }
                }
                Out::TadpoleGrow => {
                    let pos = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.pos);
                    if let Some(pos) = pos {
                        // `Frog.finalizeSpawn(CONVERSION)` ->
                        // `VariantUtils.selectVariantToSpawn` по тегам биома.
                        let variant = self.biome_name_at(pos.map(|v| v.floor() as i32)).map_or(
                            crate::mobs::FROG_TEMPERATE,
                            |name| {
                                let cold = self
                                    .survival
                                    .biome_tags
                                    .get("minecraft:spawns_cold_variant_frogs")
                                    .is_some_and(|tag| tag.contains(name.as_str()));
                                let warm = self
                                    .survival
                                    .biome_tags
                                    .get("minecraft:spawns_warm_variant_frogs")
                                    .is_some_and(|tag| tag.contains(name.as_str()));
                                crate::mobs::frog_variant_for_biome(cold, warm)
                            },
                        );
                        self.spawn_mob_with(
                            Species::Frog,
                            pos,
                            0.0,
                            false,
                            Some("CONVERSION"),
                            |m| {
                                m.frog_variant = variant;
                                m.persistent = true;
                            },
                        );
                        self.remove_entity(id);
                    }
                }
                // `SkeletonTrapGoal.tick`: молния, скелет-всадник и ещё три
                // лошади; всадники пока не поддерживаются — спавним скелета.
                Out::SkeletonTrap => {
                    let pos = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.pos);
                    if let Some(pos) = pos {
                        // `SkeletonHorseTrapTriggerGoal`: визуальная молния и три
                        // оседланных скелетами скелет-лошади рядом с ловушкой.
                        self.summon_visual_lightning(pos);
                        for i in 0..3 {
                            let at = [pos[0] + f64::from(3 - i) * 0.5, pos[1], pos[2]];
                            let Some(horse) = self.spawn_mob(
                                Species::SkeletonHorse,
                                at,
                                0.0,
                                false,
                                Some("TRAP"),
                            ) else {
                                continue;
                            };
                            if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&horse) {
                                e.mob.tamed = true;
                                e.mob.persistent = true;
                            }
                            let Some(rider) =
                                self.spawn_mob(Species::Skeleton, at, 0.0, false, Some("JOCKEY"))
                            else {
                                continue;
                            };
                            if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&rider) {
                                e.set_vehicle(Some(horse));
                                e.mob.persistent = true;
                            }
                            self.hub.send_about(
                                horse,
                                play::set_passengers(self.ids.set_passengers, horse, &[rider]),
                            );
                        }
                        self.refresh_mob_meta(id);
                    }
                }
                Out::TurtleGrow => {
                    if self.vars.flag("mob_drops") {
                        let pos = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.pos);
                        if let Some(pos) = pos
                            && let Some(scute) = self.item_id("minecraft:turtle_scute")
                        {
                            let vel = [
                                (rand::random::<f64>() - rand::random::<f64>()) * 0.1,
                                rand::random::<f64>() * 0.05,
                                (rand::random::<f64>() - rand::random::<f64>()) * 0.1,
                            ];
                            self.drop_item(
                                [pos[0], pos[1] + 0.5, pos[2]],
                                vel,
                                Stack::new(scute, 1),
                                items::BLOCK_DELAY,
                            );
                        }
                    }
                }
                Out::ArmadilloScute => {
                    let pos = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.pos);
                    if let Some(pos) = pos
                        && let Some(scute) = self.item_id("minecraft:armadillo_scute")
                    {
                        let vel = [
                            (rand::random::<f64>() - rand::random::<f64>()) * 0.1,
                            rand::random::<f64>() * 0.05,
                            (rand::random::<f64>() - rand::random::<f64>()) * 0.1,
                        ];
                        self.drop_item(
                            [pos[0], pos[1] + 0.5, pos[2]],
                            vel,
                            Stack::new(scute, 1),
                            items::BLOCK_DELAY,
                        );
                        let pitch = 1.0 + (rand::random::<f32>() - rand::random::<f32>()) * 0.2;
                        self.play_sound(
                            None,
                            "minecraft:entity.armadillo.scute_drop",
                            crate::sounds::NEUTRAL,
                            pos,
                            1.0,
                            pitch,
                        );
                    }
                }
                // `ArmadilloBallUp.tick`: выглядывание из шара.
                Out::ArmadilloPeek => {
                    self.hub
                        .send_about(id, inv::entity_event(self.ids.entity_event, id, 64));
                }
                // `Panda.aiStep`: первый тик чихания — звук pre_sneeze.
                Out::PandaPreSneeze => {
                    let pos = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.pos);
                    if let Some(pos) = pos {
                        self.play_sound(
                            None,
                            "minecraft:entity.panda.pre_sneeze",
                            crate::sounds::NEUTRAL,
                            pos,
                            1.0,
                            1.0,
                        );
                    }
                }
                // `Panda.afterSneeze`: частица у носа, звук, прыжки взрослых
                // панд в 10 блоках и редкий дроп слизи (1/700).
                Out::PandaSneeze => {
                    let pos = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.pos);
                    let Some(pos) = pos else {
                        continue;
                    };
                    if let Some(particle) = self.particle_id("minecraft:sneeze") {
                        self.hub.send(
                            None,
                            play::level_particles(
                                self.ids.level_particles,
                                particle,
                                false,
                                [pos[0], pos[1] + 1.0, pos[2]],
                                [0.0; 3],
                                0.0,
                                1,
                            ),
                        );
                    }
                    self.play_sound(
                        None,
                        "minecraft:entity.panda.sneeze",
                        crate::sounds::NEUTRAL,
                        pos,
                        1.0,
                        1.0,
                    );
                    {
                        let mut mobs = self.sim().mobs.lock().unwrap();
                        for e in mobs.values_mut() {
                            let d2 = (e.mob.pos[0] - pos[0]).powi(2)
                                + (e.mob.pos[1] - pos[1]).powi(2)
                                + (e.mob.pos[2] - pos[2]).powi(2);
                            if e.mob.species == Species::Panda
                                && e.mob.alive()
                                && !e.mob.is_baby()
                                && e.mob.on_ground
                                && !e.mob.in_water
                                && e.mob.panda_can_act()
                                && d2 <= 100.0
                            {
                                e.mob.jump = true;
                            }
                        }
                    }
                    if self.vars.flag("mob_drops")
                        && rand::random::<u32>().is_multiple_of(700)
                        && let Some(slime) = self.item_id("minecraft:slime_ball")
                    {
                        let vel = [
                            (rand::random::<f64>() - rand::random::<f64>()) * 0.1,
                            rand::random::<f64>() * 0.05,
                            (rand::random::<f64>() - rand::random::<f64>()) * 0.1,
                        ];
                        self.drop_item(
                            [pos[0], pos[1] + 0.5, pos[2]],
                            vel,
                            Stack::new(slime, 1),
                            items::BLOCK_DELAY,
                        );
                    }
                }
                // `Goat.dropHorn`: таран блока из `#minecraft:snaps_goat_horn`
                // снимает рог и роняет `goat_horn` с инструментом.
                Out::GoatHornBreak => {
                    let data = self
                        .sim()
                        .mobs
                        .lock()
                        .unwrap()
                        .get(&id)
                        .map(|e| (e.mob.pos, e.mob.vel, e.mob.is_baby(), e.mob.goat_screaming));
                    let Some((pos, vel, baby, screaming)) = data else {
                        continue;
                    };
                    if baby {
                        continue;
                    }
                    let len = (vel[0] * vel[0] + vel[2] * vel[2]).sqrt();
                    if len < 1e-6 {
                        continue;
                    }
                    let front = [
                        (pos[0] + vel[0] / len).floor() as i32,
                        pos[1].floor() as i32,
                        (pos[2] + vel[2] / len).floor() as i32,
                    ];
                    let tag = self.survival.block_tags.get("minecraft:snaps_goat_horn");
                    let snaps = |p: [i32; 3]| {
                        self.block(p)
                            .is_some_and(|s| tag.is_some_and(|t| t.contains(self.state_name(s))))
                    };
                    if !snaps(front) && !snaps([front[0], front[1] + 1, front[2]]) {
                        continue;
                    }
                    let removed = {
                        let mut mobs = self.sim().mobs.lock().unwrap();
                        mobs.get_mut(&id)
                            .is_some_and(|e| mb::goat_remove_horn(&mut e.mob))
                    };
                    if !removed {
                        continue;
                    }
                    let names: &[&str] = if screaming {
                        &mb::SCREAMING_GOAT_HORNS
                    } else {
                        &mb::REGULAR_GOAT_HORNS
                    };
                    let name = names[rand::random::<usize>() % names.len()];
                    let Some(instrument) = chunkwake_protocol::components::instrument_id(name)
                    else {
                        continue;
                    };
                    let Some(item) = self.item_id("minecraft:goat_horn") else {
                        continue;
                    };
                    let extra = chunkwake_protocol::components::intern(
                        chunkwake_protocol::components::Extra {
                            instrument: Some(instrument),
                            ..Default::default()
                        },
                    );
                    let stack = Stack {
                        item,
                        count: 1,
                        damage: 0,
                        extra,
                    };
                    let v = [
                        (rand::random::<f64>() - rand::random::<f64>()) * 0.2,
                        0.3 + rand::random::<f64>() * 0.4,
                        (rand::random::<f64>() - rand::random::<f64>()) * 0.2,
                    ];
                    self.drop_item([pos[0], pos[1] + 0.5, pos[2]], v, stack, items::BLOCK_DELAY);
                    self.play_sound(
                        None,
                        "minecraft:entity.goat.horn_break",
                        crate::sounds::NEUTRAL,
                        pos,
                        1.0,
                        1.0,
                    );
                    self.refresh_mob_meta(id);
                }
                Out::GuardianTarget { target } => {
                    self.mob_guardian_target(id, target.map(Uuid::from_u128))
                }
                Out::GuardianBeam { target } => self.mob_guardian_beam(id, Uuid::from_u128(target)),
                Out::PiglinBarter => self.mob_piglin_barter(id),
                Out::PiglinHunt { target } => self.mob_piglin_hunt(id, target),
                Out::Snowball { target } => self.mob_snowball(id, Uuid::from_u128(target)),
                Out::EvokerFang { pos, warmup } => self.mob_evoker_fang(id, pos, warmup),
                Out::EvokerWololo { target } => self.mob_evoker_wololo(target),
                Out::IllusionerMirror => self.mob_illusioner_mirror(id),
                Out::IllusionerBlindness { target } => self.mob_illusioner_blindness(target),
                Out::WitchThrow { target, potion } => {
                    self.mob_witch_throw(id, Uuid::from_u128(target), potion);
                }
                // `Ravager.post_tick`: стан кончился — звук рёва.
                Out::RavagerRoarStart => {
                    let pos = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.pos);
                    if let Some(pos) = pos {
                        self.play_sound(
                            None,
                            "minecraft:entity.ravager.roar",
                            crate::sounds::HOSTILE,
                            pos,
                            1.0,
                            1.0,
                        );
                    }
                }
                Out::RavagerRoar => self.mob_ravager_roar(id),
                Out::RavagerStunParticle => self.mob_ravager_stun_particle(id),
                Out::ShootSkull { target } => self.mob_shoot_skull(id, Uuid::from_u128(target)),
                Out::DragonBreath { target } => self.spawn_dragon_breath(Uuid::from_u128(target)),
                Out::DragonBreathAt(pos) => self.spawn_dragon_breath_cloud(pos),
                // `Pufferfish.tick`: звук раздувания/сдувания.
                Out::PufferSound { blow_up } => {
                    let pos = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.pos);
                    if let Some(pos) = pos {
                        self.play_sound(
                            None,
                            if blow_up {
                                "minecraft:entity.puffer_fish.blow_up"
                            } else {
                                "minecraft:entity.puffer_fish.blow_out"
                            },
                            crate::sounds::NEUTRAL,
                            pos,
                            1.0,
                            1.0,
                        );
                    }
                }
                // `Pufferfish.playerTouch`: урон `1 + puff` и яд.
                Out::PufferSting {
                    target,
                    damage,
                    poison,
                } => {
                    let target = Uuid::from_u128(target);
                    let pos = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.pos);
                    if let Some(pos) = pos {
                        self.mob_strike(Species::Pufferfish, Uuid::nil(), target, pos, damage);
                        if let Some(&effect) = self.survival.effects.get("minecraft:poison") {
                            self.push_control(
                                target,
                                Control::Effect {
                                    effect: crate::survival::Effect::plain(effect, 0, poison),
                                    force: false,
                                    command: false,
                                },
                            );
                        }
                        self.play_sound(
                            None,
                            "minecraft:entity.puffer_fish.sting",
                            crate::sounds::NEUTRAL,
                            pos,
                            1.0,
                            1.0,
                        );
                    }
                }
                // `DolphinSwimWithPlayerGoal.start/tick`: 100 тиков
                // `minecraft:dolphins_grace` плывущему игроку рядом.
                Out::DolphinGrace { target } => {
                    if let Some(&effect) = self.survival.effects.get("minecraft:dolphins_grace") {
                        self.push_control(
                            Uuid::from_u128(target),
                            Control::Effect {
                                effect: crate::survival::Effect::plain(effect, 0, 100),
                                force: false,
                                command: false,
                            },
                        );
                    }
                }
                // `EatBlockGoal.start`: анимация опущенной головы.
                Out::EatStart => self
                    .hub
                    .send_about(id, inv::entity_event(self.ids.entity_event, id, 10)),
                // `EatBlockGoal.tick`: трава ломается, дёрн становится землёй
                // (если `mob_griefing`); овца ест в любом случае (`Sheep.ate`).
                Out::Eat(pos, plant) => {
                    if self.vars.flag("mob_griefing") {
                        let to = if plant {
                            self.survival.block_defaults.get("minecraft:air").copied()
                        } else if self.is_grass(pos) {
                            self.survival.block_defaults.get("minecraft:dirt").copied()
                        } else {
                            None
                        };
                        if let Some(state) = to {
                            let _edit = self.world_edit.lock().unwrap();
                            self.set_block(pos, state);
                        }
                    }
                    if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&id)
                        && e.mob.species == Species::Sheep
                    {
                        e.mob.sheared = false;
                        if e.mob.is_baby() {
                            e.mob.age = (e.mob.age + 1200).min(0);
                        }
                    }
                    self.refresh_mob(id);
                }
                // `Rabbit.RaidGardenGoal`: откусить стадию моркови; `None` —
                // возраст 0, блок становится воздухом.
                Out::RabbitRaid { pos, age } => {
                    let Some(state) = self.block(pos) else {
                        continue;
                    };
                    if self.state_name(state) != "minecraft:carrots" {
                        continue;
                    }
                    let next = match age {
                        Some(age) => {
                            self.survival
                                .placement
                                .with_prop(state, "age", &age.to_string())
                        }
                        None => self.survival.block_defaults.get("minecraft:air").copied(),
                    };
                    if let Some(next) = next {
                        let edit = self.world_edit.lock().unwrap();
                        self.set_block(pos, next);
                        drop(edit);
                    }
                    self.hub.send(
                        None,
                        play::level_event(self.ids.level_event, 2001, pos, state as i32, false),
                    );
                    self.emit_vibration(
                        [
                            f64::from(pos[0]) + 0.5,
                            f64::from(pos[1]) + 0.5,
                            f64::from(pos[2]) + 0.5,
                        ],
                        "minecraft:block_change",
                    );
                }
                // `Fox.FoxEatBerriesGoal`: сорвать спелый куст (`age >= 2`)
                // или светящиеся ягоды с пещерной лианы.
                Out::FoxEatBerries {
                    pos,
                    glow,
                    count,
                    mouth,
                } => {
                    let Some(state) = self.block(pos) else {
                        continue;
                    };
                    let name = self.state_name(state);
                    let pl = &self.survival.placement;
                    if glow
                        && matches!(name, "minecraft:cave_vines" | "minecraft:cave_vines_plant")
                        && pl.prop(state, "berries") == Some("true")
                        && let Some(next) = pl.with_prop(state, "berries", "false")
                    {
                        let edit = self.world_edit.lock().unwrap();
                        self.set_block(pos, next);
                        drop(edit);
                        if let Some(item) = self.item_id("minecraft:glow_berries")
                            && count > 0
                        {
                            let at = [
                                f64::from(pos[0]) + 0.5,
                                f64::from(pos[1]) + 1.01,
                                f64::from(pos[2]) + 0.5,
                            ];
                            self.drop_item(
                                at,
                                [0.0, 0.1, 0.0],
                                Stack::new(item, count),
                                items::BLOCK_DELAY,
                            );
                        }
                        self.play_sound(
                            None,
                            "minecraft:block.cave_vines.pick_berries",
                            crate::sounds::BLOCKS,
                            [
                                f64::from(pos[0]) + 0.5,
                                f64::from(pos[1]) + 0.5,
                                f64::from(pos[2]) + 0.5,
                            ],
                            1.0,
                            0.8 + rand::random::<f32>() * 0.4,
                        );
                    } else if name == "minecraft:sweet_berry_bush"
                        && let Some(age) = pl.prop(state, "age").and_then(|v| v.parse::<u8>().ok())
                        && age >= 2
                        && let Some(next) = pl.with_prop(state, "age", "1")
                    {
                        let edit = self.world_edit.lock().unwrap();
                        self.set_block(pos, next);
                        drop(edit);
                        if let Some(item) = self.item_id("minecraft:sweet_berries") {
                            if mouth {
                                let mut mobs = self.sim().mobs.lock().unwrap();
                                if let Some(e) = mobs.get_mut(&id)
                                    && e.mob.equipment[0].is_none()
                                {
                                    e.mob.equipment[0] = Some(Stack::new(item, 1));
                                }
                            }
                            if count > 0 {
                                let at = [
                                    f64::from(pos[0]) + 0.5,
                                    f64::from(pos[1]) + 1.01,
                                    f64::from(pos[2]) + 0.5,
                                ];
                                self.drop_item(
                                    at,
                                    [0.0, 0.1, 0.0],
                                    Stack::new(item, count),
                                    items::BLOCK_DELAY,
                                );
                            }
                            if mouth {
                                self.refresh_mob(id);
                            }
                        }
                        self.play_sound(
                            None,
                            "minecraft:block.sweet_berry_bush.pick_berries",
                            crate::sounds::BLOCKS,
                            [
                                f64::from(pos[0]) + 0.5,
                                f64::from(pos[1]) + 0.5,
                                f64::from(pos[2]) + 0.5,
                            ],
                            1.0,
                            1.0,
                        );
                    }
                    self.emit_vibration(
                        [
                            f64::from(pos[0]) + 0.5,
                            f64::from(pos[1]) + 0.5,
                            f64::from(pos[2]) + 0.5,
                        ],
                        "minecraft:block_change",
                    );
                }
                // `Fox.DefendTrustedTargetGoal.start`: рычание.
                Out::FoxAggro => {
                    let pos = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.pos);
                    if let Some(pos) = pos {
                        self.play_sound(
                            None,
                            "minecraft:entity.fox.aggro",
                            crate::sounds::NEUTRAL,
                            pos,
                            1.0,
                            1.0,
                        );
                    }
                }
                // `Fox.FoxEatBerriesGoal.tick`: принюхивание на пути к кусту.
                Out::FoxSniff => {
                    let data = self
                        .sim()
                        .mobs
                        .lock()
                        .unwrap()
                        .get(&id)
                        .map(|e| (e.mob.pos, e.mob.sound("sniff"), e.mob.species));
                    if let Some((pos, sound, species)) = data {
                        self.play_sound(None, &sound, sound_source(species), pos, 1.0, 1.0);
                    }
                }
                // `BreakDoorGoal.tick`: звук удара по деревянной двери и взмах.
                Out::DoorHit(pos) => {
                    self.hub.send(
                        None,
                        play::level_event(self.ids.level_event, 1019, pos, 0, false),
                    );
                    self.hub.send_about(
                        id,
                        play::swing_animation(self.ids.swing_animation, id, 0, 1, 6),
                    );
                    self.emit_vibration(
                        [
                            pos[0] as f64 + 0.5,
                            pos[1] as f64 + 0.5,
                            pos[2] as f64 + 0.5,
                        ],
                        "minecraft:entity_action",
                    );
                }
                // `Level.destroyBlockProgress`: сетка ломания у зрителей.
                Out::DoorBreakProgress { pos, progress } => {
                    self.hub.send(
                        None,
                        play::block_destruction(
                            self.ids.block_destruction,
                            id,
                            pos,
                            progress as i8,
                        ),
                    );
                }
                Out::DoorBroken(pos) => {
                    self.emit_vibration(
                        [
                            pos[0] as f64 + 0.5,
                            pos[1] as f64 + 0.5,
                            pos[2] as f64 + 0.5,
                        ],
                        "minecraft:entity_action",
                    );
                    self.break_mob_door(pos);
                }
                // `HurtByTargetGoal.alertOthers`: свои того же вида рядом без цели.
                Out::Alert(attacker) => {
                    let mut mobs = self.sim().mobs.lock().unwrap();
                    let Some((species, pos)) = mobs.get(&id).map(|e| (e.mob.species, e.mob.pos))
                    else {
                        continue;
                    };
                    let r = species.follow_range();
                    for (&other, e) in mobs.iter_mut() {
                        let m = &mut e.mob;
                        if other != id
                            && m.species == species
                            && m.alive()
                            && m.target.is_none()
                            && (m.pos[0] - pos[0]).abs() < r + 1.0
                            && (m.pos[1] - pos[1]).abs() < 11.0
                            && (m.pos[2] - pos[2]).abs() < r + 1.0
                        {
                            m.target = Some(attacker);
                        }
                    }
                }
                // `ChargeAttack.start`: звук рывка (`SoundEvents.NAUTILUS_DASH` /
                // `ZOMBIE_NAUTILUS_DASH`, volume/pitch 1.0).
                Out::NautilusChargeSound { species } => {
                    let pos = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.pos);
                    if let Some(pos) = pos {
                        let sound = match species {
                            Species::Nautilus => "minecraft:entity.nautilus.dash",
                            Species::ZombieNautilus => "minecraft:entity.zombie_nautilus.dash",
                            _ => continue,
                        };
                        self.play_sound(None, sound, sound_source(species), pos, 1.0, 1.0);
                    }
                }
                // `ChargeAttack.dealDamageToTarget`/`dealKnockBack`.
                Out::NautilusChargeHit {
                    attacker,
                    victim,
                    player: _,
                    from,
                    yaw,
                    damage,
                    power,
                } => {
                    let species = self
                        .sim()
                        .mobs
                        .lock()
                        .unwrap()
                        .get(&id)
                        .map(|e| e.mob.species)
                        .unwrap_or(Species::Nautilus);
                    self.nautilus_charge_hit(NautilusHit {
                        attacker,
                        victim,
                        species,
                        from,
                        yaw,
                        attack: damage,
                        power,
                    });
                }
                Out::SulfurPrime => {
                    let pos = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.pos);
                    if let Some(pos) = pos {
                        self.play_sound(
                            None,
                            "minecraft:entity.tnt.primed",
                            crate::sounds::BLOCKS,
                            pos,
                            1.0,
                            1.0,
                        );
                        self.emit_vibration(pos, "minecraft:prime_fuse");
                    }
                }
                Out::SulfurExplode { power, fire } => {
                    if self.vars.flag("tnt_explodes") {
                        let pos = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.pos);
                        if let Some(pos) = pos {
                            self.explode_at(pos, power, fire, true);
                        }
                    }
                }
                Out::SulfurSound(kind) => {
                    let (pos, sound) = {
                        let mobs = self.sim().mobs.lock().unwrap();
                        let Some(e) = mobs.get(&id) else { continue };
                        let s = match kind {
                            0 => mb::sulfur::SULFUR_SOUND_ABSORB.to_owned(),
                            1 => mb::sulfur::SULFUR_SOUND_EJECT.to_owned(),
                            2 => e.mob.sulfur.sound.push_sound.clone(),
                            3 => e.mob.sulfur.sound.hit_sound.clone(),
                            _ => continue,
                        };
                        (e.mob.pos, s)
                    };
                    self.play_sound(None, &sound, crate::sounds::NEUTRAL, pos, 1.0, 1.0);
                }
                Out::SulfurContact { target, index } => {
                    let (from, contact_type, amount, attribute, cube_uuid) = {
                        let mobs = self.sim().mobs.lock().unwrap();
                        let Some(e) = mobs.get(&id) else { continue };
                        let Some(c) = e.mob.sulfur.contact_damage.get(index as usize) else {
                            continue;
                        };
                        (
                            e.mob.pos,
                            c.damage_type.clone(),
                            c.amount,
                            c.attribute_to_source,
                            e.mob.uuid,
                        )
                    };
                    if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&id) {
                        let _ = &mut *e;
                    }
                    self.sulfur_contact_damage(
                        cube_uuid,
                        from,
                        target,
                        &contact_type,
                        amount,
                        attribute,
                    );
                }
                // Обрабатывается в основном цикле до удаления сущности,
                // чтобы событие 20 ушло раньше `remove_entities`.
                Out::SilverfishMerge { .. } => {}
            }
        }
        for (species, pos, mother, father, cause) in births {
            // `Fox.FoxBreedGoal`: игрок, который свёл пару, становится
            // доверенным для обоих родителей.
            if species == Species::Turtle {
                let mut mobs = self.sim().mobs.lock().unwrap();
                if let Some(e) = mobs.get_mut(&mother) {
                    e.mob.turtle_has_egg = true;
                }
            }
            if species == Species::Fox
                && let Some(player) = cause
            {
                let mut mobs = self.sim().mobs.lock().unwrap();
                for parent in [mother, father] {
                    if let Some(e) = mobs.get_mut(&parent) {
                        e.mob.fox_trust(player.as_u128());
                    }
                }
            }
            // `Panda.getBreedOffspring`: гены ребёнка — от родителей.
            let panda_genes = if species == Species::Panda {
                let mobs = self.sim().mobs.lock().unwrap();
                let get = |id: i32| {
                    mobs.get(&id)
                        .map(|e| (e.mob.panda_main_gene, e.mob.panda_hidden_gene))
                };
                Some((get(mother), get(father)))
            } else {
                None
            };
            // `Goat.getBreedOffspring`: крик от случайного родителя или 2 %.
            let goat_screaming = if species == Species::Goat {
                let mobs = self.sim().mobs.lock().unwrap();
                let get = |id: i32| mobs.get(&id).map(|e| e.mob.goat_screaming);
                Some((get(mother), get(father)))
            } else {
                None
            };
            // `Llama.getBreedOffspring`: сила/вариант от родителей.
            let llama_genes = if matches!(species, Species::Llama | Species::TraderLlama) {
                let mobs = self.sim().mobs.lock().unwrap();
                let get = |id: i32| {
                    mobs.get(&id)
                        .map(|e| (e.mob.llama_strength, e.mob.llama_variant))
                };
                Some((get(mother), get(father)))
            } else {
                None
            };
            // `Horse.getBreedOffspring`: цвет и отметины от родителей.
            let horse_genes = if species == Species::Horse {
                let mobs = self.sim().mobs.lock().unwrap();
                let get = |id: i32| {
                    mobs.get(&id)
                        .map(|e| (e.mob.horse_variant, e.mob.horse_markings))
                };
                Some((get(mother), get(father)))
            } else {
                None
            };
            // `Cat`/`Wolf`/`Parrot.getBreedOffspring`: вариант от случайного
            // родителя; у кошки/волка ещё смешивается цвет ошейника и
            // наследуется владелец.
            let cat_genes = if species == Species::Cat {
                let mobs = self.sim().mobs.lock().unwrap();
                let get = |id: i32| {
                    mobs.get(&id).map(|e| {
                        (
                            e.mob.cat_variant,
                            e.mob.cat_collar,
                            e.mob.tamed,
                            e.mob.owner,
                        )
                    })
                };
                Some((get(mother), get(father)))
            } else {
                None
            };
            let wolf_genes = if species == Species::Wolf {
                let mobs = self.sim().mobs.lock().unwrap();
                let get = |id: i32| {
                    mobs.get(&id).map(|e| {
                        (
                            e.mob.wolf_variant,
                            e.mob.wolf_collar,
                            e.mob.tamed,
                            e.mob.owner,
                        )
                    })
                };
                Some((get(mother), get(father)))
            } else {
                None
            };
            let parrot_genes = if species == Species::Parrot {
                let mobs = self.sim().mobs.lock().unwrap();
                let get = |id: i32| mobs.get(&id).map(|e| e.mob.parrot_variant);
                Some((get(mother), get(father)))
            } else {
                None
            };
            // `Cow`/`Pig`/`Chicken.getBreedOffspring`: вариант от случайного
            // родителя.
            let farm_genes = if matches!(species, Species::Cow | Species::Pig | Species::Chicken) {
                let mobs = self.sim().mobs.lock().unwrap();
                let get = |id: i32| {
                    mobs.get(&id).map(|e| match species {
                        Species::Cow => e.mob.cow_variant,
                        Species::Pig => e.mob.pig_variant,
                        _ => e.mob.chicken_variant,
                    })
                };
                Some((get(mother), get(father)))
            } else {
                None
            };
            // `Nautilus.getBreedOffspring`: владелец матери уже в первом пакете детёныша.
            let nautilus_parent = if species == Species::Nautilus {
                self.sim()
                    .mobs
                    .lock()
                    .unwrap()
                    .get(&mother)
                    .map(|e| (e.mob.tamed, e.mob.owner))
            } else {
                None
            };
            let Some(child) = self.spawn_mob_with(species, pos, 0.0, true, Some("BREEDING"), |m| {
                if let Some((true, owner)) = nautilus_parent {
                    m.tamed = true;
                    m.owner = owner;
                }
            }) else {
                continue;
            };
            let horse_born = horse_genes.is_some();
            if let Some((Some(m), Some(f))) = horse_genes
                && let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&child)
            {
                let (variant, markings) = mb::horse_inherit(
                    m,
                    f,
                    [
                        rand::random(),
                        rand::random(),
                        rand::random(),
                        rand::random(),
                    ],
                );
                e.mob.horse_variant = variant;
                e.mob.horse_markings = markings;
            }
            if horse_born {
                self.refresh_mob(child);
            }
            if let Some((Some(m), Some(f))) = cat_genes {
                if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&child) {
                    e.mob.cat_variant = if rand::random::<bool>() { m.0 } else { f.0 };
                    if m.2 || f.2 {
                        e.mob.tamed = true;
                        e.mob.owner = m.3.or(f.3);
                        e.mob.cat_collar = mb::breed_collar_color(m.1, f.1, rand::random());
                    }
                }
                self.refresh_mob_meta(child);
            }
            if let Some((Some(m), Some(f))) = wolf_genes {
                if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&child) {
                    e.mob.wolf_variant = if rand::random::<bool>() { m.0 } else { f.0 };
                    if m.2 || f.2 {
                        e.mob.tamed = true;
                        e.mob.owner = m.3.or(f.3);
                        e.mob.wolf_collar = mb::breed_collar_color(m.1, f.1, rand::random());
                    }
                }
                self.refresh_mob_meta(child);
            }
            if let Some((Some(m), Some(f))) = parrot_genes {
                if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&child) {
                    e.mob.parrot_variant = if rand::random::<bool>() { m } else { f };
                }
                self.refresh_mob_meta(child);
            }
            if let Some((Some(m), Some(f))) = farm_genes {
                if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&child) {
                    let variant = if rand::random::<bool>() { m } else { f };
                    match species {
                        Species::Cow => e.mob.cow_variant = variant,
                        Species::Pig => e.mob.pig_variant = variant,
                        _ => e.mob.chicken_variant = variant,
                    }
                }
                self.refresh_mob_meta(child);
            }
            if let Some((Some(m), Some(f))) = panda_genes
                && let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&child)
            {
                mb::panda_inherit_genes(&mut e.mob, m, f);
            }
            if let Some((Some(m), Some(f))) = goat_screaming {
                let scream =
                    mb::goat_inherit_screaming(m, f, rand::random::<bool>, rand::random::<f64>);
                if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&child) {
                    e.mob.goat_screaming = scream;
                }
            }
            if let Some((Some(m), Some(f))) = llama_genes
                && let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&child)
            {
                mb::llama_inherit(&mut e.mob, m, f);
            }
            let mut xp = 1 + (rand::random::<u32>() % 7) as i32;
            let reply = self.sync_event(Event::Breed, || format!("{child} {mother} {father} {xp}"));
            match reply.as_deref().map(str::trim) {
                Some("c") => {
                    self.sim().mobs.lock().unwrap().remove(&child);
                    self.hub.remove_tracked(&[child]);
                    continue;
                }
                Some(v) => xp = v.parse().unwrap_or(xp),
                None => {}
            }
            if xp > 0 {
                self.spawn_orbs_with(pos, xp, crate::orbs::REASON_BREED, cause, None);
            }
            if let Some(cause) = cause {
                self.advancement_bred_animals(
                    cause,
                    species.name(),
                    species.name(),
                    species.name(),
                );
            }
        }
    }
}

/// `creature` у равнин — для плоского мира без климата.
const PLAINS_CREATURES: [(Species, u32, u32); 4] = [
    (Species::Sheep, 12, 4),
    (Species::Pig, 10, 4),
    (Species::Chicken, 10, 4),
    (Species::Cow, 8, 4),
];

/// `creature_world_gen_spawn_probability` по умолчанию.
const CREATURE_GEN_CHANCE: f32 = 0.1;

fn list_f64(t: Option<&Tag>) -> Vec<f64> {
    match t {
        Some(Tag::List(l)) => l
            .iter()
            .filter_map(|v| match v {
                Tag::Double(d) => Some(*d),
                Tag::Float(f) => Some(*f as f64),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// Моб в NBT сущности (`Entity.saveWithoutId` + `Animal`/`Sheep`/`Chicken`).
/// `equipment` (26.3): слот -> `ItemStack` только для непустых.
pub(super) fn equipment_to_nbt(m: &Mob, item_names: &[String]) -> Option<Tag> {
    let mut map = Compound::new();
    for (i, (slot, _)) in mb::EQUIPMENT_SLOTS.iter().enumerate() {
        let Some(s) = m.item(i) else { continue };
        let name = item_names
            .get(s.item as usize)
            .filter(|n| !n.is_empty())
            .map_or("minecraft:air", String::as_str);
        if let Some(c) = crate::stack_nbt::to_nbt(s, name) {
            map.insert((*slot).to_owned(), Tag::Compound(c));
        }
    }
    if let Some(s) = m.body_armor {
        let name = item_names
            .get(s.item as usize)
            .filter(|n| !n.is_empty())
            .map_or("minecraft:air", String::as_str);
        if let Some(c) = crate::stack_nbt::to_nbt(s, name) {
            map.insert("body".to_owned(), Tag::Compound(c));
        }
    }
    if m.horse_saddle
        && let Some(item) = item_names.iter().position(|n| n == "minecraft:saddle")
        && let Some(c) = crate::stack_nbt::to_nbt(Stack::new(item as i32, 1), "minecraft:saddle")
    {
        map.insert("saddle".to_owned(), Tag::Compound(c));
    }
    (!map.is_empty()).then_some(Tag::Compound(map))
}

/// `drop_chances`: только отличия от 0.085 (`DropChances.filterDefaultValues`).
pub(super) fn drop_chances_to_nbt(m: &Mob) -> Option<Tag> {
    let mut map = Compound::new();
    for (i, (slot, _)) in mb::EQUIPMENT_SLOTS.iter().enumerate() {
        let chance = m.drop_chance(i);
        if chance != mb::DEFAULT_DROP_CHANCE {
            map.insert((*slot).to_owned(), Tag::Float(chance));
        }
    }
    (!map.is_empty()).then_some(Tag::Compound(map))
}

/// Чтение `equipment`/`drop_chances` (26.3) с запасным старым
/// `HandItems`/`ArmorItems`/`DropChances`/`*DropChances`.
pub(super) fn equipment_from_nbt(
    m: &mut Mob,
    c: &Compound,
    items: &std::collections::HashMap<String, i32>,
) {
    let resolve = |n: &str| -> Option<i32> { items.get(n).copied() };
    let read_stack = |tag: Option<&Tag>| -> Option<Stack> {
        match tag {
            Some(Tag::Compound(item)) if item.contains_key("id") => {
                crate::stack_nbt::from_nbt(item, resolve)
            }
            _ => None,
        }
    };
    if let Some(Tag::Compound(eq)) = c.get("equipment") {
        for (i, (slot, _)) in mb::EQUIPMENT_SLOTS.iter().enumerate() {
            if let Some(tag) = eq.get(*slot) {
                m.set_item(i, read_stack(Some(tag)));
            }
        }
        if let Some(tag) = eq.get("body") {
            m.body_armor = read_stack(Some(tag));
        }
        if eq.get("saddle").is_some_and(|t| {
            t.as_compound()
                .and_then(|c| c.get("id"))
                .is_some_and(|id| id == &Tag::String("minecraft:saddle".into()))
        }) {
            m.horse_saddle = true;
        }
    } else {
        let mut legacy = |key: &str, order: &[usize]| {
            let Some(Tag::List(list)) = c.get(key) else {
                return;
            };
            for (n, &i) in order.iter().enumerate() {
                m.set_item(i, read_stack(list.get(n)));
            }
        };
        legacy("HandItems", &[0, 1]);
        legacy("ArmorItems", &[2, 3, 4, 5]);
    }
    if let Some(Tag::Compound(chances)) = c.get("drop_chances") {
        for (i, (slot, _)) in mb::EQUIPMENT_SLOTS.iter().enumerate() {
            match chances.get(*slot) {
                Some(Tag::Float(v)) => m.drop_chances[i] = (*v).max(0.0),
                Some(Tag::Double(v)) => m.drop_chances[i] = (*v as f32).max(0.0),
                _ => {}
            }
        }
    } else {
        let mut legacy = |key: &str, order: &[usize]| {
            let Some(Tag::List(list)) = c.get(key) else {
                return;
            };
            for (n, &i) in order.iter().enumerate() {
                match list.get(n) {
                    Some(Tag::Float(v)) => m.drop_chances[i] = (*v).max(0.0),
                    Some(Tag::Double(v)) => m.drop_chances[i] = (*v as f32).max(0.0),
                    _ => {}
                }
            }
        };
        legacy("HandDropChances", &[0, 1]);
        legacy("ArmorDropChances", &[2, 3, 4, 5]);
        legacy("DropChances", &[0, 1, 2, 3, 4, 5]);
    }
}

/// `CustomName` из NBT: строка — литерал, у компонента берём `text`.
fn custom_name_text(tag: &Tag) -> String {
    match tag {
        Tag::String(s) => s.clone(),
        Tag::Compound(c) => match c.get("text") {
            Some(Tag::String(s)) => s.clone(),
            _ => crate::stack_nbt::tag_to_json(tag).to_string(),
        },
        _ => crate::stack_nbt::tag_to_json(tag).to_string(),
    }
}

/// `UUIDUtil.CODEC`: UUID как массив из четырёх int.
fn uuid_ints(u: u128) -> Vec<i32> {
    (0..4)
        .rev()
        .map(|i| (u >> (32 * i)) as u32 as i32)
        .collect()
}

fn ints_uuid(a: &[i32]) -> Option<u128> {
    (a.len() == 4).then(|| a.iter().fold(0u128, |acc, &v| acc << 32 | v as u32 as u128))
}

/// `AngerManagement.codec`: `anger.suspects` — список `{uuid, anger}`.
fn warden_anger_from_nbt(nbt: &Compound) -> Vec<(u128, u16)> {
    let Some(Tag::Compound(a)) = nbt.get("anger") else {
        return Vec::new();
    };
    let Some(Tag::List(list)) = a.get("suspects") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for tag in list {
        let Tag::Compound(c) = tag else { continue };
        let Some(uuid) = c.get("uuid").and_then(|t| match t {
            Tag::IntArray(a) => ints_uuid(a),
            _ => None,
        }) else {
            continue;
        };
        let Some(anger) = c.get("anger").and_then(crate::play::commands::snbt::number) else {
            continue;
        };
        let anger = anger.clamp(0.0, 150.0) as u16;
        if anger > 0 {
            match out.iter_mut().find(|(u, _): &&mut (u128, u16)| *u == uuid) {
                Some((_, v)) => *v = (*v).max(anger),
                None => out.push((uuid, anger)),
            }
        }
    }
    out
}

fn warden_anger_to_nbt(m: &Mob) -> Tag {
    let suspects: Vec<Tag> = m
        .warden_anger
        .iter()
        .filter(|(_, anger)| *anger > 0)
        .map(|(uuid, anger)| {
            let mut c = Compound::new();
            c.insert("uuid".into(), Tag::IntArray(uuid_ints(*uuid)));
            c.insert("anger".into(), Tag::Int(i32::from(*anger)));
            Tag::Compound(c)
        })
        .collect();
    let mut c = Compound::new();
    c.insert("suspects".into(), Tag::List(suspects));
    Tag::Compound(c)
}

pub(super) fn mob_to_nbt(
    m: &Mob,
    effects: &std::collections::HashMap<String, i32>,
    item_names: &[String],
) -> Compound {
    mob_to_nbt_with_blocks(m, effects, item_names, &[])
}

pub(super) fn mob_to_nbt_with_blocks(
    m: &Mob,
    effects: &std::collections::HashMap<String, i32>,
    item_names: &[String],
    block_names: &[Arc<str>],
) -> Compound {
    let mut c = Compound::new();
    let u = m.uuid;
    c.insert("id".into(), Tag::String(m.species.name().to_owned()));
    c.insert(
        "Pos".into(),
        Tag::List(m.pos.iter().map(|v| Tag::Double(*v)).collect()),
    );
    c.insert(
        "Motion".into(),
        Tag::List(m.vel.iter().map(|v| Tag::Double(*v)).collect()),
    );
    c.insert(
        "Rotation".into(),
        Tag::List(vec![Tag::Float(m.yaw), Tag::Float(m.pitch)]),
    );
    c.insert(
        "UUID".into(),
        Tag::IntArray(
            (0..4)
                .rev()
                .map(|i| (u >> (32 * i)) as u32 as i32)
                .collect(),
        ),
    );
    c.insert("Health".into(), Tag::Float(m.health));
    c.insert("OnGround".into(), Tag::Byte(i8::from(m.on_ground)));
    c.insert("Age".into(), Tag::Int(m.age));
    c.insert("AgeLocked".into(), Tag::Byte(i8::from(m.age_locked)));
    c.insert("InLove".into(), Tag::Int(m.love));
    if let Some(name) = &m.custom_name {
        c.insert("CustomName".into(), Tag::String(name.clone()));
    }
    c.insert(
        "PersistenceRequired".into(),
        Tag::Byte(i8::from(m.persistent)),
    );
    // `Mob.addAdditionalSaveData` пишет флаг только когда он включён.
    if m.no_ai {
        c.insert("NoAI".into(), Tag::Byte(1));
    }
    if m.no_gravity {
        c.insert("NoGravity".into(), Tag::Byte(1));
    }
    if let Some(leash) = &m.leash {
        c.insert("leash".into(), crate::leash::to_nbt(leash));
    }
    // `PatrollingMonster.addAdditionalSaveData` + `Raider.addAdditionalSaveData`.
    if m.species.is_raider() {
        if let Some(t) = m.patrol_target {
            c.insert("patrol_target".into(), Tag::IntArray(t.to_vec()));
        }
        c.insert("PatrolLeader".into(), Tag::Byte(i8::from(m.patrol_leader)));
        c.insert("Patrolling".into(), Tag::Byte(i8::from(m.patrolling)));
        c.insert("Wave".into(), Tag::Int(m.raider_wave));
        c.insert("CanJoinRaid".into(), Tag::Byte(i8::from(m.raider_can_join)));
        if let Some(raid_id) = m.raider_raid_id {
            c.insert("RaidId".into(), Tag::Int(raid_id));
        }
        if m.species == Species::Vindicator && m.vindicator_johnny {
            c.insert("Johnny".into(), Tag::Byte(1));
        }
    }
    // `SpellcasterIllager.addAdditionalSaveData`: `SpellTicks`.
    if matches!(m.species, Species::Evoker | Species::Illusioner) {
        c.insert(
            "SpellTicks".into(),
            Tag::Int(i32::try_from(m.spell_cast).unwrap_or(i32::MAX)),
        );
    }
    match m.species {
        Species::ZombieVillager => {
            c.insert("IsBaby".into(), Tag::Byte(i8::from(m.is_baby())));
            c.insert(
                "CanBreakDoors".into(),
                Tag::Byte(i8::from(m.can_break_doors)),
            );
            c.insert(
                "CanPickUpLoot".into(),
                Tag::Byte(i8::from(m.can_pick_up_loot)),
            );
            c.insert(
                "VillagerData".into(),
                Tag::Compound(Compound::from([
                    ("type".into(), Tag::String(m.villager_kind.clone())),
                    (
                        "profession".into(),
                        Tag::String(m.villager_profession.clone()),
                    ),
                    ("level".into(), Tag::Int(m.villager_level)),
                ])),
            );
            c.insert("Xp".into(), Tag::Int(m.villager_xp));
            if let Some(offers) = &m.villager_offers_nbt {
                c.insert("Offers".into(), offers.clone());
            }
            if let Some(gossips) = &m.villager_gossips_nbt {
                c.insert("Gossips".into(), gossips.clone());
            }
            c.insert("ConversionTime".into(), Tag::Int(m.conversion_time));
            if let Some(starter) = m.conversion_starter {
                c.insert(
                    "ConversionPlayer".into(),
                    Tag::IntArray(
                        (0..4)
                            .rev()
                            .map(|i| (starter >> (32 * i)) as u32 as i32)
                            .collect(),
                    ),
                );
            }
        }
        // `Zombie.addAdditionalSaveData` у всех подклассов зомби, кроме
        // зомби-жителя (у него своя ветка выше).
        Species::Zombie | Species::Husk | Species::Drowned | Species::ZombifiedPiglin => {
            c.insert("IsBaby".into(), Tag::Byte(i8::from(m.is_baby())));
            c.insert(
                "CanBreakDoors".into(),
                Tag::Byte(i8::from(m.can_break_doors)),
            );
            c.insert(
                "CanPickUpLoot".into(),
                Tag::Byte(i8::from(m.can_pick_up_loot)),
            );
            c.insert("InWaterTime".into(), Tag::Int(m.husk_water_time));
            c.insert(
                "DrownedConversionTime".into(),
                Tag::Int(m.husk_conversion_time),
            );
        }
        Species::Skeleton => {
            c.insert("FreezingTime".into(), Tag::Int(m.husk_water_time));
            c.insert(
                "StrayConversionTime".into(),
                Tag::Int(m.husk_conversion_time),
            );
        }
        Species::Sheep => {
            c.insert("Sheared".into(), Tag::Byte(i8::from(m.sheared)));
            c.insert("Color".into(), Tag::Byte(m.color as i8));
        }
        Species::Cow => {
            c.insert(
                "variant".into(),
                Tag::String(format!(
                    "minecraft:{}",
                    crate::mobs::cow_variant_name(m.cow_variant)
                )),
            );
            c.insert(
                "sound_variant".into(),
                Tag::String(format!(
                    "minecraft:{}",
                    crate::mobs::cow_sound_variant_name(m.cow_sound_variant)
                )),
            );
        }
        Species::Pig => {
            c.insert(
                "variant".into(),
                Tag::String(format!(
                    "minecraft:{}",
                    crate::mobs::pig_variant_name(m.pig_variant)
                )),
            );
            c.insert(
                "sound_variant".into(),
                Tag::String(format!(
                    "minecraft:{}",
                    crate::mobs::pig_sound_variant_name(m.pig_sound_variant)
                )),
            );
        }
        Species::Chicken => {
            c.insert(
                "IsChickenJockey".into(),
                Tag::Byte(i8::from(m.chicken_jockey)),
            );
            c.insert("EggLayTime".into(), Tag::Int(m.egg_time));
            c.insert(
                "variant".into(),
                Tag::String(format!(
                    "minecraft:{}",
                    crate::mobs::chicken_variant_name(m.chicken_variant)
                )),
            );
            c.insert(
                "sound_variant".into(),
                Tag::String(format!(
                    "minecraft:{}",
                    crate::mobs::chicken_sound_variant_name(m.chicken_sound_variant)
                )),
            );
        }
        Species::TropicalFish => {
            c.insert("Variant".into(), Tag::Int(m.tropical_variant));
        }
        Species::Warden => {
            c.insert("anger".into(), warden_anger_to_nbt(m));
        }
        Species::Horse
        | Species::Donkey
        | Species::Mule
        | Species::SkeletonHorse
        | Species::Llama
        | Species::TraderLlama => {
            if m.species == Species::Horse {
                c.insert(
                    "Variant".into(),
                    Tag::Int(i32::from(m.horse_variant) | (i32::from(m.horse_markings) << 8)),
                );
            } else if matches!(m.species, Species::Llama | Species::TraderLlama) {
                c.insert("Variant".into(), Tag::Int(i32::from(m.llama_variant)));
                c.insert("Strength".into(), Tag::Int(i32::from(m.llama_strength)));
            }
            c.insert("Temper".into(), Tag::Int(m.horse_temper));
            c.insert("Tame".into(), Tag::Byte(i8::from(m.tamed)));
            c.insert("Bred".into(), Tag::Byte(i8::from(m.horse_bred)));
            c.insert("EatingHaystack".into(), Tag::Byte(i8::from(m.horse_eating)));
            if let Some(owner) = m.owner {
                c.insert(
                    "Owner".into(),
                    Tag::IntArray(
                        (0..4)
                            .rev()
                            .map(|i| (owner >> (32 * i)) as u32 as i32)
                            .collect(),
                    ),
                );
            }
            let attr = |id: &str, base: f64| {
                let mut a = Compound::new();
                a.insert("id".into(), Tag::String(id.into()));
                a.insert("base".into(), Tag::Double(base));
                Tag::Compound(a)
            };
            c.insert(
                "attributes".into(),
                Tag::List(vec![
                    attr("minecraft:max_health", f64::from(m.horse_health)),
                    attr("minecraft:movement_speed", m.horse_speed),
                    attr("minecraft:jump_strength", m.horse_jump),
                ]),
            );
            if matches!(
                m.species,
                Species::Donkey | Species::Mule | Species::Llama | Species::TraderLlama
            ) {
                c.insert("ChestedHorse".into(), Tag::Byte(i8::from(m.chested)));
                if m.chested {
                    // `AbstractChestedHorse.addAdditionalSaveData`: `Items` —
                    // `ItemStackWithSlot` (Slot + обычный стек).
                    let items: Vec<Tag> = m
                        .chest_items
                        .iter()
                        .enumerate()
                        .filter_map(|(i, slot)| {
                            let s = (*slot)?;
                            let name = item_names.get(s.item as usize)?;
                            let mut c = crate::stack_nbt::to_nbt(s, name)?;
                            c.insert("Slot".into(), Tag::Byte(i as i8));
                            Some(Tag::Compound(c))
                        })
                        .collect();
                    c.insert("Items".into(), Tag::List(items));
                }
            }
            if m.species == Species::SkeletonHorse {
                c.insert("SkeletonTrap".into(), Tag::Byte(i8::from(m.skeleton_trap)));
                c.insert("SkeletonTrapTime".into(), Tag::Int(m.skeleton_trap_time));
            }
            if m.species == Species::TraderLlama {
                c.insert("DespawnDelay".into(), Tag::Int(m.trader_despawn_delay));
            }
        }
        Species::Bee => {
            c.insert("AngerTime".into(), Tag::Int(m.anger_time as i32));
            c.insert("HasNectar".into(), Tag::Byte(i8::from(m.has_nectar)));
            c.insert("HasStung".into(), Tag::Byte(i8::from(m.has_stung)));
            if let Some(h) = m.hive_pos {
                c.insert("HivePos".into(), Tag::IntArray(h.to_vec()));
            }
            c.insert(
                "CropsGrownSincePollination".into(),
                Tag::Int(i32::from(m.crops_grown)),
            );
        }
        // `AbstractCubeMob.addAdditionalSaveData`.
        Species::Slime | Species::MagmaCube => {
            c.insert("Size".into(), Tag::Int(m.cube_size - 1));
            c.insert("wasOnGround".into(), Tag::Byte(i8::from(m.was_on_ground)));
        }
        // `Creeper.addAdditionalSaveData`.
        // `TameableAnimal.addAdditionalSaveData`: `Tame`/`Owner`.
        Species::Wolf
        | Species::Cat
        | Species::Parrot
        | Species::Nautilus
        | Species::ZombieNautilus => {
            c.insert("Tame".into(), Tag::Byte(i8::from(m.tamed)));
            c.insert("Sitting".into(), Tag::Byte(i8::from(m.sitting)));
            if m.species == Species::Cat {
                c.insert(
                    "variant".into(),
                    Tag::String(format!(
                        "minecraft:{}",
                        crate::mobs::cat_variant_name(m.cat_variant)
                    )),
                );
                c.insert(
                    "sound_variant".into(),
                    Tag::String(format!(
                        "minecraft:{}",
                        crate::mobs::cat_sound_variant_name(m.cat_sound_variant)
                    )),
                );
                c.insert("CollarColor".into(), Tag::Byte(m.cat_collar as i8));
            } else if m.species == Species::Wolf {
                c.insert(
                    "variant".into(),
                    Tag::String(format!(
                        "minecraft:{}",
                        crate::mobs::wolf_variant_name(m.wolf_variant)
                    )),
                );
                c.insert(
                    "sound_variant".into(),
                    Tag::String(format!(
                        "minecraft:{}",
                        crate::mobs::wolf_sound_variant_name(m.wolf_sound_variant)
                    )),
                );
                c.insert("CollarColor".into(), Tag::Byte(m.wolf_collar as i8));
            } else if m.species == Species::ZombieNautilus {
                let name = if m.nautilus_warm {
                    "minecraft:warm"
                } else {
                    "minecraft:temperate"
                };
                c.insert("variant".into(), Tag::String(name.into()));
            } else if m.species == Species::Nautilus {
                c.insert("Air".into(), Tag::Short(m.nautilus_air as i16));
            } else {
                c.insert("Variant".into(), Tag::Int(i32::from(m.parrot_variant)));
            }
            if let Some(owner) = m.owner {
                c.insert(
                    "Owner".into(),
                    Tag::IntArray(
                        (0..4)
                            .rev()
                            .map(|i| (owner >> (32 * i)) as u32 as i32)
                            .collect(),
                    ),
                );
            }
        }
        Species::CopperGolem => {
            c.insert("next_weather_age".into(), Tag::Long(m.next_weather_age));
            c.insert(
                "weather_state".into(),
                Tag::String(m.weather_state.name().to_owned()),
            );
        }
        Species::Creeper => {
            c.insert("powered".into(), Tag::Byte(i8::from(m.powered)));
            c.insert("Fuse".into(), Tag::Short(m.max_swell as i16));
            c.insert(
                "ExplosionRadius".into(),
                Tag::Byte(m.explosion_radius as i8),
            );
            c.insert("ignited".into(), Tag::Byte(i8::from(m.ignited)));
        }
        // `Shulker.addAdditionalSaveData`: `AttachFace`, `Peek`, `Color`.
        Species::Shulker => {
            c.insert("AttachFace".into(), Tag::Byte(m.shulker_attach as i8));
            c.insert("Peek".into(), Tag::Byte(m.shulker_peek as i8));
            c.insert("Color".into(), Tag::Byte(m.shulker_color as i8));
        }
        // `Phantom.addAdditionalSaveData`: `anchor_pos` (BlockPos.CODEC —
        // IntArray), `size`, а также поля Paper `Paper.SpawningEntity`
        // (UUID.CODEC) и `Paper.ShouldBurnInDay`.
        Species::Phantom => {
            if let Some(anchor) = m.phantom_anchor {
                c.insert("anchor_pos".into(), Tag::IntArray(anchor.to_vec()));
            }
            c.insert("size".into(), Tag::Int(m.phantom_size));
            if let Some(spawning) = m.phantom_spawning_entity {
                c.insert(
                    "Paper.SpawningEntity".into(),
                    Tag::IntArray(
                        (0..4)
                            .rev()
                            .map(|i| (spawning >> (32 * i)) as u32 as i32)
                            .collect(),
                    ),
                );
            }
            c.insert(
                "Paper.ShouldBurnInDay".into(),
                Tag::Byte(i8::from(m.should_burn_in_day)),
            );
        }
        Species::Endermite => {
            c.insert("Lifetime".into(), Tag::Int(m.endermite_life));
        }
        Species::Hoglin | Species::Piglin | Species::PiglinBrute => {
            c.insert("TimeInOverworld".into(), Tag::Int(m.hoglin_overworld_time));
            if m.immune_to_zombification {
                c.insert("IsImmuneToZombification".into(), Tag::Byte(1));
            }
            if m.species == Species::Piglin && m.piglin_cannot_hunt {
                c.insert("CannotHunt".into(), Tag::Byte(1));
            }
            if m.species == Species::Hoglin && m.hoglin_cannot_be_hunted {
                c.insert("CannotBeHunted".into(), Tag::Byte(1));
            }
        }
        Species::Bogged => {
            c.insert("sheared".into(), Tag::Byte(i8::from(m.sheared)));
        }
        Species::Creaking => {
            if let Some(home) = m.creaking_home {
                c.insert("home_pos".into(), Tag::IntArray(home.to_vec()));
            }
        }
        Species::Armadillo => {
            c.insert(
                "state".into(),
                Tag::String(crate::mobs::armadillo_state_name(m.armadillo_state).into()),
            );
            c.insert("scute_time".into(), Tag::Int(m.armadillo_scute_time));
        }
        // `Rabbit.addAdditionalSaveData`: `MoreCarrotTicks`.
        Species::Rabbit => {
            c.insert("MoreCarrotTicks".into(), Tag::Int(m.more_carrot_ticks));
        }
        // `MushroomCow.addAdditionalSaveData`: `Type`, `stew_effects`.
        Species::Mooshroom => {
            c.insert(
                "Type".into(),
                Tag::String(if m.mooshroom_brown { "brown" } else { "red" }.into()),
            );
            if let Some((id, duration)) = m.mooshroom_stew_effect
                && let Some((name, _)) = effects.iter().find(|&(_, &v)| v == id)
            {
                let mut e = Compound::new();
                e.insert("id".into(), Tag::String(name.clone()));
                e.insert("duration".into(), Tag::Int(duration));
                c.insert("stew_effects".into(), Tag::List(vec![Tag::Compound(e)]));
            }
        }
        // `Ocelot.addAdditionalSaveData`: `Trusting`.
        Species::Ocelot => {
            c.insert("Trusting".into(), Tag::Byte(i8::from(m.ocelot_trusting)));
        }
        // `SnowGolem.addAdditionalSaveData`: `Pumpkin`.
        Species::SnowGolem => {
            c.insert("Pumpkin".into(), Tag::Byte(i8::from(m.has_pumpkin)));
        }
        // `IronGolem.addAdditionalSaveData`: `PlayerCreated`.
        Species::IronGolem => {
            c.insert(
                "PlayerCreated".into(),
                Tag::Byte(i8::from(m.player_created)),
            );
        }
        // `Camel.addAdditionalSaveData`: `LastPoseTick`.
        Species::Camel | Species::CamelHusk => {
            c.insert("LastPoseTick".into(), Tag::Long(m.camel_last_pose_tick));
        }
        // `Allay.addAdditionalSaveData`: `DuplicationCooldown`.
        Species::Allay => {
            c.insert(
                "DuplicationCooldown".into(),
                Tag::Long(m.allay_duplication_cooldown),
            );
        }
        // `Turtle.addAdditionalSaveData`: `home_pos`, `has_egg`.
        Species::Turtle => {
            if let Some(home) = m.turtle_home {
                c.insert("home_pos".into(), Tag::IntArray(home.to_vec()));
            }
            c.insert("has_egg".into(), Tag::Byte(i8::from(m.turtle_has_egg)));
        }
        // `Frog.addAdditionalSaveData`: `variant`.
        Species::Frog => {
            c.insert(
                "variant".into(),
                Tag::String(crate::mobs::frog_variant_name(m.frog_variant).into()),
            );
        }
        // `Panda.addAdditionalSaveData`.
        Species::Panda => {
            c.insert(
                "MainGene".into(),
                Tag::String(crate::mobs::panda_gene_name(m.panda_main_gene).into()),
            );
            c.insert(
                "HiddenGene".into(),
                Tag::String(crate::mobs::panda_gene_name(m.panda_hidden_gene).into()),
            );
        }
        // `Goat.addAdditionalSaveData`.
        Species::Goat => {
            c.insert(
                "IsScreamingGoat".into(),
                Tag::Byte(i8::from(m.goat_screaming)),
            );
            c.insert("HasLeftHorn".into(), Tag::Byte(i8::from(m.goat_left_horn)));
            c.insert(
                "HasRightHorn".into(),
                Tag::Byte(i8::from(m.goat_right_horn)),
            );
        }
        // `Fox.addAdditionalSaveData`: `Trusted`, `Sleeping`, `Type`,
        // `Sitting`, `Crouching`.
        Species::Fox => {
            c.insert(
                "Trusted".into(),
                Tag::List(
                    m.fox_trusted
                        .iter()
                        .flatten()
                        .map(|u| Tag::IntArray(uuid_ints(*u)))
                        .collect(),
                ),
            );
            c.insert(
                "Sleeping".into(),
                Tag::Byte(i8::from(m.fox_flag(crate::mobs::FOX_SLEEPING))),
            );
            c.insert(
                "Type".into(),
                Tag::String(crate::mobs::fox_variant_name(m.fox_variant).into()),
            );
            c.insert(
                "Sitting".into(),
                Tag::Byte(i8::from(m.fox_flag(crate::mobs::FOX_SITTING))),
            );
            c.insert(
                "Crouching".into(),
                Tag::Byte(i8::from(m.fox_flag(crate::mobs::FOX_CROUCHING))),
            );
        }
        // `Ravager.addAdditionalSaveData`: таймеры атаки, стана и рёва.
        Species::Ravager => {
            c.insert("AttackTick".into(), Tag::Int(m.ravager_attack_tick));
            c.insert("StunTick".into(), Tag::Int(m.ravager_stun_tick));
            c.insert("RoarTick".into(), Tag::Int(m.ravager_roar_tick));
        }
        _ => {}
    }
    // `LivingEntity.addAdditionalSaveData`: `Brain` (`Brain.Packed.CODEC`)
    // хранит `memories` с `ExpirableValue { value, ttl? }`.
    if m.species.is_nautilus() {
        let mut memories = Compound::new();
        if let Some(angry) = m.nautilus_angry_at {
            let mut v = Compound::new();
            v.insert("value".into(), Tag::IntArray(uuid_ints(angry)));
            v.insert("ttl".into(), Tag::Long(i64::from(m.nautilus_anger_ttl)));
            memories.insert("minecraft:angry_at".into(), Tag::Compound(v));
        }
        if let Some(v) = m.nautilus_hunt_cooldown {
            let mut mem = Compound::new();
            mem.insert("value".into(), Tag::Int(v));
            memories.insert(
                "minecraft:attack_target_cooldown".into(),
                Tag::Compound(mem),
            );
        }
        if let Some(v) = m.nautilus_charge_cooldown {
            let mut mem = Compound::new();
            mem.insert("value".into(), Tag::Int(v));
            memories.insert("minecraft:charge_cooldown_ticks".into(), Tag::Compound(mem));
        }
        let mut brain = Compound::new();
        brain.insert("memories".into(), Tag::Compound(memories));
        c.insert("Brain".into(), Tag::Compound(brain));
    }
    if !m.effects.is_empty() {
        let list = m
            .effects
            .iter()
            .filter_map(|e| {
                let name = effects.iter().find(|(_, id)| **id == e.id)?.0.clone();
                let mut c = Compound::new();
                c.insert("id".into(), Tag::String(name));
                c.insert("amplifier".into(), Tag::Byte(e.amplifier as i8));
                c.insert("duration".into(), Tag::Int(e.duration));
                c.insert("ambient".into(), Tag::Byte(i8::from(e.ambient)));
                c.insert("show_particles".into(), Tag::Byte(i8::from(e.particles)));
                c.insert("show_icon".into(), Tag::Byte(i8::from(e.show_icon)));
                Some(Tag::Compound(c))
            })
            .collect();
        c.insert("active_effects".into(), Tag::List(list));
    }
    if let Some(tag) = equipment_to_nbt(m, item_names) {
        c.insert("equipment".into(), tag);
    }
    if let Some(tag) = drop_chances_to_nbt(m) {
        c.insert("drop_chances".into(), tag);
    }
    // `Enderman.addAdditionalSaveData`: `carriedBlockState` как
    // `{Name: "minecraft:..."}`; Properties не пишем — состояние берём
    // из палитры (у holdable-блоков нет значимых свойств).
    if m.species == Species::Enderman
        && let Some(state) = m.carried_block
    {
        let name = block_names
            .get(state as usize)
            .map_or("minecraft:air", |n| &**n);
        let mut state_nbt = Compound::new();
        state_nbt.insert("Name".into(), Tag::String(name.to_owned()));
        c.insert("carriedBlockState".into(), Tag::Compound(state_nbt));
    }
    c
}

/// Обратно из NBT; чужие виды — `None`.
#[cfg(test)]
pub(super) fn mob_from_nbt(
    c: &Compound,
    effects: &std::collections::HashMap<String, i32>,
    items: &std::collections::HashMap<String, i32>,
) -> Option<Mob> {
    mob_from_nbt_with_blocks(c, effects, items, &std::collections::HashMap::new())
}

pub(super) fn mob_from_nbt_with_blocks(
    c: &Compound,
    effects: &std::collections::HashMap<String, i32>,
    items: &std::collections::HashMap<String, i32>,
    blocks: &std::collections::HashMap<String, u32>,
) -> Option<Mob> {
    let Some(Tag::String(id)) = c.get("id") else {
        return None;
    };
    let species = Species::from_name(id)?;
    let pos: [f64; 3] = list_f64(c.get("Pos")).try_into().ok()?;
    let uuid = match c.get("UUID") {
        Some(Tag::IntArray(a)) if a.len() == 4 => {
            a.iter().fold(0u128, |acc, &v| acc << 32 | v as u32 as u128)
        }
        _ => rand::random(),
    };
    let mut m = Mob::new(species, pos, uuid);
    if let Ok(v) = <[f64; 3]>::try_from(list_f64(c.get("Motion"))) {
        m.vel = v;
    }
    if let [yaw, pitch] = list_f64(c.get("Rotation"))[..] {
        (m.yaw, m.head_yaw, m.pitch) = (yaw as f32, yaw as f32, pitch as f32);
    }
    let int = |k: &str| match c.get(k) {
        Some(Tag::Int(v)) => Some(*v),
        _ => None,
    };
    let byte = |k: &str| match c.get(k) {
        Some(Tag::Byte(v)) => Some(*v),
        _ => None,
    };
    if species.is_cube() {
        // `readAdditionalSaveData`: `setSize(Size + 1, false)`.
        m.set_size(int("Size").unwrap_or(0) + 1, false);
        m.was_on_ground = byte("wasOnGround").is_some_and(|b| b != 0);
    }
    if matches!(
        species,
        Species::Horse
            | Species::Donkey
            | Species::Mule
            | Species::SkeletonHorse
            | Species::Llama
            | Species::TraderLlama
    ) {
        if species == Species::Horse
            && let Some(Tag::Int(v)) = c.get("Variant")
        {
            m.horse_variant = (*v & 0xFF) as u8;
            m.horse_markings = ((*v >> 8) & 0xFF) as u8;
        }
        if matches!(species, Species::Llama | Species::TraderLlama) {
            if let Some(Tag::Int(v)) = c.get("Variant") {
                m.llama_variant = (*v as u8).min(3);
            }
            if let Some(Tag::Int(v)) = c.get("Strength") {
                m.llama_strength = (*v).clamp(1, 5) as u8;
            }
        }
        m.horse_temper = int("Temper").unwrap_or(0).clamp(0, 100);
        m.horse_bred = byte("Bred").is_some_and(|b| b != 0);
        m.horse_eating = byte("EatingHaystack").is_some_and(|b| b != 0);
        if let Some(Tag::List(list)) = c.get("attributes") {
            for tag in list {
                let Tag::Compound(a) = tag else { continue };
                let (Some(Tag::String(id)), Some(base)) = (
                    a.get("id"),
                    a.get("base").and_then(crate::play::commands::snbt::number),
                ) else {
                    continue;
                };
                match id.as_str() {
                    "minecraft:max_health" => m.horse_health = (base as f32).max(1.0),
                    "minecraft:movement_speed" => m.horse_speed = base.max(0.0),
                    "minecraft:jump_strength" => m.horse_jump = base.max(0.0),
                    _ => {}
                }
            }
        }
        if species == Species::SkeletonHorse {
            m.skeleton_trap = byte("SkeletonTrap").is_some_and(|b| b != 0);
            m.skeleton_trap_time = int("SkeletonTrapTime").unwrap_or(0).max(0);
        }
        if species == Species::TraderLlama {
            m.trader_despawn_delay = int("DespawnDelay").unwrap_or(47_999);
        }
    }
    if let Some(Tag::Float(h)) = c.get("Health") {
        m.health = h.clamp(0.0, m.max_health());
    } else if matches!(
        species,
        Species::Horse
            | Species::Donkey
            | Species::Mule
            | Species::SkeletonHorse
            | Species::Llama
            | Species::TraderLlama
    ) {
        m.health = m.max_health();
    }
    m.on_ground = byte("OnGround").is_some_and(|b| b != 0);
    m.no_gravity = byte("NoGravity").is_some_and(|b| b != 0);
    m.age = int("Age").unwrap_or(0);
    read_nautilus(&mut m, c);
    m.age_locked = byte("AgeLocked").is_some_and(|b| b != 0);
    m.love = int("InLove").unwrap_or(0);
    m.sheared = byte("Sheared").is_some_and(|b| b != 0);
    m.color = byte("Color").unwrap_or(0) as u8 & 15;
    if species == Species::Shulker {
        m.shulker_attach = byte("AttachFace").unwrap_or(0).clamp(0, 5) as u8;
        m.shulker_peek = byte("Peek").unwrap_or(0).clamp(0, 100) as u8;
        m.shulker_color = byte("Color").unwrap_or(16) as u8;
    }
    if species == Species::Phantom {
        let anchor = match c.get("anchor_pos") {
            Some(Tag::IntArray(a)) if a.len() == 3 => Some([a[0], a[1], a[2]]),
            Some(Tag::Long(v)) => Some(block_pos_from_long(*v)),
            _ => None,
        };
        m.phantom_anchor = anchor;
        m.set_phantom_size(int("size").unwrap_or(0));
        m.phantom_spawning_entity = match c.get("Paper.SpawningEntity") {
            Some(Tag::IntArray(a)) if a.len() == 4 => Some(
                a.iter()
                    .fold(0u128, |acc, &v| acc << 32 | v as u32 as u128),
            ),
            _ => None,
        };
        m.should_burn_in_day = byte("Paper.ShouldBurnInDay").unwrap_or(1) != 0;
    }
    if species == Species::Endermite {
        m.endermite_life = int("Lifetime").unwrap_or(0).max(0);
    }
    if matches!(
        species,
        Species::Hoglin | Species::Piglin | Species::PiglinBrute
    ) {
        m.hoglin_overworld_time = int("TimeInOverworld").unwrap_or(0).max(0);
        m.immune_to_zombification = byte("IsImmuneToZombification").is_some_and(|b| b != 0);
        if species == Species::Piglin {
            m.piglin_cannot_hunt = byte("CannotHunt").is_some_and(|b| b != 0);
        }
        if species == Species::Hoglin {
            m.hoglin_cannot_be_hunted = byte("CannotBeHunted").is_some_and(|b| b != 0);
        }
    }
    if species == Species::Creaking
        && let Some(Tag::IntArray(a)) = c.get("home_pos")
        && a.len() == 3
    {
        m.creaking_home = Some([a[0], a[1], a[2]]);
    }
    if species == Species::Armadillo {
        if let Some(Tag::String(state)) = c.get("state") {
            m.armadillo_state = crate::mobs::armadillo_state_from_name(state);
        }
        if let Some(time) = int("scute_time") {
            m.armadillo_scute_time = time;
        }
    }
    if species == Species::Ocelot {
        m.ocelot_trusting = byte("Trusting").is_some_and(|b| b != 0);
    }
    if species == Species::SnowGolem {
        m.has_pumpkin = byte("Pumpkin").unwrap_or(1) != 0;
    }
    if species == Species::IronGolem {
        m.player_created = byte("PlayerCreated").is_some_and(|b| b != 0);
    }
    if species == Species::Ravager {
        m.ravager_attack_tick = int("AttackTick").unwrap_or(0);
        m.ravager_stun_tick = int("StunTick").unwrap_or(0);
        m.ravager_roar_tick = int("RoarTick").unwrap_or(0);
    }
    if species.is_camel() {
        if species == Species::CamelHusk {
            m.age = 0;
            m.love = 0;
        }
        m.camel_last_pose_tick = match c.get("LastPoseTick") {
            Some(Tag::Long(v)) => *v,
            Some(Tag::Int(v)) => i64::from(*v),
            _ => 0,
        };
    }
    if species == Species::Allay {
        let cool = match c.get("DuplicationCooldown") {
            Some(Tag::Long(v)) => Some(*v),
            Some(Tag::Int(v)) => Some(i64::from(*v)),
            _ => None,
        };
        if let Some(cool) = cool {
            m.allay_duplication_cooldown = cool;
            m.allay_can_duplicate = cool <= 0;
        }
    }
    if species == Species::Turtle {
        m.turtle_home = match c.get("home_pos") {
            Some(Tag::IntArray(a)) if a.len() == 3 => Some([a[0], a[1], a[2]]),
            _ => Some(pos.map(|v| v.floor() as i32)),
        };
        m.turtle_has_egg = byte("has_egg").is_some_and(|b| b != 0);
    }
    if species == Species::Warden {
        m.warden_anger = warden_anger_from_nbt(c);
        m.warden_highest_anger = m.warden_anger.iter().map(|(_, a)| *a).max().unwrap_or(0);
    }
    if species == Species::Frog
        && let Some(Tag::String(variant)) = c.get("variant")
    {
        m.frog_variant = crate::mobs::frog_variant_from_name(variant);
    }
    if species == Species::Panda {
        if let Some(Tag::String(gene)) = c.get("MainGene") {
            m.panda_main_gene = crate::mobs::panda_gene_from_name(gene);
        }
        if let Some(Tag::String(gene)) = c.get("HiddenGene") {
            m.panda_hidden_gene = crate::mobs::panda_gene_from_name(gene);
        }
    }
    if species == Species::Mooshroom {
        if let Some(Tag::String(kind)) = c.get("Type") {
            m.mooshroom_brown = kind == "brown";
        }
        if let Some(Tag::List(list)) = c.get("stew_effects")
            && let Some(Tag::Compound(e)) = list.first()
            && let Some(Tag::String(name)) = e.get("id")
            && let Some(&id) = effects.get(name)
        {
            let duration = e
                .get("duration")
                .and_then(crate::play::commands::snbt::number)
                .unwrap_or(160.0) as i32;
            m.mooshroom_stew_effect = Some((id, duration));
        }
    }
    if species == Species::Goat {
        m.goat_screaming = byte("IsScreamingGoat").is_some_and(|b| b != 0);
        m.goat_left_horn = byte("HasLeftHorn").is_none_or(|b| b != 0);
        m.goat_right_horn = byte("HasRightHorn").is_none_or(|b| b != 0);
    }
    if species == Species::Fox {
        if let Some(Tag::String(kind)) = c.get("Type") {
            m.fox_variant = crate::mobs::fox_variant_from_name(kind);
        }
        m.set_fox_flag(
            crate::mobs::FOX_SLEEPING,
            byte("Sleeping").is_some_and(|b| b != 0),
        );
        m.set_fox_flag(
            crate::mobs::FOX_SITTING,
            byte("Sitting").is_some_and(|b| b != 0),
        );
        m.set_fox_flag(
            crate::mobs::FOX_CROUCHING,
            byte("Crouching").is_some_and(|b| b != 0),
        );
        if let Some(Tag::List(list)) = c.get("Trusted") {
            for tag in list {
                if let Tag::IntArray(a) = tag
                    && let Some(u) = ints_uuid(a)
                {
                    m.fox_trust(u);
                }
            }
        }
    }
    // `ConversionTracker.readAdditionalSaveData`: беда по умолчанию 0,
    // превращение — −1 (не идёт).
    let tracker = match species {
        Species::Zombie | Species::Husk | Species::Drowned | Species::ZombifiedPiglin => {
            Some(("InWaterTime", "DrownedConversionTime"))
        }
        Species::Skeleton => Some(("FreezingTime", "StrayConversionTime")),
        _ => None,
    };
    if let Some((affliction, conversion)) = tracker {
        m.husk_water_time = int(affliction).unwrap_or(0);
        m.husk_conversion_time = int(conversion).unwrap_or(-1).max(-1);
    }
    if let Some(t) = int("EggLayTime") {
        m.egg_time = t;
    }
    if species == Species::Chicken {
        m.chicken_jockey = byte("IsChickenJockey").is_some_and(|b| b != 0);
    }
    m.persistent = byte("PersistenceRequired").is_some_and(|b| b != 0);
    m.no_ai = byte("NoAI").is_some_and(|b| b != 0);
    if species.is_raider() {
        if let Some(Tag::IntArray(t)) = c.get("patrol_target")
            && let [x, y, z] = t[..]
        {
            m.patrol_target = Some([x, y, z]);
        }
        m.patrol_leader = byte("PatrolLeader").is_some_and(|b| b != 0);
        m.patrolling = byte("Patrolling").is_some_and(|b| b != 0);
        m.raider_wave = int("Wave").unwrap_or(0);
        m.raider_can_join = byte("CanJoinRaid").is_some_and(|b| b != 0);
        m.raider_raid_id = int("RaidId");
    }
    if matches!(species, Species::Evoker | Species::Illusioner) {
        m.spell_cast = int("SpellTicks").unwrap_or(0).max(0) as u32;
        m.evoker_spell = 0;
    }
    // Зомби: детёныш навсегда (`IsBaby`), возраста у него нет.
    if matches!(
        species,
        Species::Zombie
            | Species::ZombieVillager
            | Species::Drowned
            | Species::Husk
            | Species::ZombifiedPiglin
    ) {
        m.age = if byte("IsBaby").is_some_and(|b| b != 0) {
            mb::BABY_AGE
        } else {
            0
        };
        m.love = 0;
        m.can_break_doors = byte("CanBreakDoors").is_some_and(|b| b != 0);
        if let Some(b) = byte("CanPickUpLoot") {
            m.can_pick_up_loot = b != 0;
        }
    }
    if species == Species::ZombieVillager {
        if let Some(Tag::Compound(data)) = c.get("VillagerData") {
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
        m.villager_xp = int("Xp").unwrap_or(0).max(0);
        m.villager_offers_nbt = c.get("Offers").cloned();
        m.villager_gossips_nbt = c.get("Gossips").cloned();
        m.conversion_time = int("ConversionTime").unwrap_or(0).max(0);
        if let Some(Tag::IntArray(a)) = c.get("ConversionPlayer")
            && a.len() == 4
        {
            m.conversion_starter =
                Some(a.iter().fold(0u128, |acc, &v| acc << 32 | v as u32 as u128));
        }
    }
    if species == Species::CopperGolem {
        m.next_weather_age = match c.get("next_weather_age") {
            Some(Tag::Long(v)) => *v,
            _ => -1,
        };
        m.weather_state = c
            .get("weather_state")
            .and_then(Tag::as_str)
            .and_then(crate::mobs::WeatherState::from_name)
            .unwrap_or_default();
    }
    if species == Species::TropicalFish {
        m.tropical_variant = int("Variant").unwrap_or(0);
    }
    if species == Species::Bee {
        m.anger_time = int("AngerTime").unwrap_or(0).max(0) as u32;
        m.has_nectar = byte("HasNectar").is_some_and(|b| b != 0);
        m.has_stung = byte("HasStung").is_some_and(|b| b != 0);
        m.crops_grown = int("CropsGrownSincePollination").unwrap_or(0).clamp(0, 10) as u8;
        if let Some(Tag::IntArray(a)) = c.get("HivePos")
            && a.len() == 3
        {
            m.hive_pos = Some([a[0], a[1], a[2]]);
        }
    }
    if matches!(
        species,
        Species::Donkey | Species::Mule | Species::Llama | Species::TraderLlama
    ) {
        m.chested = byte("ChestedHorse").is_some_and(|b| b != 0);
        if m.chested
            && let Some(Tag::List(list)) = c.get("Items")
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
                    *dst = crate::stack_nbt::from_nbt(slot, |n| items.get(n).copied());
                }
            }
        }
    }
    if species == Species::Creeper {
        PlayPlan::creeper_from_nbt(&mut m, c);
    }
    if matches!(
        species,
        Species::Wolf
            | Species::Cat
            | Species::Parrot
            | Species::Nautilus
            | Species::ZombieNautilus
            | Species::Horse
            | Species::Donkey
            | Species::Mule
            | Species::SkeletonHorse
            | Species::Llama
            | Species::TraderLlama
    ) {
        m.tamed = byte("Tame").is_some_and(|b| b != 0);
        m.sitting = byte("Sitting").is_some_and(|b| b != 0);
        if species == Species::Cat {
            if let Some(Tag::String(variant)) = c.get("variant")
                && let Some(id) = crate::mobs::cat_variant_from_name(variant)
            {
                m.cat_variant = id;
            }
            if let Some(Tag::String(variant)) = c.get("sound_variant")
                && let Some(id) = crate::mobs::cat_sound_variant_from_name(variant)
            {
                m.cat_sound_variant = id;
            }
            if let Some(collar) = c
                .get("CollarColor")
                .and_then(crate::play::commands::snbt::number)
            {
                m.cat_collar = collar.clamp(0.0, 15.0) as u8;
            }
        }
        if species == Species::Wolf {
            if let Some(Tag::String(variant)) = c.get("variant")
                && let Some(id) = crate::mobs::wolf_variant_from_name(variant)
            {
                m.wolf_variant = id;
            }
            if let Some(Tag::String(variant)) = c.get("sound_variant")
                && let Some(id) = crate::mobs::wolf_sound_variant_from_name(variant)
            {
                m.wolf_sound_variant = id;
            }
            if let Some(collar) = c
                .get("CollarColor")
                .and_then(crate::play::commands::snbt::number)
            {
                m.wolf_collar = collar.clamp(0.0, 15.0) as u8;
            }
        }
        if species == Species::Parrot
            && let Some(variant) = c
                .get("Variant")
                .and_then(crate::play::commands::snbt::number)
        {
            m.parrot_variant = crate::mobs::parrot_variant_by_id(variant as i32);
        }
        if let Some(Tag::IntArray(a)) = c.get("Owner")
            && a.len() == 4
        {
            m.owner = Some(a.iter().fold(0u128, |acc, &v| acc << 32 | v as u32 as u128));
        }
    }
    if matches!(species, Species::Cow | Species::Pig | Species::Chicken) {
        if let Some(Tag::String(variant)) = c.get("variant") {
            match species {
                Species::Cow => {
                    if let Some(id) = crate::mobs::cow_variant_from_name(variant) {
                        m.cow_variant = id;
                    }
                }
                Species::Pig => {
                    if let Some(id) = crate::mobs::pig_variant_from_name(variant) {
                        m.pig_variant = id;
                    }
                }
                _ => {
                    if let Some(id) = crate::mobs::chicken_variant_from_name(variant) {
                        m.chicken_variant = id;
                    }
                }
            }
        }
        if let Some(Tag::String(sound)) = c.get("sound_variant") {
            match species {
                Species::Cow => {
                    if let Some(id) = crate::mobs::cow_sound_variant_from_name(sound) {
                        m.cow_sound_variant = id;
                    }
                }
                Species::Pig => {
                    if let Some(id) = crate::mobs::pig_sound_variant_from_name(sound) {
                        m.pig_sound_variant = id;
                    }
                }
                _ => {
                    if let Some(id) = crate::mobs::chicken_sound_variant_from_name(sound) {
                        m.chicken_sound_variant = id;
                    }
                }
            }
        }
    }
    if let Some(Tag::String(n)) = c.get("CustomName") {
        m.custom_name = Some(n.clone());
        if m.species == Species::Vindicator && n == "Johnny" {
            m.vindicator_johnny = true;
        }
    }
    if m.species == Species::Vindicator
        && let Some(Tag::Byte(johnny)) = c.get("Johnny")
    {
        m.vindicator_johnny = *johnny != 0;
    }
    if let Some(Tag::List(list)) = c.get("active_effects") {
        for tag in list {
            let Tag::Compound(e) = tag else { continue };
            let Some(Tag::String(name)) = e.get("id") else {
                continue;
            };
            let Some(&id) = effects.get(name) else {
                continue;
            };
            let amp = match e.get("amplifier") {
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
            m.add_effect(crate::survival::Effect {
                id,
                amplifier: amp,
                duration,
                ambient: matches!(e.get("ambient"), Some(Tag::Byte(v)) if *v != 0),
                particles: !matches!(e.get("show_particles"), Some(Tag::Byte(v)) if *v == 0),
                show_icon: !matches!(e.get("show_icon"), Some(Tag::Byte(v)) if *v == 0),
                age: 0,
            });
        }
    }
    // `Enderman.readAdditionalSaveData`.
    if species == Species::Enderman
        && let Some(Tag::Compound(state)) = c.get("carriedBlockState")
        && let Some(Tag::String(name)) = state.get("Name")
    {
        m.carried_block = blocks.get(name).map(|state| *state as i32);
    }
    equipment_from_nbt(&mut m, c, items);
    (m.health > 0.0).then_some(m)
}

/// `Phantom.readAdditionalSaveData` для `/data merge entity`: отсутствующие
/// ключи не сбрасывают поля.
fn phantom_merge_nbt(m: &mut Mob, nbt: &Compound) {
    if let Some(tag) = nbt.get("anchor_pos") {
        m.phantom_anchor = match tag {
            Tag::IntArray(a) if a.len() == 3 => Some([a[0], a[1], a[2]]),
            Tag::Long(v) => Some(block_pos_from_long(*v)),
            _ => None,
        };
    }
    if let Some(size) = nbt.get("size").and_then(Tag::as_i64) {
        m.set_phantom_size(size as i32);
    }
    if let Some(tag) = nbt.get("Paper.SpawningEntity") {
        m.phantom_spawning_entity = match tag {
            Tag::IntArray(a) if a.len() == 4 => Some(
                a.iter()
                    .fold(0u128, |acc, &v| acc << 32 | v as u32 as u128),
            ),
            _ => None,
        };
    }
    if let Some(Tag::Byte(b)) = nbt.get("Paper.ShouldBurnInDay") {
        m.should_burn_in_day = *b != 0;
    }
}

/// `BlockPos.asLong` → координаты (старый формат `anchor_pos` фантома).
fn block_pos_from_long(l: i64) -> [i32; 3] {
    [
        (l >> 38) as i32,
        ((l << 26) >> 52) as i32,
        ((l << 38) >> 38) as i32,
    ]
}

fn mob_chunk(pos: [f64; 3]) -> (i32, i32) {
    ((pos[0].floor() as i32) >> 4, (pos[2].floor() as i32) >> 4)
}

fn compound_uuid(c: &Compound) -> Option<u128> {
    match c.get("UUID") {
        Some(Tag::IntArray(a)) if a.len() == 4 => {
            Some(a.iter().fold(0u128, |acc, &v| acc << 32 | v as u32 as u128))
        }
        _ => None,
    }
}

fn note_uuids(c: &Compound, seen: &mut std::collections::HashSet<u128>) {
    if let Some(u) = compound_uuid(c) {
        seen.insert(u);
    }
    let Some(list) = c.get("Passengers").and_then(Tag::as_list) else {
        return;
    };
    for tag in list {
        if let Some(p) = tag.as_compound() {
            note_uuids(p, seen);
        }
    }
}

struct PackedMob {
    chunk: (i32, i32),
    ids: Vec<i32>,
    nbt: Compound,
}

/// Живые мобы чанками: наездник лежит в `Passengers` маунта, не отдельной записью.
fn pack_living(
    mobs: &FastMap<i32, MobEntry>,
    mut save: impl FnMut(&MobEntry) -> Compound,
) -> Vec<PackedMob> {
    let mut riders = FastMap::<i32, Vec<i32>>::default();
    for (&id, e) in mobs.iter() {
        if let Some(v) = e.vehicle
            && e.mob.alive()
            && mobs
                .get(&v)
                .is_some_and(|mount| mount.mob.alive() && jockey_pair(mount.mob.species, &e.mob))
        {
            riders.entry(v).or_default().push(id);
        }
    }
    for ids in riders.values_mut() {
        sort_jockeys(mobs, ids);
    }
    let mut out = Vec::new();
    for (&id, e) in mobs.iter().filter(|(_, e)| e.mob.alive()) {
        if e.vehicle
            .and_then(|v| riders.get(&v))
            .is_some_and(|list| list.contains(&id))
        {
            continue;
        }
        let mut ids = vec![id];
        let mut nbt = save(e);
        if let Some(passengers) = riders.get(&id) {
            ids.extend(passengers.iter().copied());
            nbt.insert(
                "Passengers".into(),
                Tag::List(
                    passengers
                        .iter()
                        .map(|rid| Tag::Compound(save(&mobs[rid])))
                        .collect(),
                ),
            );
        }
        out.push(PackedMob {
            chunk: mob_chunk(e.mob.pos),
            ids,
            nbt,
        });
    }
    out
}

/// Мобы, снятые с карты на время выгрузки столбца. Если столбец всё же
/// остался (его правили, пока писали регион), записи возвращаются назад.
pub(super) enum UnloadedMob {
    Live {
        chunk: (i32, i32),
        nbt: Compound,
        entries: Vec<(i32, MobEntry)>,
    },
    Dead {
        chunk: (i32, i32),
        id: i32,
        entry: MobEntry,
    },
    Queued {
        chunk: (i32, i32),
        nbt: Compound,
        loaded: LoadedMob,
    },
}

impl PlayPlan {
    /// Мобы региона из `entities/*.mca`: чанки с записью уже заселены.
    pub(super) fn load_mobs(&self, chunks: Vec<((i32, i32), Compound)>) {
        let mut populated = self.sim().populated.lock().unwrap();
        let mut written = self.sim().entity_written.lock().unwrap();
        // Дедуп по UUID: старые сохранения могли оставить моба в двух чанках.
        let mut known: std::collections::HashSet<u128> = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .values()
            .map(|e| e.mob.uuid)
            .collect();
        register_queued_mobs(&mut known, &self.sim().mobs_loaded.lock().unwrap());
        for (pos, root) in chunks {
            populated.insert(pos);
            // Выгрузка уже забрала мобов в NBT: они новее копии на диске.
            if let Some(saved) = self.sim().parked_mobs.lock().unwrap().get(&pos).cloned() {
                for c in &saved {
                    if self.queue_saved_entity(c, &mut known) {
                        written.insert(pos);
                    }
                }
            }
            let Some(Tag::List(list)) = root.get("Entities") else {
                continue;
            };
            for e in list {
                let Tag::Compound(c) = e else { continue };
                if self.queue_saved_entity(c, &mut known) {
                    written.insert(pos);
                }
            }
        }
    }

    /// Одна сущность из `Entities` или из `parked_mobs`. `false` — дубль UUID
    /// или не разобрали.
    fn queue_saved_entity(
        &self,
        c: &Compound,
        known: &mut std::collections::HashSet<u128>,
    ) -> bool {
        if self.load_boat(c)
            || self.load_minecart(c)
            || self.load_item_frame(c)
            || self.load_painting(c)
            || self.load_armor_stand(c)
            || self.load_villager(c)
        {
            return true;
        }
        let Some(m) = mob_from_nbt_with_blocks(
            c,
            &self.survival.effects,
            &self.survival.item_ids,
            &self.survival.block_defaults,
        ) else {
            return false;
        };
        if !known.insert(m.uuid) {
            return false;
        }
        let riders = saved_jockeys(
            m.species,
            c,
            |tag| {
                mob_from_nbt_with_blocks(
                    tag,
                    &self.survival.effects,
                    &self.survival.item_ids,
                    &self.survival.block_defaults,
                )
            },
            |uuid| known.insert(uuid),
        );
        self.sim()
            .mobs_loaded
            .lock()
            .unwrap()
            .push((MobEntry::saved(m, c), riders));
        true
    }

    /// Сущности генерации: сырой NBT в очередь тика и пометка чанков для
    /// `entities/*.mca` (`entity_new`). Поток генерации не трогает `mobs`.
    pub(crate) fn queue_structure_entities(&self, entities: Vec<Compound>) {
        if entities.is_empty() {
            return;
        }
        let mut chunks = Vec::new();
        for nbt in &entities {
            if let Some(chunk) = structure_entity_chunk(nbt) {
                chunks.push(chunk);
            }
        }
        self.sim()
            .structure_entities
            .lock()
            .unwrap()
            .extend(entities);
        {
            let mut new = self.sim().entity_new.lock().unwrap();
            for chunk in chunks {
                new.insert(chunk);
            }
        }
        self.mark_work();
    }

    /// Одна сущность структуры (`EntitySpawnReason.STRUCTURE`): жители,
    /// вагонетки, рамки и прочее — штатными загрузчиками; мобы — через
    /// `spawn_mob_final_saved` с `finalizeSpawn` и NBT шаблона.
    pub(super) fn spawn_structure_entity_tag(&self, nbt: &Compound) {
        if self.load_boat(nbt)
            || self.load_minecart(nbt)
            || self.load_item_frame(nbt)
            || self.load_painting(nbt)
            || self.load_armor_stand(nbt)
            || self.load_villager(nbt)
        {
            return;
        }
        let Some(id) = nbt.get("id").and_then(Tag::as_str) else {
            return;
        };
        let Some(species) = Species::from_name(id) else {
            return;
        };
        let Ok(pos): Result<[f64; 3], _> = list_f64(nbt.get("Pos")).try_into() else {
            return;
        };
        if !pos.iter().all(|v| v.is_finite()) {
            return;
        }
        let yaw = list_f64(nbt.get("Rotation"))
            .first()
            .copied()
            .unwrap_or(0.0) as f32;
        self.spawn_mob_final_saved(
            species,
            pos,
            yaw,
            false,
            Some("STRUCTURE"),
            true,
            Some(nbt),
            |m| {
                self.apply_mob_nbt(m, nbt);
            },
        );
    }

    /// Регион читают снова, а файл сущностей — нет: мобы остались в `parked_mobs`.
    pub(super) fn requeue_parked_region(&self, region: (i32, i32)) {
        let saved: Vec<Compound> = {
            let parked = self.sim().parked_mobs.lock().unwrap();
            parked
                .iter()
                .filter(|(pos, _)| (pos.0 >> 5, pos.1 >> 5) == region)
                .flat_map(|(_, list)| list.iter().cloned())
                .collect()
        };
        if saved.is_empty() {
            return;
        }
        let mut known = std::collections::HashSet::new();
        {
            let queued = self.sim().mobs_loaded.lock().unwrap();
            register_queued_mobs(&mut known, &queued);
        }
        for e in self.sim().mobs.lock().unwrap().values() {
            known.insert(e.mob.uuid);
        }
        for c in &saved {
            self.queue_saved_entity(c, &mut known);
        }
    }

    /// Заселяет новый чанк (`NaturalSpawner.spawnMobsForChunkGeneration`), один раз.
    pub(super) fn populate_chunk(&self, cx: i32, cz: i32) {
        if self.sim().populated.lock().unwrap().contains(&(cx, cz)) {
            return;
        }
        // Регион с диска помечает свои чанки заселёнными. Читаем его только
        // для отсутствующего столбца: иначе `evicted` у частично выгруженного
        // региона перечитывал бы файл на каждое обращение к живым чанкам.
        if !self
            .dim_state()
            .edited
            .read()
            .unwrap()
            .contains_key(&(cx, cz))
        {
            self.ensure_region(cx, cz);
        }
        // Рельефа ещё нет: не сажать мобов на плоский шаблон (они оказывались
        // в океане, когда настоящий чанк приходил позже).
        let skip = {
            let world = self.dim_state().edited.read().unwrap();
            match world.get(&(cx, cz)) {
                Some((column, _)) => Some(column.skip_initial_mobs),
                None if self.terrain().is_some() => None,
                None => Some(false),
            }
        };
        let Some(skip) = skip else { return };
        if skip {
            // Кастомный генератор запретил начальных мобов
            // (`ChunkGenerator.shouldGenerateMobs`): чанк считается
            // заселённым, чтобы тик/повторная загрузка их не досыпали.
            self.sim().populated.lock().unwrap().insert((cx, cz));
            return;
        }
        if !self.sim().populated.lock().unwrap().insert((cx, cz)) {
            return;
        }
        self.sim().entity_new.lock().unwrap().insert((cx, cz));
        // Список `creature` биома в центре чанка; океан и реки — пустые.
        // Неизвестные виды остаются в весах, их группа просто пропускается.
        let (chance, list): (f32, Vec<SpawnEntry>) = match self
            .chunk_biome(cx, cz)
            .and_then(|b| self.survival.creature_spawns.get(b as usize))
        {
            Some(b) => (
                b.chance,
                b.entries
                    .iter()
                    .map(|(n, w, lo, hi)| (Species::from_name(n), *w, *lo, *hi))
                    .collect(),
            ),
            None if self.survival.creature_spawns.is_empty() => (
                CREATURE_GEN_CHANCE,
                PLAINS_CREATURES
                    .iter()
                    .map(|&(s, w, c)| (Some(s), w, c, c))
                    .collect(),
            ),
            None => return,
        };
        let total: u32 = list.iter().map(|c| c.1).sum();
        if total == 0 {
            return;
        }
        let mut rng = rand::thread_rng();
        use rand::Rng;
        while rng.r#gen::<f32>() < chance {
            let mut pick = rng.gen_range(0..total);
            let &(species, _, lo, hi) = list
                .iter()
                .find(|c| {
                    let hit = pick < c.1;
                    pick = pick.saturating_sub(c.1);
                    hit
                })
                .unwrap_or(&list[0]);
            let count = rng.gen_range(lo..=hi.max(lo));
            let Some(species) = species else { continue };
            let (mut x, mut z) = (
                cx * 16 + rng.gen_range(0..16),
                cz * 16 + rng.gen_range(0..16),
            );
            let (x0, z0) = (x, z);
            for i in 0..count {
                // Разброс группы ±5 блоков внутри чанка.
                for _ in 0..4 {
                    let Some(y) = self.top_solid(x, z) else { break };
                    if self.is_grass([x, y, z]) {
                        let pos = [x as f64 + 0.5, (y + 1) as f64, z as f64 + 0.5];
                        // `AgeableMobGroupData(0.05)`: кроме первого в группе —
                        // 5 % детёнышей.
                        self.spawn_mob(
                            species,
                            pos,
                            rng.r#gen::<f32>() * 360.0,
                            i > 0 && rng.r#gen::<f64>() < 0.05,
                            Some("CHUNK_GEN"),
                        );
                        break;
                    }
                    x = (x + rng.gen_range(0..5) - rng.gen_range(0..5))
                        .clamp(cx * 16, cx * 16 + 15);
                    z = (z + rng.gen_range(0..5) - rng.gen_range(0..5))
                        .clamp(cz * 16, cz * 16 + 15);
                }
                x = (x0 + rng.gen_range(-5..=5)).clamp(cx * 16, cx * 16 + 15);
                z = (z0 + rng.gen_range(-5..=5)).clamp(cz * 16, cz * 16 + 15);
            }
        }
    }

    /// Биом (сетевой ID) в центре чанка на высоте поверхности.
    fn chunk_biome(&self, cx: i32, cz: i32) -> Option<u32> {
        let y = self.top_solid(cx * 16 + 8, cz * 16 + 8)?;
        let world = self.dim_state().edited.read().unwrap();
        let column = world.get(&(cx, cz)).map_or(self.template(), |e| &e.0);
        let ry = ((y - self.min_y()).max(0) as usize).min(column.sections.len() * 16 - 1);
        Some(column.sections[ry / 16].biome_at(2, (ry % 16) / 4, 2))
    }

    /// `animals_spawnable_on` / `EatBlockGoal`: блок травы (любое состояние).
    fn is_grass(&self, pos: [i32; 3]) -> bool {
        self.block(pos)
            .is_some_and(|s| chunkwake_world::has_flag(s, chunkwake_world::flags::GRASS))
    }

    /// Верхний непрозрачный для спавна блок столбца. Один проход по столбцу
    /// под одним замком: `block()` на каждый из 384 блоков брал мьютекс и
    /// пересчитывал ключ, а при заселении чанка это делается на каждую попытку.
    fn top_solid(&self, x: i32, z: i32) -> Option<i32> {
        let world = self.dim_state().edited.read().unwrap();
        let key = (x >> 4, z >> 4);
        let template = self.template();
        let column = world.get(&key).map_or(template, |e| &e.0);
        let sky = |s: u32| {
            !matches!(
                self.state_name(s),
                "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air" | ""
            )
        };
        let (lx, lz) = ((x & 15) as usize, (z & 15) as usize);
        let height = template.height();
        (0..height)
            .rev()
            .find(|&ry| sky(column.block(lx, ry, lz)))
            .map(|ry| ry as i32 + self.min_y())
    }

    /// Чанки `entities/*.mca` измерения `dim` к записи. Измерение задаётся явно:
    /// поток сохранения не знает «текущего» мира, а общее активное измерение
    /// меняется при каждом переходе игрока — сущности Ада уходили в файлы
    /// оверворлда и затирали его списки.
    pub fn unsaved_entities_in(&self, dim: Dimension) -> Vec<((i32, i32), Vec<Compound>)> {
        with_dim(dim, || self.unsaved_entities())
    }

    /// После записи сущностей измерения `dim`.
    pub fn mark_entities_saved_in(&self, dim: Dimension, saved: &[((i32, i32), Vec<Compound>)]) {
        with_dim(dim, || self.mark_entities_saved(saved));
    }

    /// Чанки, где на прошлом сохранении были сущности.
    pub fn entity_chunks_written_in(&self, dim: Dimension) -> Vec<(i32, i32)> {
        with_dim(dim, || {
            self.sim()
                .entity_written
                .lock()
                .unwrap()
                .iter()
                .copied()
                .collect()
        })
    }

    /// Чанки `entities/*.mca` к записи: где есть мобы, где они были и новые заселённые.
    pub fn unsaved_entities(&self) -> Vec<((i32, i32), Vec<Compound>)> {
        let mut by_chunk: HashMap<(i32, i32), Vec<Compound>> = HashMap::new();
        let mobs = self.sim().mobs.lock().unwrap();
        let mut seen = std::collections::HashSet::new();
        for packed in pack_living(&mobs, |e| self.mob_entry_nbt(e)) {
            note_uuids(&packed.nbt, &mut seen);
            by_chunk.entry(packed.chunk).or_default().push(packed.nbt);
        }
        // Снятые вместе со столбцом мобы ещё не в `mobs`, но писать их надо
        // тем же проходом: иначе следующий сейв затрёт чанк пустым списком.
        {
            let parked = self.sim().parked_mobs.lock().unwrap();
            for (pos, list) in parked.iter() {
                for c in list {
                    if compound_uuid(c).is_some_and(|u| seen.contains(&u)) {
                        continue;
                    }
                    note_uuids(c, &mut seen);
                    by_chunk.entry(*pos).or_default().push(c.clone());
                }
            }
        }
        drop(mobs);
        for (pos, c) in self
            .boats_nbt()
            .into_iter()
            .chain(self.minecarts_nbt())
            .chain(self.item_frames_nbt())
            .chain(self.paintings_nbt())
            .chain(self.armor_stands_nbt())
            .chain(self.villagers_nbt())
        {
            by_chunk.entry(pos).or_default().push(c);
        }
        for &pos in self.sim().entity_written.lock().unwrap().iter() {
            by_chunk.entry(pos).or_default();
        }
        for &pos in self.sim().entity_new.lock().unwrap().iter() {
            by_chunk.entry(pos).or_default();
        }
        by_chunk.into_iter().collect()
    }

    /// После записи: запомнить, где теперь лежат мобы.
    pub fn mark_entities_saved(&self, saved: &[((i32, i32), Vec<Compound>)]) {
        let mut written = self.sim().entity_written.lock().unwrap();
        written.clear();
        written.extend(saved.iter().filter(|(_, l)| !l.is_empty()).map(|(p, _)| *p));
        let mut new = self.sim().entity_new.lock().unwrap();
        for (p, _) in saved {
            new.remove(p);
        }
    }

    fn mob_entry_nbt(&self, e: &MobEntry) -> Compound {
        let mut nbt = mob_to_nbt_with_blocks(
            &e.mob,
            &self.survival.effects,
            &self.item_names,
            &self.survival.block_names,
        );
        if !e.tags.is_empty() {
            nbt.insert(
                "Tags".into(),
                Tag::List(e.tags.iter().cloned().map(Tag::String).collect()),
            );
        }
        if let Some(pdc) = &e.pdc {
            nbt.insert("BukkitValues".into(), Tag::Compound(pdc.clone()));
        }
        nbt
    }

    fn pack_loaded_nbt(&self, mount: &MobEntry, riders: &[MobEntry]) -> Compound {
        let mut nbt = self.mob_entry_nbt(mount);
        if !riders.is_empty() {
            nbt.insert(
                "Passengers".into(),
                Tag::List(
                    riders
                        .iter()
                        .map(|r| Tag::Compound(self.mob_entry_nbt(r)))
                        .collect(),
                ),
            );
        }
        nbt
    }

    /// Забирает мобов столбцов, которые выгрузка собирается снять.
    /// В `parked_mobs` они попадают только после `finish_unloaded_mobs`.
    pub(super) fn take_unloaded_mobs(
        &self,
        sim: &DimSim,
        revs: &[((i32, i32), u64)],
    ) -> Vec<UnloadedMob> {
        let chunks: FastSet<(i32, i32)> = revs.iter().map(|(p, _)| *p).collect();
        if chunks.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        {
            let mut queued = sim.mobs_loaded.lock().unwrap();
            let pending = std::mem::take(&mut *queued);
            for item in pending {
                let chunk = mob_chunk(item.0.mob.pos);
                if chunks.contains(&chunk) {
                    let nbt = self.pack_loaded_nbt(&item.0, &item.1);
                    out.push(UnloadedMob::Queued {
                        chunk,
                        nbt,
                        loaded: item,
                    });
                } else {
                    queued.push(item);
                }
            }
        }
        let mut mobs = sim.mobs.lock().unwrap();
        let packed = pack_living(&mobs, |e| self.mob_entry_nbt(e));
        let mut pull = Vec::new();
        let mut live = Vec::new();
        for packed in packed {
            if !chunks.contains(&packed.chunk) {
                continue;
            }
            pull.extend(packed.ids.iter().copied());
            live.push(packed);
        }
        let mut pulled: FastMap<i32, MobEntry> = FastMap::default();
        for id in pull {
            if let Some(e) = mobs.remove(&id) {
                pulled.insert(id, e);
            }
        }
        let dead: Vec<i32> = mobs
            .iter()
            .filter(|(_, e)| !e.mob.alive() && chunks.contains(&mob_chunk(e.mob.pos)))
            .map(|(id, _)| *id)
            .collect();
        for id in dead {
            if let Some(entry) = mobs.remove(&id) {
                let chunk = mob_chunk(entry.mob.pos);
                out.push(UnloadedMob::Dead { chunk, id, entry });
            }
        }
        drop(mobs);
        for packed in live {
            let entries = packed
                .ids
                .into_iter()
                .filter_map(|id| pulled.remove(&id).map(|e| (id, e)))
                .collect();
            out.push(UnloadedMob::Live {
                chunk: packed.chunk,
                nbt: packed.nbt,
                entries,
            });
        }
        out
    }

    /// Оставляет NBT снятых мобов для сейва либо возвращает их, если столбец уцелел.
    pub(super) fn finish_unloaded_mobs(
        &self,
        sim: &DimSim,
        taken: Vec<UnloadedMob>,
        skipped: &FastSet<(i32, i32)>,
    ) {
        if taken.is_empty() {
            return;
        }
        let mut back_queue = Vec::new();
        let mut back_live = Vec::new();
        let mut park: FastMap<(i32, i32), Vec<Compound>> = FastMap::default();
        for item in taken {
            match item {
                UnloadedMob::Queued { chunk, nbt, loaded } => {
                    if skipped.contains(&chunk) {
                        back_queue.push(loaded);
                    } else {
                        park.entry(chunk).or_default().push(nbt);
                    }
                }
                UnloadedMob::Dead { chunk, id, entry } => {
                    if skipped.contains(&chunk) {
                        back_live.push((id, entry));
                    }
                }
                UnloadedMob::Live {
                    chunk,
                    nbt,
                    entries,
                } => {
                    if skipped.contains(&chunk) {
                        back_live.extend(entries);
                    } else {
                        park.entry(chunk).or_default().push(nbt);
                    }
                }
            }
        }
        if !back_queue.is_empty() {
            sim.mobs_loaded.lock().unwrap().extend(back_queue);
        }
        if !back_live.is_empty() {
            let mut mobs = sim.mobs.lock().unwrap();
            for (id, entry) in back_live {
                mobs.insert(id, entry);
            }
        }
        if !park.is_empty() {
            let mut parked = sim.parked_mobs.lock().unwrap();
            for (chunk, list) in park {
                parked.insert(chunk, list);
            }
        }
    }
}

impl PlayPlan {
    /// Запросы плагинов к мобам:
    /// `spawn вид x y z yaw` → id; `get id` → строка состояния (пусто — моба нет);
    /// `list` → строки `id вид x y z`; `set id поле значение…` → `1`/`0`.
    fn effective_mob_max_health(&self, uuid: u128, species_max: f32) -> f32 {
        self.attribute_base(
            Uuid::from_u128(uuid),
            "minecraft:max_health",
            f64::from(species_max),
        ) as f32
    }

    /// Путь для `Pathfinder` API: тот же A*, что у ИИ, но без целей.
    fn mob_plugin_path(
        &self,
        id: i32,
        target: [i32; 3],
        reach: i32,
    ) -> Option<crate::mobs::path::Path> {
        let (mob, difficulty) = {
            let mobs = self.sim().mobs.lock().unwrap();
            let e = mobs.get(&id)?;
            (e.mob.clone(), self.difficulty().id())
        };
        if !mob.alive() {
            return None;
        }
        self.with_world(|w| {
            let shape = |c: [i32; 3]| self.shape_at(w.block(c), c);
            let water = |c: [i32; 3]| self.water_at(w.block(c));
            let cell = |c: [i32; 3]| self.cell_at(w.block(c), c);
            let world = mb::World {
                shape: &shape,
                water: &water,
                cell: Some(&cell),
                info: None,
                min_y: self.min_y(),
            };
            let feet = [
                mob.pos[0].floor() as i32,
                mob.pos[1].floor() as i32,
                mob.pos[2].floor() as i32,
            ];
            let mut walk = mb::walker(&mob, &world, difficulty, water(feet));
            if let Some(v) = mob.nav.can_open_doors {
                walk.can_open_doors = v;
            }
            if let Some(v) = mob.nav.can_pass_doors {
                walk.can_pass_doors = v;
            }
            if let Some(v) = mob.nav.can_float {
                walk.can_float = v;
            }
            mb::path::find_path(
                &world,
                &walk,
                &[target],
                16.0,
                reach.max(0),
                256,
                1.0,
                mob.nav.kind,
            )
        })
    }

    pub(super) fn mob_request(&self, line: &str) -> String {
        let f: Vec<&str> = line.split(' ').collect();
        let num = |i: usize| f.get(i).and_then(|v| v.parse::<f64>().ok());
        match f.first().copied() {
            Some("spawn") => {
                let (Some(species), Some(x), Some(y), Some(z)) = (
                    f.get(1).and_then(|n| Species::from_name(n)),
                    num(2),
                    num(3),
                    num(4),
                ) else {
                    return String::new();
                };
                let yaw = num(5).unwrap_or(0.0) as f32;
                self.spawn_mob(species, [x, y, z], yaw, false, None)
                    .map_or(String::new(), |id| id.to_string())
            }
            // `list после`: мобы с ID больше `после` по возрастанию, кусок до 7 КБ.
            Some("list") => {
                let after = f
                    .get(1)
                    .and_then(|v| v.parse::<i32>().ok())
                    .unwrap_or(i32::MIN);
                let mobs = self.sim().mobs.lock().unwrap();
                let mut ids: Vec<i32> = mobs
                    .iter()
                    .filter(|(id, e)| **id > after && e.mob.alive())
                    .map(|(id, _)| *id)
                    .collect();
                ids.sort_unstable();
                let mut out = String::new();
                for id in ids {
                    let e = &mobs[&id];
                    let [x, y, z] = e.mob.pos;
                    let line = format!("{id} {} {x} {y} {z}\n", e.mob.species.short());
                    if out.len() + line.len() > 7000 {
                        break;
                    }
                    out.push_str(&line);
                }
                out
            }
            Some("tags") => {
                let Some(id) = f.get(1).and_then(|v| v.parse::<i32>().ok()) else {
                    return String::new();
                };
                let tags = self
                    .sim()
                    .mobs
                    .lock()
                    .unwrap()
                    .get(&id)
                    .map_or_else(Vec::new, |e| e.tags.clone());
                serde_json::to_string(&tags).unwrap_or_else(|_| "[]".into())
            }
            Some("tag") => {
                let Some(id) = f.get(1).and_then(|v| v.parse::<i32>().ok()) else {
                    return String::new();
                };
                let Some(action) = f.get(2).copied() else {
                    return String::new();
                };
                let prefix = format!("tag {id} {action} ");
                let Some(tag) = line
                    .strip_prefix(&prefix)
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
                else {
                    return String::new();
                };
                let mut mobs = self.sim().mobs.lock().unwrap();
                let Some(e) = mobs.get_mut(&id) else {
                    return String::new();
                };
                match action {
                    "add" => {
                        if e.tags.iter().any(|t| t == tag) {
                            "0".into()
                        } else {
                            e.tags.push(tag.to_owned());
                            "1".into()
                        }
                    }
                    "remove" => {
                        let before = e.tags.len();
                        e.tags.retain(|t| t != tag);
                        if e.tags.len() == before { "0" } else { "1" }.into()
                    }
                    _ => String::new(),
                }
            }
            Some("pdc") => {
                let Some(id) = f.get(1).and_then(|v| v.parse::<i32>().ok()) else {
                    return String::new();
                };
                let prefix = format!("pdc {id}");
                let json = line.strip_prefix(&prefix).map(str::trim).unwrap_or("");
                let mut mobs = self.sim().mobs.lock().unwrap();
                let Some(e) = mobs.get_mut(&id) else {
                    return String::new();
                };
                if json.is_empty() {
                    return e.pdc.as_ref().map_or_else(String::new, |c| {
                        crate::stack_nbt::typed_compound(c).to_string()
                    });
                }
                let Some(c) = serde_json::from_str(json)
                    .ok()
                    .and_then(|v| crate::stack_nbt::untyped_compound(&v))
                else {
                    return "0".into();
                };
                e.pdc = (!c.is_empty()).then_some(c);
                "1".into()
            }
            Some("get") => {
                let Some(id) = f.get(1).and_then(|v| v.parse::<i32>().ok()) else {
                    return String::new();
                };
                let mobs = self.sim().mobs.lock().unwrap();
                let Some(e) = mobs.get(&id) else {
                    return String::new();
                };
                let m = &e.mob;
                let [x, y, z] = m.pos;
                // вид uuid x y z yaw pitch здоровье макс возраст стрижена цвет мёртв любовь размер\nимя
                format!(
                    "{} {} {x} {y} {z} {} {} {} {} {} {} {} {} {} {}\n{}",
                    m.species.short(),
                    Uuid::from_u128(m.uuid),
                    m.yaw,
                    m.pitch,
                    m.health,
                    self.effective_mob_max_health(m.uuid, m.max_health()),
                    m.age,
                    u8::from(m.sheared),
                    m.color,
                    u8::from(!m.alive()),
                    m.love,
                    m.cube_size,
                    m.custom_name.as_deref().unwrap_or("")
                )
            }
            Some("tamed") => {
                let Some(id) = f.get(1).and_then(|v| v.parse::<i32>().ok()) else {
                    return String::new();
                };
                let mobs = self.sim().mobs.lock().unwrap();
                let Some(e) = mobs.get(&id) else {
                    return String::new();
                };
                format!(
                    "{} {}",
                    u8::from(e.mob.tamed),
                    e.mob.owner.map_or_else(
                        || "-".to_owned(),
                        |owner| Uuid::from_u128(owner).to_string()
                    )
                )
            }
            Some("sitting") => {
                let Some(id) = f.get(1).and_then(|v| v.parse::<i32>().ok()) else {
                    return String::new();
                };
                let mobs = self.sim().mobs.lock().unwrap();
                mobs.get(&id)
                    .map_or_else(String::new, |e| u8::from(e.mob.sitting).to_string())
            }
            Some("effects") => {
                let Some(id) = f.get(1).and_then(|v| v.parse::<i32>().ok()) else {
                    return String::new();
                };
                let mobs = self.sim().mobs.lock().unwrap();
                let Some(e) = mobs.get(&id) else {
                    return String::new();
                };
                e.mob
                    .effects
                    .iter()
                    .filter_map(|fx| {
                        let name = self.effect_name(fx.id)?;
                        Some(format!(
                            "{name} {} {} {} {} {}",
                            fx.amplifier,
                            fx.duration,
                            u8::from(fx.ambient),
                            u8::from(fx.particles),
                            u8::from(fx.show_icon)
                        ))
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            }
            Some("haseffect") => {
                let (Some(id), Some(name)) = (
                    f.get(1).and_then(|v| v.parse::<i32>().ok()),
                    f.get(2).copied(),
                ) else {
                    return "0".into();
                };
                let Some(&effect) = self.survival.effects.get(name) else {
                    return "0".into();
                };
                let mobs = self.sim().mobs.lock().unwrap();
                mobs.get(&id).map_or_else(
                    || "0".into(),
                    |e| u8::from(e.mob.has_effect(effect)).to_string(),
                )
            }
            Some("addeffect") => {
                let (Some(id), Some(name)) = (
                    f.get(1).and_then(|v| v.parse::<i32>().ok()),
                    f.get(2).copied(),
                ) else {
                    return "0".into();
                };
                let Some(&effect) = self.survival.effects.get(name) else {
                    return "0".into();
                };
                let amplifier = f.get(3).and_then(|v| v.parse::<u8>().ok()).unwrap_or(0);
                let duration = f.get(4).and_then(|v| v.parse::<i32>().ok()).unwrap_or(0);
                if duration == 0 {
                    return "0".into();
                }
                let flag = |i: usize| f.get(i).copied() != Some("0");
                let effect = crate::survival::Effect {
                    id: effect,
                    amplifier,
                    duration,
                    ambient: flag(5),
                    particles: flag(6),
                    show_icon: flag(7),
                    age: 0,
                };
                {
                    let mut mobs = self.sim().mobs.lock().unwrap();
                    let Some(e) = mobs.get_mut(&id) else {
                        return "0".into();
                    };
                    e.mob.add_effect(effect);
                }
                self.refresh_mob_effects(id);
                "1".into()
            }
            Some("removeeffect") => {
                let (Some(id), Some(name)) = (
                    f.get(1).and_then(|v| v.parse::<i32>().ok()),
                    f.get(2).copied(),
                ) else {
                    return "0".into();
                };
                let Some(&effect) = self.survival.effects.get(name) else {
                    return "0".into();
                };
                let removed = {
                    let mut mobs = self.sim().mobs.lock().unwrap();
                    let Some(e) = mobs.get_mut(&id) else {
                        return "0".into();
                    };
                    let before = e.mob.effects.len();
                    e.mob.effects.retain(|fx| fx.id != effect);
                    e.mob.effects.len() != before
                };
                if removed {
                    self.refresh_mob_effects(id);
                }
                u8::from(removed).to_string()
            }
            Some("cleareffects") => {
                let Some(id) = f.get(1).and_then(|v| v.parse::<i32>().ok()) else {
                    return "0".into();
                };
                let cleared = {
                    let mut mobs = self.sim().mobs.lock().unwrap();
                    let Some(e) = mobs.get_mut(&id) else {
                        return "0".into();
                    };
                    let had = !e.mob.effects.is_empty();
                    e.mob.effects.clear();
                    had
                };
                if cleared {
                    self.refresh_mob_effects(id);
                }
                u8::from(cleared).to_string()
            }
            Some("pathfind") => {
                let (Some(id), Some(x), Some(y), Some(z)) = (
                    f.get(1).and_then(|v| v.parse::<i32>().ok()),
                    num(2),
                    num(3),
                    num(4),
                ) else {
                    return String::new();
                };
                let reach = f.get(5).and_then(|v| v.parse::<i32>().ok()).unwrap_or(1);
                let target = [x.floor() as i32, y.floor() as i32, z.floor() as i32];
                self.mob_plugin_path(id, target, reach)
                    .map_or_else(String::new, |p| mob_path_reply(&p))
            }
            Some("path") => {
                let Some(id) = f.get(1).and_then(|v| v.parse::<i32>().ok()) else {
                    return String::new();
                };
                let mobs = self.sim().mobs.lock().unwrap();
                let Some(e) = mobs.get(&id) else {
                    return String::new();
                };
                match &e.mob.nav.path {
                    Some(p) if !p.is_done() => mob_path_reply(p),
                    _ => String::new(),
                }
            }
            Some("stoppath") => {
                let Some(id) = f.get(1).and_then(|v| v.parse::<i32>().ok()) else {
                    return "0".into();
                };
                let mut mobs = self.sim().mobs.lock().unwrap();
                let Some(e) = mobs.get_mut(&id) else {
                    return "0".into();
                };
                e.mob.nav.stop();
                e.mob.nav.target = None;
                "1".into()
            }
            Some("pathflags") => {
                let Some(id) = f.get(1).and_then(|v| v.parse::<i32>().ok()) else {
                    return String::new();
                };
                let mobs = self.sim().mobs.lock().unwrap();
                let Some(e) = mobs.get(&id) else {
                    return String::new();
                };
                let open = e.mob.nav.can_open_doors.unwrap_or(e.mob.can_break_doors);
                let pass = e.mob.nav.can_pass_doors.unwrap_or(true);
                let float = e
                    .mob
                    .nav
                    .can_float
                    .unwrap_or_else(|| e.mob.species.can_float());
                format!("{} {} {}", u8::from(open), u8::from(pass), u8::from(float))
            }
            Some("setpathflag") => {
                let (Some(id), Some(name), Some(on)) = (
                    f.get(1).and_then(|v| v.parse::<i32>().ok()),
                    f.get(2).copied(),
                    f.get(3).copied(),
                ) else {
                    return "0".into();
                };
                let on = on != "0";
                let mut mobs = self.sim().mobs.lock().unwrap();
                let Some(e) = mobs.get_mut(&id) else {
                    return "0".into();
                };
                match name {
                    "open" => e.mob.nav.can_open_doors = Some(on),
                    "pass" => e.mob.nav.can_pass_doors = Some(on),
                    "float" => e.mob.nav.can_float = Some(on),
                    _ => return "0".into(),
                }
                "1".into()
            }
            Some("movepath") => {
                let (Some(id), Some(next), Some(reached), Some(speed)) = (
                    f.get(1).and_then(|v| v.parse::<i32>().ok()),
                    f.get(2).and_then(|v| v.parse::<usize>().ok()),
                    f.get(3).and_then(|v| v.parse::<u8>().ok()),
                    f.get(4).and_then(|v| v.parse::<f64>().ok()),
                ) else {
                    return "0".into();
                };
                let nums: Vec<i32> = f
                    .get(5..)
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|v| v.parse().ok())
                    .collect();
                if nums.is_empty() || !nums.len().is_multiple_of(3) {
                    return "0".into();
                }
                let nodes: Vec<([i32; 3], crate::mobs::path::PathType)> = nums
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .map(|c| ([c[0], c[1], c[2]], crate::mobs::path::PathType::Walkable))
                    .collect();
                let Some(target) = nodes.last().map(|(p, _)| *p) else {
                    return "0".into();
                };
                let path = crate::mobs::path::Path {
                    nodes,
                    next,
                    target,
                    reached: reached != 0,
                    dist_to_target: 0.0,
                };
                let mut mobs = self.sim().mobs.lock().unwrap();
                let Some(e) = mobs.get_mut(&id) else {
                    return "0".into();
                };
                e.mob.nav.path = Some(path);
                e.mob.nav.target = Some(target);
                e.mob.nav.speed = speed;
                e.mob.nav.to_position = None;
                "1".into()
            }
            Some("equip") => {
                let Some(id) = f.get(1).and_then(|v| v.parse::<i32>().ok()) else {
                    return String::new();
                };
                let Some(slot) = f.get(2) else {
                    return String::new();
                };
                let Some(index) = mb::EQUIPMENT_SLOTS
                    .iter()
                    .position(|(name, _)| name == slot)
                else {
                    return String::new();
                };
                let mobs = self.sim().mobs.lock().unwrap();
                mobs.get(&id)
                    .and_then(|e| e.mob.item(index))
                    .map_or_else(String::new, |stack| {
                        crate::stack_nbt::to_line(stack, self.item_name(stack.item))
                    })
            }
            Some("dropchance") => {
                let Some(id) = f.get(1).and_then(|v| v.parse::<i32>().ok()) else {
                    return String::new();
                };
                let Some(slot) = f.get(2) else {
                    return String::new();
                };
                let Some(index) = mb::EQUIPMENT_SLOTS
                    .iter()
                    .position(|(name, _)| name == slot)
                else {
                    return String::new();
                };
                let mobs = self.sim().mobs.lock().unwrap();
                mobs.get(&id)
                    .map_or_else(String::new, |e| e.mob.drop_chance(index).to_string())
            }
            Some("setequip") => {
                let Some(id) = f.get(1).and_then(|v| v.parse::<i32>().ok()) else {
                    return "0".into();
                };
                let Some(slot) = f.get(2) else {
                    return "0".into();
                };
                let Some(index) = mb::EQUIPMENT_SLOTS
                    .iter()
                    .position(|(name, _)| name == slot)
                else {
                    return "0".into();
                };
                let line = f.get(3..).map_or_else(String::new, |rest| rest.join(" "));
                let stack = if line.trim().is_empty() {
                    None
                } else {
                    crate::stack_nbt::from_line(&line, |name| self.item_id(name))
                };
                {
                    let mut mobs = self.sim().mobs.lock().unwrap();
                    let Some(e) = mobs.get_mut(&id) else {
                        return "0".into();
                    };
                    e.mob.set_item(index, stack);
                }
                let network = mb::EQUIPMENT_SLOTS[index].1;
                self.hub.send_about(
                    id,
                    play::set_equipment(self.ids.set_equipment, id, &[(network, stack)]),
                );
                "1".into()
            }
            Some("setdropchance") => {
                let Some(id) = f.get(1).and_then(|v| v.parse::<i32>().ok()) else {
                    return "0".into();
                };
                let Some(slot) = f.get(2) else {
                    return "0".into();
                };
                let Some(index) = mb::EQUIPMENT_SLOTS
                    .iter()
                    .position(|(name, _)| name == slot)
                else {
                    return "0".into();
                };
                let chance = num(3).unwrap_or(f64::from(mb::DEFAULT_DROP_CHANCE)) as f32;
                let mut mobs = self.sim().mobs.lock().unwrap();
                let Some(e) = mobs.get_mut(&id) else {
                    return "0".into();
                };
                if let Some(slot) = e.mob.drop_chances.get_mut(index) {
                    *slot = chance.max(0.0);
                }
                "1".into()
            }
            Some("set") => {
                let Some(id) = f.get(1).and_then(|v| v.parse::<i32>().ok()) else {
                    return "0".into();
                };
                if f.get(2) == Some(&"remove") {
                    let gone = self.sim().mobs.lock().unwrap().remove(&id);
                    if let Some(entry) = &gone {
                        if let Some(ids) = self.removed_mob_passengers(id, entry)
                            && let Some(v) = entry.vehicle
                        {
                            self.hub.send_about(
                                v,
                                play::set_passengers(self.ids.set_passengers, v, &ids),
                            );
                        }
                        self.hub.remove_tracked(&[id]);
                    }
                    return if gone.is_some() { "1" } else { "0" }.into();
                }
                let mut moved = None;
                let mut died = false;
                {
                    let mut mobs = self.sim().mobs.lock().unwrap();
                    let Some(e) = mobs.get_mut(&id) else {
                        return "0".into();
                    };
                    let m = &mut e.mob;
                    match f.get(2).copied() {
                        Some("health") => {
                            let h = num(3).unwrap_or(0.0) as f32;
                            let max = self.effective_mob_max_health(m.uuid, m.max_health());
                            m.health = h.clamp(0.0, max.max(0.0));
                            if m.health <= 0.0 && m.alive() {
                                m.death_time = 1;
                                died = true;
                            }
                        }
                        Some("damage") => {
                            died = mb::hurt(
                                m,
                                num(3).unwrap_or(0.0) as f32,
                                mb::Source::default(),
                                0.0,
                            ) == Some(true);
                        }
                        Some("pos") => {
                            if let (Some(x), Some(y), Some(z)) = (num(3), num(4), num(5)) {
                                m.pos = [x, y, z];
                                m.vel = [0.0; 3];
                                m.yaw = num(6).unwrap_or(m.yaw as f64) as f32;
                                m.pitch = num(7).unwrap_or(m.pitch as f64) as f32;
                                m.head_yaw = m.yaw;
                                m.nav.stop();
                                e.sent = play::quantize(m.pos);
                                moved = Some((m.pos, m.yaw, m.pitch, m.on_ground));
                            }
                        }
                        Some("age") => m.age = num(3).unwrap_or(0.0) as i32,
                        Some("love") => m.love = num(3).unwrap_or(0.0) as i32,
                        Some("sheared") => m.sheared = f.get(3) == Some(&"1"),
                        Some("color") => m.color = num(3).unwrap_or(0.0) as u8 & 15,
                        // `CraftSlime.setSize`: `setSize(size, true)`.
                        Some("size") if m.species.is_cube() => {
                            m.set_size(num(3).unwrap_or(1.0) as i32, true);
                        }
                        Some("name") => {
                            let name = f[3..].join(" ");
                            m.custom_name = (!name.is_empty()).then_some(name);
                            if m.species == Species::Vindicator
                                && m.custom_name.as_deref() == Some("Johnny")
                            {
                                m.vindicator_johnny = true;
                            }
                        }
                        Some("tamed") => {
                            m.tamed = f.get(3) == Some(&"1");
                            if !m.tamed {
                                m.owner = None;
                            }
                        }
                        Some("sitting") => m.sitting = f.get(3) == Some(&"1"),
                        Some("owner") => match f.get(3).copied() {
                            Some("-") | None => {
                                m.owner = None;
                                m.tamed = false;
                            }
                            Some(owner) => {
                                let Ok(owner) = Uuid::parse_str(owner) else {
                                    return "0".into();
                                };
                                m.owner = Some(owner.as_u128());
                                m.tamed = true;
                            }
                        },
                        _ => return "0".into(),
                    }
                }
                if let Some((pos, yaw, pitch, ground)) = moved {
                    self.hub.send_about(
                        id,
                        play::teleport_entity(
                            self.ids.teleport_entity,
                            id,
                            pos,
                            yaw,
                            pitch,
                            ground,
                        ),
                    );
                    self.hub
                        .send(None, play::rotate_head(self.ids.rotate_head, id, yaw));
                }
                if died {
                    self.hub
                        .send_about(id, inv::entity_event(self.ids.entity_event, id, 3));
                }
                self.refresh_mob(id);
                "1".into()
            }
            _ => String::new(),
        }
    }
}

/// Освещение для спавна монстров в этом тике и измерении.
#[derive(Clone, Copy)]
struct SpawnLight {
    darken: i32,
    thundering: bool,
    rules: mb::MonsterLight,
    /// Точка спавна мира: ближе 24 блоков к ней никто не появляется.
    world_spawn: Option<[f64; 3]>,
}

impl PlayPlan {
    /// Затемнение неба сейчас (`Level.skyDarken`): по таймлайну дня и погоде. В Аду и Краю времени суток нет — «светло снаружи» там не
    /// бывает, поэтому 11, как ночью.
    pub(crate) fn sky_darken_now(&self, dim: Dimension, rain: bool, thunder: bool) -> i32 {
        if dim.environment() != DynamicEnvironment::Normal {
            return 11;
        }
        let day = self.day_time.load(Ordering::Relaxed).rem_euclid(24000) as f32;
        mb::sky_darken(day, f32::from(u8::from(rain)), f32::from(u8::from(thunder)))
    }

    /// Прямая видимость (`ClipContext.Block.COLLIDER`): точки отрезка через
    /// каждые 0.2 блока не попадают в коробки коллизии. Стекло видимость
    /// закрывает, трава и цветы — нет.
    /// `ProjectileUtil.getEntityHitResult` для `PlayerPredicate.lookingAt`:
    /// имя сущности, на которую смотрит игрок (до 100 блоков, с проверкой
    /// линии видимости).
    pub(super) fn looking_at_entity(&self, uuid: Uuid) -> Option<&'static str> {
        let (feet, yaw, pitch) = self.player_at(uuid)?;
        let eye = eye_of(feet);
        let dir = crate::arrows::aim(f64::from(yaw), f64::from(pitch), 0.0);
        type LookMob = (i32, [f64; 3], (f64, f64), &'static str);
        let mobs: Vec<LookMob> = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, e)| e.mob.alive())
            .map(|(&id, e)| (id, e.mob.pos, e.mob.size(), e.mob.species.name()))
            .collect();
        let mut best: Option<(f64, &'static str, [f64; 3], f64)> = None;
        for (_id, pos, size, name) in mobs {
            if let Some(t) = ray_aabb(eye, dir, pos, size, 1.0)
                && t <= 100.0
                && best.as_ref().is_none_or(|(bt, _, _, _)| t < *bt)
            {
                best = Some((t, name, pos, size.1));
            }
        }
        let (_, name, pos, height) = best?;
        let target = [pos[0], pos[1] + height * 0.85, pos[2]];
        self.with_world(|w| self.clear_line(w, eye, target))
            .then_some(name)
    }

    fn clear_line(&self, w: &WorldView<'_>, from: [f64; 3], to: [f64; 3]) -> bool {
        let d = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
        let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        let steps = (len / 0.2).ceil().max(1.0) as usize;
        for i in 1..steps {
            let t = i as f64 / steps as f64;
            let p = [from[0] + d[0] * t, from[1] + d[1] * t, from[2] + d[2] * t];
            let cell = p.map(|v| v.floor() as i32);
            let local = [
                p[0] - f64::from(cell[0]),
                p[1] - f64::from(cell[1]),
                p[2] - f64::from(cell[2]),
            ];
            let hit = self
                .shape_at(w.block(cell), cell)
                .iter()
                .any(|b| (0..3).all(|a| local[a] >= b[a] && local[a] <= b[a + 3]));
            if hit {
                return false;
            }
        }
        true
    }

    /// `Entity.thunderHit` для мобов: 5 урона, огонь на 8 секунд,
    /// крипер заряжается. Область — `AABB(pos).inflate(3)` вверх до `y + 9`.
    pub(super) fn lightning_mobs(&self, at: [f64; 3], bolt: i32) {
        // `LightningBolt`: AABB x±3, y−3…+6, z±3.
        let lo = [at[0] - 3.0, at[1] - 3.0, at[2] - 3.0];
        let hi = [at[0] + 3.0, at[1] + 6.0, at[2] + 3.0];
        let touches = |pos: [f64; 3], (w, h): (f64, f64)| {
            let mlo = [pos[0] - w / 2.0, pos[1], pos[2] - w / 2.0];
            let mhi = [pos[0] + w / 2.0, pos[1] + h, pos[2] + w / 2.0];
            !(0..3).any(|k| mlo[k] >= hi[k] || mhi[k] <= lo[k])
        };
        let peaceful = self.difficulty().id() == 0;
        let mut hits = Vec::new();
        let mut pigs = Vec::new();
        let mut conversions = Vec::new();
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            for (&id, e) in mobs.iter_mut() {
                if !e.mob.alive() {
                    continue;
                }
                let mpos = e.mob.pos;
                if !touches(mpos, e.mob.size()) {
                    continue;
                }
                // `Pig.thunderHit`: вне мирной сложности — зомби-пиглин
                // вместо урона.
                if e.mob.species == Species::Pig && !peaceful {
                    pigs.push(id);
                    continue;
                }
                // `CopperGolem.thunderHit`: молния откатывает окисление на
                // одну стадию (кроме unaffected), один раз на молнию;
                // следующий таймер окисления сбрасывается.
                if e.mob.species == Species::CopperGolem && e.mob.golem_last_lightning != Some(bolt)
                {
                    e.mob.golem_last_lightning = Some(bolt);
                    if e.mob.weather_state != crate::mobs::WeatherState::Unaffected {
                        e.mob.weather_state = e.mob.weather_state.previous();
                        e.mob.next_weather_age = -1;
                    }
                }
                // `MushroomCow.thunderHit`: красный <-> бурый, раз на молнию.
                if e.mob.species == Species::Mooshroom
                    && e.mob.mooshroom_last_lightning != Some(bolt)
                {
                    e.mob.mooshroom_brown = !e.mob.mooshroom_brown;
                    e.mob.mooshroom_last_lightning = Some(bolt);
                    conversions.push((id, e.mob.pos));
                }
                // `Turtle.thunderHit`: молния убивает черепаху без огня.
                let turtle = e.mob.species == Species::Turtle;
                let damage = if turtle { f32::MAX } else { 5.0 };
                let died = mb::hurt(&mut e.mob, damage, mb::Source::default(), 0.0) == Some(true);
                if !turtle {
                    e.environment.burning = e.environment.burning.max(160);
                }
                if e.mob.species == Species::Creeper {
                    e.mob.powered = true;
                }
                hits.push((
                    id,
                    (
                        e.mob.sound(if died { "death" } else { "hurt" }),
                        mpos,
                        e.mob.volume(),
                        e.mob.is_baby(),
                        sound_source(e.mob.species),
                    ),
                    died,
                ));
            }
        }
        for (id, pos) in conversions {
            self.play_sound(
                None,
                "minecraft:entity.mooshroom.convert",
                crate::sounds::NEUTRAL,
                pos,
                2.0,
                1.0,
            );
            self.refresh_mob_meta(id);
        }
        for (id, (name, pos, volume, baby, source), died) in hits {
            self.hub
                .send_about(id, play::hurt_animation(self.ids.hurt_animation, id, 0.0));
            self.refresh_mob(id);
            self.play_sound(None, &name, source, pos, volume, mob_pitch(baby));
            self.emit_vibration(pos, "minecraft:entity_damage");
            if died {
                self.emit_vibration(pos, "minecraft:entity_die");
            }
        }
        for id in pigs {
            self.lightning_pig(id);
        }
        // `Villager.thunderHit`: вне мирной — ведьма; в мирной и у
        // странствующего торговца — обычный `Entity.thunderHit` (5 урона).
        let struck: Vec<(i32, bool)> = self
            .sim()
            .villagers
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, v)| touches(v.pos, (0.6, 1.95)))
            .map(|(&id, v)| {
                (
                    id,
                    !peaceful && v.trader == super::villagers::TraderKind::Villager,
                )
            })
            .collect();
        for (id, convert) in struck {
            if convert {
                self.lightning_villager(id);
            } else {
                self.hurt_villager(id, 5.0, None);
            }
        }
    }

    /// `Pig.thunderHit` → `convertTo(ZOMBIFIED_PIGLIN, single(this, false,
    /// true))`: без снаряжения свиньи, своё оружие
    /// (`populateDefaultEquipmentSlots`) и `setPersistenceRequired`.
    fn lightning_pig(&self, id: i32) {
        let Some(old) = self.sim().mobs.lock().unwrap().remove(&id) else {
            return;
        };
        let old = old.mob;
        self.hub.remove_tracked(&[id]);
        let mut rng = || rand::random::<f32>();
        let weapon = mb::random_equipment(Species::ZombifiedPiglin, 0, 0.0, &mut rng)
            .into_iter()
            .find_map(|(slot, name)| Some((slot, self.item_id(name)?)));
        self.spawn_mob_final(
            Species::ZombifiedPiglin,
            old.pos,
            old.yaw,
            old.age < 0,
            Some("LIGHTNING"),
            false,
            |m| {
                copy_conversion(&old, m);
                if let Some((slot, item)) = weapon {
                    m.set_item(slot, Some(Stack::new(item, 1)));
                }
                m.persistent = true;
            },
        );
    }

    /// `Villager.thunderHit` → ведьма (`single(this, false, false)`),
    /// `finalizeSpawn(CONVERSION)`, `setPersistenceRequired`,
    /// `releaseAllPois` (его делает [`Self::remove_entity`]).
    fn lightning_villager(&self, id: i32) {
        let Some((pos, yaw, name)) = self
            .sim()
            .villagers
            .lock()
            .unwrap()
            .get(&id)
            .map(|v| (v.pos, v.yaw, v.custom_name.clone()))
        else {
            return;
        };
        if !self.remove_entity(id) {
            return;
        }
        self.spawn_mob_final(
            Species::Witch,
            pos,
            yaw,
            false,
            Some("LIGHTNING"),
            false,
            |m| {
                m.custom_name = name;
                m.persistent = true;
            },
        );
    }

    /// Удар моба по игроку (`Mob.doHurtTarget`): атрибут `attack_damage` со
    /// сложностью, затем отбрасывание 0.4 от моба (`LivingEntity.knockback`).
    /// Броню, сопротивление и событие урона плагинам считает сессия игрока.
    /// `AbstractSkeleton.performRangedAttack`: стрела от глаз (−0.1) в треть
    /// роста цели с поправкой на дальность, сила 1.6, разброс `14 − 4 × сложность`,
    /// урон `2 × сила лука + triangle(0.11 × сложность, 0.57425)`.
    ///
    /// `crossbow` — `CrossbowAttackMob.shootCrossbowProjectile`: тот же прицел
    /// и разброс, но урон стрелы обычный (2) и звук `item.crossbow.shoot`.
    fn mob_shoot(&self, id: i32, target: Uuid, power: f32, crossbow: bool) {
        let Some((eye, species, weapon)) = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .get(&id)
            .map(|e| (e.mob.eye(), e.mob.species, e.mob.equipment[0]))
        else {
            return;
        };
        let mut target_body = self
            .hub
            .players
            .lock()
            .unwrap()
            .get(&target)
            .map(|p| (p.pos, mb::PLAYER_SIZE.1));
        if target_body.is_none() {
            target_body = self
                .sim()
                .mobs
                .lock()
                .unwrap()
                .values()
                .find(|e| e.mob.uuid == target.as_u128() && e.mob.alive())
                .map(|e| (e.mob.pos, e.mob.size().1));
        }
        if target_body.is_none() {
            target_body = self
                .sim()
                .villagers
                .lock()
                .unwrap()
                .values()
                .find(|v| v.uuid == target && v.health > 0.0)
                .map(|v| (v.pos, 1.95));
        }
        let Some((feet, height)) = target_body else {
            return;
        };
        let from = [eye[0], eye[1] - 0.1, eye[2]];
        let dx = feet[0] - from[0];
        let dy = feet[1] + height / 3.0 - from[1];
        let dz = feet[2] - from[2];
        let d = (dx * dx + dz * dz).sqrt();
        let difficulty = self.difficulty().id();
        let spread = f64::from(14 - i32::from(difficulty) * 4);
        let vel = crate::arrows::shoot([dx, dy + d * 0.2, dz], 1.6, spread, rand::random());
        let mut arrow = crate::arrows::Arrow::flight(from, vel, false);
        let uuid = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.uuid);
        arrow.owner = uuid.map(Uuid::from_u128);
        arrow.left_owner = false;
        let triangle = f64::from(difficulty) * 0.11
            + 0.57425 * (rand::random::<f64>() - rand::random::<f64>());
        arrow.base_damage = if crossbow {
            2.0
        } else {
            f64::from(power) * 2.0 + triangle
        };
        // `Stray.getArrow`/`Bogged.getArrow`: замедление 30 с или яд 5 с.
        let tipped = match species {
            Species::Stray => Some(("minecraft:slowness", 600)),
            Species::Bogged => Some(("minecraft:poison", 100)),
            Species::Parched => Some(("minecraft:weakness", 600)),
            _ => None,
        };
        if let Some((name, duration)) = tipped {
            if let Some(effect) = self.survival.effects.get(name).copied() {
                arrow.arrow_effect = Some((effect, 0, duration));
            }
            arrow.entity = Some("minecraft:tipped_arrow");
        }
        // `Pickup.DISALLOWED`: стрелу моба не подобрать.
        arrow.creative_only = true;
        arrow.weapon = weapon;
        if species == Species::WitherSkeleton
            || weapon.is_some_and(|w| {
                chunkwake_protocol::components::stack_level(w.extra, "minecraft:flame") > 0
            })
        {
            arrow.fire_ticks = crate::arrows::FLAME_FIRE_TICKS;
        }
        self.launch(self.survival.arrow_entity_type, arrow);
        self.play_sound(
            None,
            match species {
                _ if crossbow => "minecraft:item.crossbow.shoot",
                Species::Stray => "minecraft:entity.stray.shoot",
                Species::Bogged => "minecraft:entity.bogged.shoot",
                Species::Parched => "minecraft:entity.parched.shoot",
                _ => "minecraft:entity.skeleton.shoot",
            },
            crate::sounds::HOSTILE,
            from,
            1.0,
            1.0 / (rand::random::<f32>() * 0.4 + 0.8),
        );
    }

    /// `Llama.spit`: `LlamaSpit` из пасти (смещение по `yaw`), скорость
    /// `(dx, dy + d·0.2, dz)` с силой 1.5 и разбросом 10, звук `entity.llama.spit`.
    fn mob_llama_spit(&self, id: i32, target: Uuid) {
        let data = self.sim().mobs.lock().unwrap().get(&id).map(|e| {
            let m = &e.mob;
            (m.pos, m.eye(), m.yaw, m.uuid, m.size().0)
        });
        let Some((pos, eye, yaw, uuid, width)) = data else {
            return;
        };
        let target_pos = if let Some(p) = self
            .hub
            .players
            .lock()
            .unwrap()
            .get(&target)
            .map(|p| (p.pos, mb::PLAYER_SIZE.1))
        {
            Some(p)
        } else {
            self.sim()
                .mobs
                .lock()
                .unwrap()
                .values()
                .find(|e| e.mob.uuid == target.as_u128())
                .map(|e| (e.mob.pos, e.mob.size().1))
        };
        let Some((feet, height)) = target_pos else {
            return;
        };
        let yaw = f64::from(yaw * 0.017453292f32);
        let (sin, cos) = (
            f64::from(chunkwake_worldgen::carver::sin(yaw)),
            f64::from(chunkwake_worldgen::carver::cos(yaw)),
        );
        let from = [
            pos[0] - (width + 1.0) * 0.5 * sin,
            eye[1] - 0.1,
            pos[2] + (width + 1.0) * 0.5 * cos,
        ];
        let dx = feet[0] - from[0];
        let dy = feet[1] + height / 3.0 - from[1];
        let dz = feet[2] - from[2];
        let d = (dx * dx + dz * dz).sqrt();
        let vel = crate::arrows::shoot([dx, dy + d * 0.2, dz], 1.5, 10.0, rand::random());
        let mut arrow = crate::arrows::Arrow::flight(from, vel, true);
        arrow.thrown_kind = Some(crate::arrows::ThrownKind::LlamaSpit);
        arrow.owner = Some(Uuid::from_u128(uuid));
        arrow.left_owner = false;
        let ty = self
            .survival
            .entity_types
            .get("minecraft:llama_spit")
            .copied()
            .unwrap_or(self.survival.arrow_entity_type);
        self.launch(ty, arrow);
        self.play_sound(
            None,
            "minecraft:entity.llama.spit",
            crate::sounds::NEUTRAL,
            from,
            1.0,
            1.0,
        );
    }

    /// `Llama.joinCaravan`: у головы каравана появляется хвост, у ламы — голова.
    fn llama_join_caravan(&self, id: i32, head: i32) {
        let mut mobs = self.sim().mobs.lock().unwrap();
        if !mobs.contains_key(&id) || !mobs.contains_key(&head) {
            return;
        }
        if let Some(e) = mobs.get_mut(&id) {
            e.mob.caravan_head = Some(head);
        }
        if let Some(e) = mobs.get_mut(&head) {
            e.mob.caravan_tail = Some(id);
        }
    }

    /// `Mob.aiStep` → `pickUpItem`: взять предмет из рамки и надеть, если он
    /// лучше текущего. Стек из нескольких предметов не трогаем.
    /// `SulfurCube.pickUpItem`: один проглатываемый предмет в слот тела.
    fn sulfur_swallow_drop(&self, id: i32, item_id: i32, stack: Stack, item_name: &str) -> bool {
        let ready = self.sim().mobs.lock().unwrap().get(&id).is_some_and(|e| {
            e.mob.sulfur_can_pick_up()
                && e.mob.sulfur.pickup_timer <= 0
                && mb::sulfur::can_swallow(item_name, &self.survival.item_tags)
        });
        if !ready {
            return false;
        }
        let taken = {
            let mut dropped = self.sim().dropped.lock().unwrap();
            let Some(d) = dropped.get_mut(&item_id) else {
                return false;
            };
            if d.pickup_delay > 0 || d.stack.item != stack.item || d.stack.count < 1 {
                return false;
            }
            let one = Stack {
                count: 1,
                ..d.stack
            };
            if d.stack.count > 1 {
                d.stack.count -= 1;
                let rest = d.stack;
                self.hub.send_about(
                    item_id,
                    chunkwake_protocol::inventory::set_entity_item(
                        self.ids.set_entity_data,
                        item_id,
                        Some(rest),
                    ),
                );
            } else {
                dropped.remove(&item_id);
                self.hub.remove_tracked(&[item_id]);
            }
            one
        };
        let pos = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let Some(e) = mobs.get_mut(&id) else {
                return false;
            };
            e.mob.body_armor = Some(taken);
            self.sulfur_refresh(&mut e.mob, Some(item_name));
            e.mob.pos
        };
        self.hub.send_about(
            item_id,
            chunkwake_protocol::inventory::take_item_entity(
                self.ids.take_item_entity,
                item_id,
                id,
                1,
            ),
        );
        self.play_sound(
            None,
            mb::sulfur::SULFUR_SOUND_ABSORB,
            crate::sounds::NEUTRAL,
            pos,
            1.0,
            1.0,
        );
        self.sulfur_sync_body(id);
        self.mark_drops_dirty();
        self.mark_work();
        true
    }

    fn mob_pickup(&self, id: i32, item_id: i32) {
        let Some((stack, delay)) = self
            .sim()
            .dropped
            .lock()
            .unwrap()
            .get(&item_id)
            .map(|d| (d.stack, d.pickup_delay))
        else {
            return;
        };
        if delay > 0 {
            return;
        }
        let item_name = self.item_name(stack.item).to_owned();
        let piglin = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .get(&id)
            .is_some_and(|e| e.mob.piglin_wants_item(&item_name));
        if piglin {
            // `PiglinAi.pickUpItem`: слиток берётся по одному, кладётся в
            // левую руку и запускает любование (119 тиков до бартера).
            if !self.vars.flag("mob_griefing") {
                return;
            }
            let taken_owner = {
                let mut dropped = self.sim().dropped.lock().unwrap();
                let Some(d) = dropped.get_mut(&item_id) else {
                    return;
                };
                if d.pickup_delay > 0 {
                    return;
                }
                let owner = d.owner;
                if d.stack.count > 1 {
                    d.stack.count -= 1;
                    let rest = d.stack;
                    self.hub.send_about(
                        item_id,
                        chunkwake_protocol::inventory::set_entity_item(
                            self.ids.set_entity_data,
                            item_id,
                            Some(rest),
                        ),
                    );
                } else {
                    dropped.remove(&item_id);
                    self.hub.remove_tracked(&[item_id]);
                }
                owner
            };
            let pos = {
                let mut mobs = self.sim().mobs.lock().unwrap();
                let Some(e) = mobs.get_mut(&id) else {
                    return;
                };
                e.mob.set_item(1, Some(Stack { count: 1, ..stack }));
                e.mob.piglin_admiring = crate::mobs::PIGLIN_ADMIRE_TICKS;
                e.mob.nav.stop();
                e.mob.target = None;
                e.mob.pos
            };
            let one = Stack { count: 1, ..stack };
            self.hub.send_about(
                item_id,
                chunkwake_protocol::inventory::take_item_entity(
                    self.ids.take_item_entity,
                    item_id,
                    id,
                    1,
                ),
            );
            self.hub.send_about(
                id,
                play::set_equipment(self.ids.set_equipment, id, &[(5, Some(one))]),
            );
            self.play_sound(
                None,
                "minecraft:entity.piglin.admiring_item",
                crate::sounds::NEUTRAL,
                pos,
                1.0,
                1.0,
            );
            self.refresh_mob(id);
            self.mark_drops_dirty();
            self.mark_work();
            if let Some(owner) = taken_owner {
                self.advancement_thrown_item_picked_up_by_entity(
                    Uuid::from_u128(owner),
                    "minecraft:piglin",
                    false,
                    Some(&item_name),
                );
            }
            return;
        }
        if self.sulfur_swallow_drop(id, item_id, stack, &item_name) {
            return;
        }
        if stack.count != 1 {
            return;
        }
        let Some(info) = self.survival.items.get(stack.item as usize) else {
            return;
        };
        let Some(slot) = pickup_slot(info.equip, info.attack) else {
            return;
        };
        let current = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .get(&id)
            .and_then(|e| e.mob.equipment[slot])
            .and_then(|s| self.survival.items.get(s.item as usize))
            .map(|i| (i.attack, i.armor, i.toughness));
        if !pickup_better(slot, (info.attack, info.armor, info.toughness), current) {
            return;
        }
        if self
            .sim()
            .dropped
            .lock()
            .unwrap()
            .remove(&item_id)
            .is_none()
        {
            return;
        }
        if let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&id) {
            e.mob.equipment[slot] = Some(stack);
            e.mob.drop_chances[slot] = mb::DEFAULT_DROP_CHANCE;
        }
        let network = mb::EQUIPMENT_SLOTS[slot].1;
        self.hub.send_about(
            id,
            play::set_equipment(self.ids.set_equipment, id, &[(network, Some(stack))]),
        );
        self.hub.remove_tracked(&[item_id]);
        self.mark_drops_dirty();
        self.mark_work();
    }

    /// `Zombie.hurtServer`: на сложной сложности зовёт одно подкрепление
    /// в 7..40 блоках, не ближе 7 блоков к игроку.
    fn zombie_reinforcements(&self, id: i32, attacker: Uuid) {
        if self.difficulty() != Difficulty::Hard || !self.vars.flag("spawn_monsters") {
            return;
        }
        let Some((species, base, caller_chance)) =
            self.sim().mobs.lock().unwrap().get(&id).map(|e| {
                (
                    e.mob.species,
                    e.mob.pos.map(|v| v.floor() as i32),
                    e.mob.reinforcement_chance,
                )
            })
        else {
            return;
        };
        let mut spawned = false;
        for _ in 0..50 {
            let pos = [
                base[0] + reinforcement_offset(rand::random(), rand::random()),
                base[1] + reinforcement_offset(rand::random(), rand::random()),
                base[2] + reinforcement_offset(rand::random(), rand::random()),
            ];
            if !self.spawner_fits(species, pos) {
                continue;
            }
            let origin = [
                f64::from(pos[0]) + 0.5,
                f64::from(pos[1]),
                f64::from(pos[2]) + 0.5,
            ];
            let near_player = self.hub.players.lock().unwrap().values().any(|p| {
                let d = [
                    p.pos[0] - origin[0],
                    p.pos[1] - origin[1],
                    p.pos[2] - origin[2],
                ];
                d[0] * d[0] + d[1] * d[1] + d[2] * d[2] < 49.0
            });
            if near_player {
                continue;
            }
            let Some(_) =
                self.spawn_mob_with(species, origin, 0.0, false, Some("REINFORCEMENT"), |m| {
                    m.target = Some(attacker.as_u128());
                    m.reinforcement_chance =
                        reinforcement_chance_after_spawn(m.reinforcement_chance);
                })
            else {
                continue;
            };
            spawned = true;
            break;
        }
        if spawned && let Some(e) = self.sim().mobs.lock().unwrap().get_mut(&id) {
            e.mob.reinforcement_chance = reinforcement_chance_after_spawn(caller_chance);
        }
    }

    /// `Llama.leaveCaravan`: снять связи, если хвост всё ещё указывает на ламу.
    fn llama_leave_caravan(&self, id: i32, head: i32) {
        let mut mobs = self.sim().mobs.lock().unwrap();
        if let Some(e) = mobs.get_mut(&id)
            && e.mob.caravan_head == Some(head)
        {
            e.mob.caravan_head = None;
        }
        if let Some(e) = mobs.get_mut(&head)
            && e.mob.caravan_tail == Some(id)
        {
            e.mob.caravan_tail = None;
        }
    }

    /// `Blaze.BlazeAttackGoal`: `SmallFireball` в цель со случайным
    /// отклонением `triangle(2.297 · sqrt(distance) / 2)`, стартовая скорость
    /// `0.1`, событие `1018`; урон 5 и поджог 5 с обрабатывает снаряд.
    fn mob_blaze_fireball(&self, id: i32, target: Uuid) {
        let Some((from, uuid)) = self.sim().mobs.lock().unwrap().get(&id).map(|e| {
            let m = &e.mob;
            (
                [m.pos[0], m.pos[1] + m.size().1 / 2.0 + 0.5, m.pos[2]],
                m.uuid,
            )
        }) else {
            return;
        };
        let Some(feet) = self.hub.players.lock().unwrap().get(&target).map(|p| p.pos) else {
            return;
        };
        let dx = feet[0] - from[0];
        let dy = feet[1] + mb::PLAYER_SIZE.1 / 2.0 - from[1];
        let dz = feet[2] - from[2];
        let d2 = dx * dx + dy * dy + dz * dz;
        let spread = 2.297 * d2.sqrt().sqrt() * 0.5;
        let noise = || (rand::random::<f64>() - rand::random::<f64>()) * spread;
        let dir = [dx + noise(), dy, dz + noise()];
        let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2])
            .max(1e-9)
            .sqrt();
        let vel = [dir[0] / len * 0.1, dir[1] / len * 0.1, dir[2] / len * 0.1];
        let mut arrow = crate::arrows::Arrow::flight(from, vel, false);
        arrow.thrown_kind = Some(crate::arrows::ThrownKind::SmallFireball);
        arrow.owner = Some(Uuid::from_u128(uuid));
        arrow.creative_only = true;
        arrow.base_damage = 5.0;
        let ty = self
            .survival
            .entity_types
            .get("minecraft:small_fireball")
            .copied()
            .unwrap_or(self.survival.arrow_entity_type);
        self.launch(ty, arrow);
        let at = [
            from[0].floor() as i32,
            from[1].floor() as i32,
            from[2].floor() as i32,
        ];
        self.hub.send(
            None,
            play::level_event(self.ids.level_event, 1018, at, 0, false),
        );
    }

    /// `Ghast.GhastShootFireballGoal`: большой огненный шар из точки
    /// `ghast + view · 4` по направлению к середине цели, событие `1016`.
    fn mob_ghast_fireball(&self, id: i32, target: Uuid) {
        let Some((yaw, pitch, uuid, pos, height)) =
            self.sim().mobs.lock().unwrap().get(&id).map(|e| {
                let m = &e.mob;
                (m.yaw, m.pitch, m.uuid, m.pos, m.size().1)
            })
        else {
            return;
        };
        let Some(feet) = self.hub.players.lock().unwrap().get(&target).map(|p| p.pos) else {
            return;
        };
        let view = crate::arrows::aim(f64::from(yaw), f64::from(pitch), 0.0);
        let from = [
            pos[0] + view[0] * 4.0,
            pos[1] + height * 0.5 + 0.5,
            pos[2] + view[2] * 4.0,
        ];
        let dx = feet[0] - from[0];
        let dy = feet[1] + mb::PLAYER_SIZE.1 / 2.0 - from[1];
        let dz = feet[2] - from[2];
        let len = (dx * dx + dy * dy + dz * dz).max(1e-9).sqrt();
        let vel = [dx / len * 0.1, dy / len * 0.1, dz / len * 0.1];
        let mut arrow = crate::arrows::Arrow::flight(from, vel, false);
        arrow.thrown_kind = Some(crate::arrows::ThrownKind::LargeFireball);
        arrow.owner = Some(Uuid::from_u128(uuid));
        arrow.creative_only = true;
        let ty = self
            .survival
            .entity_types
            .get("minecraft:fireball")
            .copied()
            .unwrap_or(self.survival.arrow_entity_type);
        self.launch(ty, arrow);
        let at = [
            pos[0].floor() as i32,
            pos[1].floor() as i32,
            pos[2].floor() as i32,
        ];
        self.hub.send(
            None,
            play::level_event(self.ids.level_event, 1016, at, 0, false),
        );
    }

    /// `Shulker.ShulkerAttackGoal`: снаряд из центра рамки, звук выстрела.
    fn mob_shulker_bullet(&self, id: i32, target: Uuid) {
        let Some((from, uuid, pos, attach)) = self.sim().mobs.lock().unwrap().get(&id).map(|e| {
            let m = &e.mob;
            (
                [m.pos[0], m.pos[1] + m.size().1 / 2.0, m.pos[2]],
                m.uuid,
                m.pos,
                m.shulker_attach,
            )
        }) else {
            return;
        };
        let target_pos =
            if let Some(pos) = self.hub.players.lock().unwrap().get(&target).map(|p| p.pos) {
                Some((pos, mb::PLAYER_SIZE.1))
            } else {
                self.sim()
                    .mobs
                    .lock()
                    .unwrap()
                    .values()
                    .find(|e| e.mob.uuid == target.as_u128() && e.mob.alive())
                    .map(|e| (e.mob.pos, e.mob.size().1))
            };
        let Some((feet, height)) = target_pos else {
            return;
        };
        let goal = [feet[0], feet[1] + height / 2.0, feet[2]];
        let mut arrow = crate::arrows::Arrow::flight(from, [0.0; 3], true);
        arrow.thrown_kind = Some(crate::arrows::ThrownKind::ShulkerBullet);
        arrow.homing = Some(target);
        // `selectNextMoveDirection`: ось крепления шалкера задаёт первую ось.
        arrow.move_axis = match attach {
            0 | 1 => 1,
            2 | 3 => 2,
            _ => 0,
        };
        let d = [goal[0] - from[0], goal[1] - from[1], goal[2] - from[2]];
        let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).max(1e-9).sqrt();
        arrow.target_delta = [d[0] / l * 0.15, d[1] / l * 0.15, d[2] / l * 0.15];
        arrow.flight_steps = 10 + rand::random::<i32>().rem_euclid(5) * 10;
        // Снаряд рождается в рамке шалкера: владельца не задевает.
        arrow.left_owner = false;
        arrow.owner = Some(Uuid::from_u128(uuid));
        arrow.creative_only = true;
        let ty = self
            .survival
            .entity_types
            .get("minecraft:shulker_bullet")
            .copied()
            .unwrap_or(self.survival.arrow_entity_type);
        self.launch(ty, arrow);
        self.play_sound(
            None,
            "minecraft:entity.shulker.shoot",
            crate::sounds::HOSTILE,
            pos,
            1.0,
            1.0,
        );
    }

    /// `Level.addParticle(BlockParticleOption(BLOCK, state), …)`: облако
    /// частиц блока в точке `pos` с разбросом/скоростью `delta`.
    fn breeze_block_particles(&self, at: [i32; 3], pos: [f64; 3], delta: [f32; 3], count: i32) {
        let Some(state) = self.block_state_at(at) else {
            return;
        };
        let name = self.state_name(state);
        if name.ends_with(":air")
            || matches!(
                name,
                "minecraft:barrier" | "minecraft:light" | "minecraft:structure_void"
            )
        {
            return;
        }
        let Some(particle) = self.particle_id("minecraft:block") else {
            return;
        };
        let mut body = chunkwake_protocol::Writer::new();
        body.var_int(state as i32);
        self.hub.send(
            None,
            play::level_particles_with(
                self.ids.level_particles,
                particle,
                Some(&body.buf),
                false,
                pos,
                delta,
                0.0,
                count,
            ),
        );
    }

    /// `Breeze.emitGroundParticles`: частицы блока под ногами (пассажир — нет).
    fn breeze_ground_particles(&self, id: i32, count: i32) {
        let info = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .get(&id)
            .map(|e| (e.mob.pos, e.vehicle.is_none()));
        let Some((pos, free)) = info else {
            return;
        };
        if !free {
            return;
        }
        let at = [
            pos[0].floor() as i32,
            (pos[1] - 0.1).floor() as i32,
            pos[2].floor() as i32,
        ];
        self.breeze_block_particles(at, pos, [0.0; 3], count);
    }

    /// `Breeze.emitJumpTrailParticles`: 3 частицы блока в точке
    /// `pos + delta + (0, 0.1, 0)` со скоростью прыжка.
    fn breeze_jump_trail(&self, id: i32) {
        let info = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .get(&id)
            .map(|e| (e.mob.pos, e.mob.vel, e.vehicle.is_none()));
        let Some((pos, vel, free)) = info else {
            return;
        };
        if !free {
            return;
        }
        let at = [
            pos[0].floor() as i32,
            (pos[1] - 0.1).floor() as i32,
            pos[2].floor() as i32,
        ];
        let delta = [vel[0] as f32, vel[1] as f32, vel[2] as f32];
        self.breeze_block_particles(
            at,
            [pos[0] + vel[0], pos[1] + vel[1] + 0.1, pos[2] + vel[2]],
            delta,
            3,
        );
    }

    /// `Breeze.playWhirlSound`: привязанный к сущности звук для следящих.
    fn breeze_whirl(&self, id: i32) {
        self.play_entity_sound(
            id,
            "minecraft:entity.breeze.whirl",
            crate::sounds::HOSTILE,
            0.2 + rand::random::<f32>() * 0.8,
            0.4 + rand::random::<f32>() * 0.7,
        );
    }

    /// `Breeze.Shoot`: ветряной заряд из глаз в цель.
    fn mob_breeze_wind_charge(&self, id: i32, target: Uuid) {
        let Some((from, uuid, pos)) = self.sim().mobs.lock().unwrap().get(&id).map(|e| {
            let m = &e.mob;
            (m.eye(), m.uuid, m.pos)
        }) else {
            return;
        };
        let Some(feet) = self.hub.players.lock().unwrap().get(&target).map(|p| p.pos) else {
            return;
        };
        let dx = feet[0] - from[0];
        let dy = feet[1] + mb::PLAYER_SIZE.1 / 2.0 - from[1];
        let dz = feet[2] - from[2];
        let len = (dx * dx + dy * dy + dz * dz).max(1e-9).sqrt();
        let vel = [dx / len, dy / len, dz / len];
        let mut arrow = crate::arrows::Arrow::flight(from, vel, true);
        arrow.thrown_kind = Some(crate::arrows::ThrownKind::WindCharge);
        arrow.owner = Some(Uuid::from_u128(uuid));
        arrow.creative_only = true;
        arrow.entity = Some("minecraft:breeze_wind_charge");
        let ty = self
            .survival
            .entity_types
            .get("minecraft:breeze_wind_charge")
            .copied()
            .unwrap_or(self.survival.arrow_entity_type);
        self.launch(ty, arrow);
        self.play_sound(
            None,
            "minecraft:entity.breeze.shoot",
            crate::sounds::HOSTILE,
            pos,
            1.0,
            1.0,
        );
    }

    /// `Guardian.setActiveAttackTarget`: id цели в метаданных 17 и событие
    /// `21` (звук луча) при включении.
    fn mob_guardian_target(&self, id: i32, target: Option<Uuid>) {
        let target_id = target
            .and_then(|u| {
                self.hub
                    .players
                    .lock()
                    .unwrap()
                    .get(&u)
                    .map(|p| p.entity_id)
            })
            .unwrap_or(0);
        let changed = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .get_mut(&id)
            .is_some_and(|e| {
                let changed = e.mob.guardian_target_id != target_id;
                e.mob.guardian_target_id = target_id;
                changed
            });
        if !changed {
            return;
        }
        self.refresh_mob(id);
        if target_id != 0 {
            self.hub
                .send_about(id, inv::entity_event(self.ids.entity_event, id, 21));
        }
    }

    /// `SnowGolem.performRangedAttack`: снежок из глаз со скоростью 1.6 и
    /// разбросом 12; звук `entity.snow_golem.shoot`.
    fn mob_snowball(&self, id: i32, target: Uuid) {
        let Some((eye, uuid)) = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .get(&id)
            .map(|e| (e.mob.eye(), e.mob.uuid))
        else {
            return;
        };
        let target_eye = {
            let players = self.hub.players.lock().unwrap();
            if let Some(p) = players.get(&target) {
                [p.pos[0], p.pos[1] + mb::PLAYER_EYE, p.pos[2]]
            } else {
                drop(players);
                match self
                    .sim()
                    .mobs
                    .lock()
                    .unwrap()
                    .values()
                    .find(|e| e.mob.uuid == target.as_u128())
                {
                    Some(e) => e.mob.eye(),
                    None => return,
                }
            }
        };
        let from = [eye[0], eye[1] - 0.1, eye[2]];
        let dir = [
            target_eye[0] - from[0],
            target_eye[1] - 1.1 - from[1],
            target_eye[2] - from[2],
        ];
        let vel = crate::arrows::shoot(
            dir,
            1.6,
            12.0,
            [rand::random(), rand::random(), rand::random()],
        );
        let mut snowball = crate::arrows::Arrow::flight(from, vel, true);
        snowball.thrown_kind = Some(crate::arrows::ThrownKind::Snowball);
        snowball.owner = Some(Uuid::from_u128(uuid));
        self.launch(self.survival.snowball_entity_type, snowball);
        self.play_sound(
            None,
            "minecraft:entity.snow_golem.shoot",
            crate::sounds::NEUTRAL,
            eye,
            1.0,
            0.4 / (rand::random::<f32>() * 0.4 + 0.8),
        );
    }

    /// `Evoker.EvokerAttackSpellGoal`: спавн статичного клыка
    /// `minecraft:evoker_fangs`; урон и исчезновение ведёт `tick_arrows`.
    fn mob_evoker_fang(&self, id: i32, pos: [f64; 3], warmup: u16) {
        let uuid = self.sim().mobs.lock().unwrap().get(&id).map(|e| e.mob.uuid);
        let Some(ty) = self
            .survival
            .entity_types
            .get("minecraft:evoker_fangs")
            .copied()
        else {
            return;
        };
        let mut shot = crate::arrows::Arrow::flight(pos, [0.0; 3], true);
        shot.thrown_kind = Some(crate::arrows::ThrownKind::Fangs);
        shot.entity = Some("minecraft:evoker_fangs");
        shot.life = warmup.max(1);
        shot.owner = uuid.map(Uuid::from_u128);
        shot.left_owner = false;
        self.launch(ty, shot);
    }

    /// `Evoker.EvokerWololoSpellGoal`: синяя овца становится красной.
    fn mob_evoker_wololo(&self, target: u128) {
        let mob_id = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            mobs.iter_mut()
                .find(|(_, e)| {
                    e.mob.uuid == target
                        && e.mob.alive()
                        && e.mob.species == Species::Sheep
                        && e.mob.color == 11
                })
                .map(|(&id, e)| {
                    e.mob.color = 14;
                    id
                })
        };
        if let Some(id) = mob_id {
            self.refresh_mob(id);
        }
    }

    /// `Illusioner.IllusionerMirrorSpellGoal`: невидимость 1200 тиков.
    fn mob_illusioner_mirror(&self, id: i32) {
        let Some(&effect) = self.survival.effects.get("minecraft:invisibility") else {
            return;
        };
        let mut mobs = self.sim().mobs.lock().unwrap();
        let Some(e) = mobs.get_mut(&id) else {
            return;
        };
        if e.mob.species == Species::Illusioner && e.mob.alive() {
            e.mob
                .add_effect(crate::survival::Effect::plain(effect, 0, 1200));
        }
    }

    /// `Illusioner.IllusionerBlindnessSpellGoal`: слепота на 400 тиков.
    fn mob_illusioner_blindness(&self, target: u128) {
        let Some(&effect) = self.survival.effects.get("minecraft:blindness") else {
            return;
        };
        let uuid = Uuid::from_u128(target);
        if self.hub.players.lock().unwrap().contains_key(&uuid) {
            let _ = self.push_control(
                uuid,
                Control::Effect {
                    effect: crate::survival::Effect::plain(effect, 0, 400),
                    force: false,
                    command: false,
                },
            );
            return;
        }
        let mut mobs = self.sim().mobs.lock().unwrap();
        if let Some(e) = mobs
            .values_mut()
            .find(|e| e.mob.uuid == target && e.mob.alive())
        {
            e.mob
                .add_effect(crate::survival::Effect::plain(effect, 0, 400));
        }
    }

    /// `Ravager.stunEffect`: раз в 6 тиков частица `ENTITY_EFFECT` у головы.
    fn mob_ravager_stun_particle(&self, id: i32) {
        let Some((pos, size)) = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .get(&id)
            .filter(|e| e.mob.species == Species::Ravager && e.mob.alive())
            .map(|e| (e.mob.pos, e.mob.size()))
        else {
            return;
        };
        let Some(particle) = self.particle_id("minecraft:entity_effect") else {
            return;
        };
        let mut body = chunkwake_protocol::Writer::new();
        body.i32(0xFF7F_8392u32 as i32).f32(1.0);
        let x = pos[0] + (rand::random::<f64>() - 0.5) * size.0 * 0.5;
        let z = pos[2] + (rand::random::<f64>() - 0.5) * size.0 * 0.5;
        let y = pos[1] + size.1 * 0.85;
        self.hub.send(
            None,
            play::level_particles_with(
                self.ids.level_particles,
                particle,
                Some(&body.buf),
                false,
                [x, y, z],
                [0.0; 3],
                0.0,
                1,
            ),
        );
    }

    /// `Ravager.roar`: живое в рамке, раздутой на 4, кроме раввагеров;
    /// не-иллагеры (кроме stand с выключенным griefing) получают 6 урона,
    /// все не-игроки — сильное отбрасывание; событие 69 и `ENTITY_ACTION`.
    fn mob_ravager_roar(&self, id: i32) {
        let Some((ravager_uuid, rav_pos, rav_size)) =
            self.sim().mobs.lock().unwrap().get(&id).and_then(|e| {
                (e.mob.species == Species::Ravager && e.mob.alive())
                    .then(|| (e.mob.uuid, e.mob.pos, e.mob.size()))
            })
        else {
            return;
        };
        let dim = self.active_dim();
        let targets: Vec<Uuid> = {
            let players = self.hub.players.lock().unwrap();
            players
                .values()
                .filter(|p| {
                    p.dimension == dim
                        && p.collects
                        && mb::ravager_roar_hits(rav_pos, rav_size, p.pos, mb::PLAYER_SIZE)
                })
                .map(|p| p.entry.uuid)
                .collect()
        };
        for uuid in targets {
            let _ = self.push_control(
                uuid,
                Control::Hurt(6.0, Cause::Mob("minecraft:ravager"), Some(rav_pos), 0.0, 0),
            );
        }
        let mut hurt_anims = Vec::new();
        let mut refreshes = Vec::new();
        let mut sounds = Vec::new();
        let mut vibrations = Vec::new();
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            for (&other, e) in mobs.iter_mut() {
                let m = &mut e.mob;
                if other == id
                    || m.uuid == ravager_uuid
                    || m.species == Species::Ravager
                    || !m.alive()
                {
                    continue;
                }
                if !mb::ravager_roar_hits(rav_pos, rav_size, m.pos, m.size()) {
                    continue;
                }
                if !mb::ravager_is_illager(m.species)
                    && let Some(died) =
                        mb::hurt(m, 6.0, mb::Source::at(rav_pos, Some(ravager_uuid)), 0.0)
                {
                    hurt_anims.push(other);
                    refreshes.push(other);
                    sounds.push((
                        m.sound(if died { "death" } else { "hurt" }),
                        m.pos,
                        m.volume(),
                        m.is_baby(),
                        sound_source(m.species),
                    ));
                    vibrations.push((
                        m.pos,
                        if died {
                            "minecraft:entity_die"
                        } else {
                            "minecraft:entity_damage"
                        },
                    ));
                }
                let impulse = mb::ravager_strong_knockback(rav_pos, m.pos);
                m.vel[0] += impulse[0];
                m.vel[1] += impulse[1];
                m.vel[2] += impulse[2];
            }
        }
        for id in hurt_anims {
            self.hub
                .send_about(id, play::hurt_animation(self.ids.hurt_animation, id, 0.0));
        }
        for id in refreshes {
            self.refresh_mob(id);
        }
        for (name, pos, vol, baby, source) in sounds {
            self.play_sound(None, &name, source, pos, vol, mob_pitch(baby));
        }
        for (pos, event) in vibrations {
            self.emit_vibration(pos, event);
        }
        self.hub
            .send_about(id, inv::entity_event(self.ids.entity_event, id, 69));
        self.emit_vibration(rav_pos, "minecraft:entity_action");
    }

    /// `Ravager.blockedByItem`: удар по поднятому щиту. Если `RoarTick == 0`,
    /// с шансом 1/2 оглушает на 40 тиков (звук, событие 39, толчок), иначе
    /// сильно отбрасывает защищающегося.
    pub(super) fn ravager_blocked_by_item(&self, defender: Uuid) {
        let now = self.game_time.load(Ordering::Relaxed);
        let Some((attacker, at)) = self.mob_strikes.lock().unwrap().remove(&defender) else {
            return;
        };
        if now.wrapping_sub(at) > 10 {
            return;
        }
        let (mob_id, pos, stunned) = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let Some((&id, e)) = mobs.iter_mut().find(|(_, e)| {
                e.mob.species == Species::Ravager && e.mob.uuid == attacker && e.mob.alive()
            }) else {
                return;
            };
            if e.mob.ravager_roar_tick > 0 {
                return;
            }
            if rand::random::<f64>() < 0.5 {
                e.mob.ravager_stun_tick = 40;
                (id, e.mob.pos, true)
            } else {
                (id, e.mob.pos, false)
            }
        };
        let defender_info = self
            .hub
            .players
            .lock()
            .unwrap()
            .get(&defender)
            .map(|p| (p.entity_id, p.pos));
        if stunned {
            self.play_sound(
                None,
                "minecraft:entity.ravager.stunned",
                crate::sounds::HOSTILE,
                pos,
                1.0,
                1.0,
            );
            self.hub
                .send_about(mob_id, inv::entity_event(self.ids.entity_event, mob_id, 39));
            if let Some((entity, dpos)) = defender_info {
                let dx = dpos[0] - pos[0];
                let dz = dpos[2] - pos[2];
                let len = (dx * dx + dz * dz).sqrt();
                if len > 1e-4 {
                    // `defender.push(this)`: небольшой толчок от раввагера.
                    let vel = [dx / len * 0.05, 0.0, dz / len * 0.05];
                    self.hub.send(
                        None,
                        play::set_entity_motion(self.ids.set_entity_motion, entity, vel),
                    );
                }
            }
        } else if let Some((entity, dpos)) = defender_info {
            let impulse = mb::ravager_strong_knockback(pos, dpos);
            self.hub.send(
                None,
                play::set_entity_motion(self.ids.set_entity_motion, entity, impulse),
            );
        }
    }

    /// `Witch.performRangedAttack`: splash-зелье из глаз (`shoot` 0.75/8.0),
    /// звук `entity.witch.throw`.
    fn mob_witch_throw(&self, id: i32, target: Uuid, potion_name: &'static str) {
        let Some((eye, uuid)) = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .get(&id)
            .map(|e| (e.mob.eye(), e.mob.uuid))
        else {
            return;
        };
        let target_eye = {
            let players = self.hub.players.lock().unwrap();
            if let Some(p) = players.get(&target) {
                [p.pos[0], p.pos[1] + mb::PLAYER_EYE, p.pos[2]]
            } else {
                drop(players);
                match self
                    .sim()
                    .mobs
                    .lock()
                    .unwrap()
                    .values()
                    .find(|e| e.mob.uuid == target.as_u128())
                {
                    Some(e) => e.mob.eye(),
                    None => return,
                }
            }
        };
        let Some(potion) = chunkwake_protocol::components::potion_id(potion_name) else {
            return;
        };
        let contents = crate::potions::Contents {
            potion: Some(potion),
            effects: Vec::new(),
        };
        let mut extra = (*chunkwake_protocol::components::get(0)).clone();
        extra.raw = Some(crate::potions::contents_patch(
            &contents,
            self.survival.potion_component,
        ));
        let extra = chunkwake_protocol::components::intern(extra);
        let from = [eye[0], eye[1] - 0.1, eye[2]];
        let dir = [
            target_eye[0] - from[0],
            target_eye[1] - 1.1 - from[1],
            target_eye[2] - from[2],
        ];
        let vel = crate::arrows::shoot(
            dir,
            0.75,
            8.0,
            [rand::random(), rand::random(), rand::random()],
        );
        let mut shot = crate::arrows::Arrow::flight(from, vel, true);
        shot.thrown_kind = Some(crate::arrows::ThrownKind::Potion);
        shot.potion_extra = extra;
        shot.owner = Some(Uuid::from_u128(uuid));
        shot.left_owner = false;
        self.launch(self.survival.potion_entity_type, shot);
        self.play_sound(
            None,
            "minecraft:entity.witch.throw",
            crate::sounds::HOSTILE,
            eye,
            1.0,
            0.8 + rand::random::<f32>() * 0.4,
        );
    }

    /// `GuardianAttackGoal`: 1 урон (3 на сложной) после 80 тиков луча.
    fn mob_guardian_beam(&self, id: i32, target: Uuid) {
        let Some((from, elder)) = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .get(&id)
            .map(|e| (e.mob.pos, e.mob.species == Species::ElderGuardian))
        else {
            return;
        };
        // `GuardianAttackGoal`: 1, на сложной 3; древний страж добавляет 2.
        let mut damage = if self.difficulty().id() == 3 {
            3.0
        } else {
            1.0
        };
        if elder {
            damage += 2.0;
        }
        let _ = self.push_control(
            target,
            Control::Hurt(
                damage,
                Cause::Mob(if elder {
                    "minecraft:elder_guardian"
                } else {
                    "minecraft:guardian"
                }),
                Some(from),
                0.0,
                0,
            ),
        );
    }

    /// `CatRelaxOnOwnerGoal.giveMorningGift`: случайный телепорт в кубе
    /// 11×5×11 вокруг держателя поводка (или самой кошки) в свободное место
    /// и дроп из `minecraft:gameplay/cat_morning_gift` перед кошкой.
    fn cat_morning_gift(&self, id: i32) {
        let chance = mb::cat_waking_up_gift_chance(self.day_time.load(Ordering::Relaxed));
        if rand::random::<f32>() >= chance {
            return;
        }
        let cat = {
            let mobs = self.sim().mobs.lock().unwrap();
            mobs.get(&id).map(|e| {
                (
                    e.mob.pos,
                    e.mob.yaw,
                    e.mob.size(),
                    e.mob.uuid,
                    e.mob.leash.map(|l| l.holder),
                )
            })
        };
        let Some((mut pos, yaw, (width, height), uuid, leash)) = cat else {
            return;
        };
        // Центр телепорта — блок держателя поводка, иначе блок кошки.
        let origin = match leash {
            Some(crate::leash::LeashHolder::Knot(block)) => Some(block),
            Some(crate::leash::LeashHolder::Entity(holder)) => {
                let player_pos = self.hub.players.lock().unwrap().get(&holder).map(|p| p.pos);
                if let Some(p) = player_pos {
                    Some(p.map(|v| v.floor() as i32))
                } else {
                    let mobs = self.sim().mobs.lock().unwrap();
                    mobs.values()
                        .find(|e| e.mob.uuid == holder.as_u128())
                        .map(|e| e.mob.pos.map(|v| v.floor() as i32))
                }
            }
            None => None,
        }
        .unwrap_or_else(|| pos.map(|v| v.floor() as i32));

        let mut rng = rand::thread_rng();
        let target = [
            f64::from(origin[0] + rand::Rng::gen_range(&mut rng, 0..11) - 5),
            f64::from(origin[1] + rand::Rng::gen_range(&mut rng, 0..5) - 2),
            f64::from(origin[2] + rand::Rng::gen_range(&mut rng, 0..11) - 5),
        ];
        drop(rng);
        if let Some(new_pos) = self.cat_gift_teleport_target(target, uuid, width, height) {
            pos = new_pos;
            let mut mobs = self.sim().mobs.lock().unwrap();
            if let Some(e) = mobs.get_mut(&id) {
                e.mob.pos = new_pos;
                e.mob.nav.stop();
            }
        }
        let cat_block = pos.map(|v| v.floor() as i32);
        let body_yaw = f64::from(yaw).to_radians();
        let drop_pos = [
            f64::from(cat_block[0]) - body_yaw.sin(),
            f64::from(cat_block[1]),
            f64::from(cat_block[2]) + body_yaw.cos(),
        ];
        let no_prop = |_: &str| None;
        let ctx = crate::loot::Ctx {
            prop: &no_prop,
            table: "minecraft:gameplay/cat_morning_gift",
            block: "",
            tool: None,
            level: &|_| 0,
            entity: None,
            killed_by_player: false,
            smelt: &|_| None,
        };
        let drops = self.roll_with_modifiers(&ctx, None, None, &mut rand::thread_rng());
        for drop in drops {
            let Some(item) = self.item_id(&drop.name) else {
                continue;
            };
            let Some(extra) = self.loot_extra(&drop, Some(cat_block)) else {
                continue;
            };
            let mut stack = Stack::new(item, drop.count.min(self.max_stack(item).max(1)));
            stack.damage = drop.damage;
            stack.extra = super::commands::loot_cmd::combine_extra(drop.extra, extra);
            let vel = [
                rand::random::<f64>() * 0.2 - 0.1,
                0.2,
                rand::random::<f64>() * 0.2 - 0.1,
            ];
            self.drop_item(drop_pos, vel, stack, Duration::ZERO);
        }
    }

    /// `LivingEntity.randomTeleport(x, y, z, false, cat_does_not_teleport_to)`:
    /// граница мира, поиск опоры вниз по `#entities_can_teleport_to`, пустое
    /// место без жидкостей и сущностей и запрет `#cat_does_not_teleport_to`.
    fn cat_gift_teleport_target(
        &self,
        target: [f64; 3],
        self_uuid: u128,
        width: f64,
        height: f64,
    ) -> Option<[f64; 3]> {
        let now = self.game_time.load(Ordering::Relaxed);
        let border = self.border_at(now);
        let half = (border.size_at(now) / 2.0).min(commands::state::BORDER_MAX_CENTER);
        let min_x = (border.center_x - half).max(-commands::state::BORDER_MAX_CENTER);
        let max_x = (border.center_x + half).min(commands::state::BORDER_MAX_CENTER);
        let min_z = (border.center_z - half).max(-commands::state::BORDER_MAX_CENTER);
        let max_z = (border.center_z + half).min(commands::state::BORDER_MAX_CENTER);
        let eps = 1.0e-5_f64;
        let x = target[0].clamp(min_x + eps, max_x - eps);
        let z = target[2].clamp(min_z + eps, max_z - eps);
        let block_x = x.floor() as i32;
        let block_z = z.floor() as i32;
        let min_y = self.min_y();
        let max_y = min_y + self.template().height() as i32 - 1;
        let mut block_y = target[1].floor() as i32;
        let _ = self.block([block_x, block_y.clamp(min_y, max_y), block_z])?;
        let mut y = target[1];
        let entities_can_teleport_to = self
            .survival
            .block_tags
            .get("minecraft:entities_can_teleport_to");
        let ground = loop {
            if block_y <= min_y {
                return None;
            }
            block_y -= 1;
            let state = self.block([block_x, block_y, block_z])?;
            if entities_can_teleport_to.is_some_and(|tag| tag.contains(self.state_name(state))) {
                break state;
            }
            y -= 1.0;
        };
        let forbidden = self
            .survival
            .block_tags
            .get("minecraft:cat_does_not_teleport_to");
        if forbidden.is_some_and(|tag| tag.contains(self.state_name(ground))) {
            return None;
        }
        let min = [x - width / 2.0, y, z - width / 2.0];
        let max = [x + width / 2.0, y + height, z + width / 2.0];
        let bx0 = min[0].floor() as i32;
        let by0 = min[1].floor() as i32;
        let bz0 = min[2].floor() as i32;
        let bx1 = (max[0] - 1.0e-7).floor() as i32;
        let by1 = (max[1] - 1.0e-7).floor() as i32;
        let bz1 = (max[2] - 1.0e-7).floor() as i32;
        for bx in bx0..=bx1 {
            for by in by0..=by1 {
                for bz in bz0..=bz1 {
                    let p = [bx, by, bz];
                    let state = self.block(p)?;
                    if forbidden.is_some_and(|tag| tag.contains(self.state_name(state))) {
                        return None;
                    }
                    let liquid = self.water_at(Some(state))
                        || crate::fluids::state_fluid(&self.survival.placement, state)
                            .is_some_and(|f| f.kind == crate::fluids::Kind::Lava);
                    if liquid {
                        return None;
                    }
                    for b in self.shape_at(Some(state), p) {
                        let bx_lo = f64::from(bx) + b[0];
                        let by_lo = f64::from(by) + b[1];
                        let bz_lo = f64::from(bz) + b[2];
                        let bx_hi = f64::from(bx) + b[3];
                        let by_hi = f64::from(by) + b[4];
                        let bz_hi = f64::from(bz) + b[5];
                        if bx_lo < max[0] - eps
                            && bx_hi > min[0] + eps
                            && by_lo < max[1] - eps
                            && by_hi > min[1] + eps
                            && bz_lo < max[2] - eps
                            && bz_hi > min[2] + eps
                        {
                            return None;
                        }
                    }
                }
            }
        }
        let overlaps = |pos: [f64; 3], w: f64, h: f64| -> bool {
            min[0] < pos[0] + w / 2.0
                && max[0] > pos[0] - w / 2.0
                && min[1] < pos[1] + h
                && max[1] > pos[1]
                && min[2] < pos[2] + w / 2.0
                && max[2] > pos[2] - w / 2.0
        };
        {
            let dim = self.active_dim();
            let players = self.hub.players.lock().unwrap();
            for p in players.values() {
                if p.dimension == dim
                    && p.entry.uuid.as_u128() != self_uuid
                    && overlaps(p.pos, 0.6, 1.8)
                {
                    return None;
                }
            }
        }
        {
            let mobs = self.sim().mobs.lock().unwrap();
            for e in mobs.values() {
                if e.mob.uuid != self_uuid && e.mob.alive() {
                    let (w, h) = e.mob.size();
                    if overlaps(e.mob.pos, w, h) {
                        return None;
                    }
                }
            }
        }
        Some([x, y, z])
    }

    /// `PiglinAi.stopHoldingOffHandItem`: взрослый пиглин отдаёт золото —
    /// очищает левую руку и бросает добычу `gameplay/piglin_bartering` в
    /// сторону ближайшего игрока (или случайной точки рядом).
    /// `PiglinAi.broadcastAngerTarget`: взрослые пиглины в 16 блоках тоже
    /// получают цель и `HUNTED_RECENTLY`.
    fn mob_piglin_hunt(&self, id: i32, target: u128) {
        let Some((pos, caller)) = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .get(&id)
            .map(|e| (e.mob.pos, e.mob.uuid))
        else {
            return;
        };
        let mut mobs = self.sim().mobs.lock().unwrap();
        for e in mobs.values_mut() {
            if e.mob.alive()
                && e.mob.species == Species::Piglin
                && !e.mob.is_baby()
                && e.mob.uuid != caller
                && mb::dist2(e.mob.pos, pos) <= 16.0 * 16.0
            {
                e.mob.target = Some(target);
                e.mob.piglin_hunted_recently = e
                    .mob
                    .piglin_hunted_recently
                    .max(600 + rand::random::<u32>() % 1801);
            }
        }
    }

    fn mob_piglin_barter(&self, id: i32) {
        let Some((pos, eye)) = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .get(&id)
            .map(|e| (e.mob.pos, e.mob.eye()))
        else {
            return;
        };
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            if let Some(e) = mobs.get_mut(&id) {
                e.mob.set_item(1, None);
            }
        }
        self.hub.send_about(
            id,
            play::set_equipment(self.ids.set_equipment, id, &[(5, None)]),
        );
        let no_prop = |_: &str| None;
        let ctx = crate::loot::Ctx {
            prop: &no_prop,
            table: "minecraft:gameplay/piglin_bartering",
            block: "",
            tool: None,
            level: &|_| 0,
            entity: None,
            killed_by_player: false,
            smelt: &|_| None,
        };
        let drops = self.roll_with_modifiers(&ctx, None, None, &mut rand::thread_rng());
        let origin = pos.map(|v| v.floor() as i32);
        let player = {
            let dim = self.active_dim();
            let players = self.hub.players.lock().unwrap();
            players
                .values()
                .filter(|p| p.collects && p.dimension == dim)
                .map(|p| {
                    let target = [p.pos[0], p.pos[1] + 1.0, p.pos[2]];
                    let d = (p.pos[0] - pos[0]).powi(2)
                        + (p.pos[1] - pos[1]).powi(2)
                        + (p.pos[2] - pos[2]).powi(2);
                    (target, d)
                })
                .filter(|(_, d)| *d <= 16.0 * 16.0)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(target, _)| target)
        };
        for drop in drops {
            let Some(item) = self.item_id(&drop.name) else {
                continue;
            };
            let Some(extra) = self.loot_extra(&drop, Some(origin)) else {
                continue;
            };
            let mut stack = Stack::new(item, drop.count.min(self.max_stack(item).max(1)));
            stack.damage = drop.damage;
            stack.extra = super::commands::loot_cmd::combine_extra(drop.extra, extra);
            let target = player.unwrap_or_else(|| {
                [
                    pos[0] + (rand::random::<f64>() - 0.5) * 2.0,
                    pos[1] + 1.0,
                    pos[2] + (rand::random::<f64>() - 0.5) * 2.0,
                ]
            });
            let delta = [target[0] - pos[0], target[1] - pos[1], target[2] - pos[2]];
            let len = (delta[0] * delta[0] + delta[1] * delta[1] + delta[2] * delta[2])
                .sqrt()
                .max(1e-4);
            let vel = [
                delta[0] / len * 0.3,
                delta[1] / len * 0.3,
                delta[2] / len * 0.3,
            ];
            self.drop_item(
                [pos[0], eye[1] - 0.3, pos[2]],
                vel,
                stack,
                items::BLOCK_DELAY,
            );
        }
    }

    /// `Slime.remove` у умершего больше 1: 2–4 детей вдвое меньше
    /// (`convertTo SPLIT_ON_DEATH`: имя и постоянство переходят к ним).
    fn slime_split(&self, m: &Mob, count: i32) {
        let count = count.clamp(0, MAX_SLIME_SPLIT);
        let size = m.cube_size / 2;
        let width = m.size().0 as f32;
        for [dx, dz] in mb::cube::split_offsets(count, f64::from(width)) {
            let pos = [m.pos[0] + dx, m.pos[1] + 0.5, m.pos[2] + dz];
            let yaw = rand::random::<f32>() * 360.0;
            let (name, persistent, species) = (m.custom_name.clone(), m.persistent, m.species);
            self.spawn_mob_with(species, pos, yaw, false, Some("SLIME_SPLIT"), |c| {
                c.set_size(size, true);
                c.custom_name = name;
                c.persistent = persistent;
            });
        }
    }

    /// `MoveToTargetPosGoal`: ближайший подходящий блок в ±8 XZ и Y-2..+6.
    fn cat_find_block(base: [i32; 3], valid: &impl Fn([i32; 3]) -> bool) -> Option<[i32; 3]> {
        let mut best = None;
        let mut best_d = i64::MAX;
        for dx in -8..=8 {
            for dz in -8..=8 {
                if dx * dx + dz * dz > 64 {
                    continue;
                }
                for dy in -2..=6 {
                    let p = [base[0] + dx, base[1] + dy, base[2] + dz];
                    let d = i64::from(dx * dx) + i64::from(dz * dz) + i64::from(dy.abs()) * 4;
                    if d < best_d && valid(p) {
                        best_d = d;
                        best = Some(p);
                    }
                }
            }
        }
        best
    }

    /// `LongDistancePatrolGoal.tick`: лидер передаёт точку спутникам в 16
    /// блоках (`getBoundingBox().inflate(16)`).
    fn share_patrol_target(&self, id: i32, to: [i32; 3]) {
        let mut mobs = self.sim().mobs.lock().unwrap();
        let Some((pos, species, leader)) = mobs
            .get(&id)
            .map(|e| (e.mob.pos, e.mob.species, e.mob.patrol_leader))
        else {
            return;
        };
        if !leader {
            return;
        }
        for e in mobs.values_mut() {
            if e.mob.species == species
                && e.mob.alive()
                && e.mob.patrolling
                && !e.mob.patrol_leader
                && (e.mob.pos[0] - pos[0]).abs() <= 16.0
                && (e.mob.pos[1] - pos[1]).abs() <= 16.0 + e.mob.size().1
                && (e.mob.pos[2] - pos[2]).abs() <= 16.0
            {
                e.mob.patrol_target = Some(to);
            }
        }
    }

    /// `Raider.HoldGroundAttackGoal.shoutTargeting`: союзники-разбойники в
    /// `boundingBox.inflate(8)` получают цель (и флаг агрессии при остановке).
    fn raider_shout(&self, id: i32, target: u128, attacking: bool) {
        let mut mobs = self.sim().mobs.lock().unwrap();
        let Some((pos, (w, h), species)) = mobs
            .get(&id)
            .map(|e| (e.mob.pos, e.mob.size(), e.mob.species))
        else {
            return;
        };
        if !species.is_raider() {
            return;
        }
        let mut allies = Vec::new();
        for (&other, e) in mobs.iter() {
            if other == id || !e.mob.alive() || !e.mob.species.is_raider() {
                continue;
            }
            let (ow, oh) = e.mob.size();
            if (e.mob.pos[0] - pos[0]).abs() <= 8.0 + w / 2.0 + ow / 2.0
                && e.mob.pos[1] <= pos[1] + h + 8.0
                && e.mob.pos[1] + oh >= pos[1] - 8.0
                && (e.mob.pos[2] - pos[2]).abs() <= 8.0 + w / 2.0 + ow / 2.0
            {
                allies.push(other);
            }
        }
        for other in allies {
            if let Some(e) = mobs.get_mut(&other) {
                e.mob.target = Some(target);
                if attacking {
                    e.mob.aggressive = true;
                }
            }
        }
    }

    /// `HoldGroundAttackGoal.tick`: `Mob.playAmbientSound`.
    fn raider_ambient(&self, id: i32) {
        let info = self.sim().mobs.lock().unwrap().get(&id).map(|e| {
            (
                e.mob.pos,
                e.mob.sound("ambient"),
                e.mob.is_baby(),
                e.mob.volume(),
            )
        });
        if let Some((pos, sound, baby, volume)) = info {
            self.play_sound(
                None,
                &sound,
                crate::sounds::HOSTILE,
                pos,
                volume,
                mob_pitch(baby),
            );
        }
    }

    /// `RaiderCelebration.tick`: `makeSound(getCelebrateSound())`.
    fn raider_celebrate(&self, id: i32) {
        let info = self.sim().mobs.lock().unwrap().get(&id).map(|e| {
            (
                e.mob.pos,
                e.mob.sound("celebrate"),
                e.mob.is_baby(),
                e.mob.volume(),
            )
        });
        if let Some((pos, sound, baby, volume)) = info {
            self.play_sound(
                None,
                &sound,
                crate::sounds::HOSTILE,
                pos,
                volume,
                mob_pitch(baby),
            );
        }
    }

    /// `PathfindToRaidGoal.tick`: зов соседних разбойников в текущую волну
    /// (`getBoundingBox().inflate(16)`), если они ещё не в активном рейде.
    fn raid_recruit(&self, id: i32) {
        let Some((pos, (w, h), raid_id)) = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .get(&id)
            .map(|e| (e.mob.pos, e.mob.size(), e.mob.raider_raid_id))
        else {
            return;
        };
        let Some(raid_id) = raid_id else { return };
        let (wave, active) = {
            let raids = self.raids.lock().unwrap();
            let Some(raid) = raids.iter().find(|r| r.id == raid_id) else {
                return;
            };
            if raid.celebration != 0 || raid.loss {
                return;
            }
            (
                raid.groups,
                raids.iter().map(|r| r.id).collect::<FastSet<i32>>(),
            )
        };
        let candidates: Vec<(i32, u128, f32)> = {
            let mobs = self.sim().mobs.lock().unwrap();
            mobs.iter()
                .filter_map(|(&cid, e)| {
                    let m = &e.mob;
                    if cid == id
                        || !m.alive()
                        || !m.species.is_raider()
                        || !m.raider_can_join
                        || m.raider_raid_id.is_some_and(|r| active.contains(&r))
                    {
                        return None;
                    }
                    let (cw, ch) = m.size();
                    let p = m.pos;
                    ((p[0] - pos[0]).abs() <= 16.0 + (w + cw) / 2.0
                        && (p[2] - pos[2]).abs() <= 16.0 + (w + cw) / 2.0
                        && p[1] <= pos[1] + h + 16.0
                        && p[1] + ch >= pos[1] - 16.0)
                        .then_some((cid, m.uuid, m.health))
                })
                .collect()
        };
        if candidates.is_empty() {
            return;
        }
        let mut joined = Vec::new();
        {
            let mut raids = self.raids.lock().unwrap();
            if let Some(raid) = raids
                .iter_mut()
                .find(|r| r.id == raid_id && r.celebration == 0 && !r.loss)
            {
                for (cid, uuid, health) in candidates {
                    if raid.raiders.contains(&uuid) {
                        continue;
                    }
                    raid.raiders.push(uuid);
                    raid.wave_health += health;
                    raid.ticks_outside.remove(&uuid);
                    joined.push((cid, uuid));
                }
            }
        }
        if joined.is_empty() {
            return;
        }
        let mut mobs = self.sim().mobs.lock().unwrap();
        for (cid, _uuid) in joined {
            if let Some(e) = mobs.get_mut(&cid) {
                e.mob.raider_raid_id = Some(raid_id);
                e.mob.raider_wave = wave;
                e.mob.raider_can_join = true;
            }
        }
    }

    /// `Raider.pickUpItem`: поднять знамя капитана рейда, надеть на голову и
    /// стать капитаном текущей волны, если его ещё нет.
    fn raid_banner_pickup(&self, id: i32, item_id: i32) {
        let Some((stack, _)) = self
            .sim()
            .dropped
            .lock()
            .unwrap()
            .get(&item_id)
            .map(|d| (d.stack, d.pickup_delay))
        else {
            return;
        };
        let Some(white) = self.item_id("minecraft:white_banner") else {
            return;
        };
        if stack.item != white || stack.count != 1 || !ominous_banner_stack(&stack) {
            return;
        }
        let info = {
            let mobs = self.sim().mobs.lock().unwrap();
            let Some(e) = mobs.get(&id) else { return };
            let m = &e.mob;
            if !m.alive() || !mb::can_be_patrol_leader(m.species) {
                return;
            }
            let Some(raid_id) = m.raider_raid_id else {
                return;
            };
            let wave = m.raider_wave;
            if mobs.values().any(|o| {
                o.mob.uuid != m.uuid
                    && o.mob.alive()
                    && o.mob.raid_leader
                    && o.mob.raider_raid_id == Some(raid_id)
                    && o.mob.raider_wave == wave
            }) {
                return;
            }
            (raid_id, m.drop_chances[5])
        };
        let ongoing = self
            .raids
            .lock()
            .unwrap()
            .iter()
            .any(|r| r.id == info.0 && r.celebration == 0 && !r.loss);
        if !ongoing {
            return;
        }
        {
            let mut dropped = self.sim().dropped.lock().unwrap();
            let Some(d) = dropped.get(&item_id) else {
                return;
            };
            if d.pickup_delay > 0
                || d.stack.count != 1
                || d.stack.item != stack.item
                || d.stack.extra != stack.extra
            {
                return;
            }
            dropped.remove(&item_id);
        }
        self.hub.send_about(
            item_id,
            inv::take_item_entity(self.ids.take_item_entity, item_id, id, 1),
        );
        self.hub.remove_tracked(&[item_id]);
        self.mark_drops_dirty();
        self.mark_work();
        let (old_head, pos) = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let Some(e) = mobs.get_mut(&id) else { return };
            let old = e.mob.equipment[5].replace(stack);
            e.mob.drop_chances[5] = 2.0;
            e.mob.raid_leader = true;
            e.mob.patrol_leader = true;
            e.mob.patrolling = true;
            e.mob.nav.stop();
            (old, e.mob.pos)
        };
        if let Some(old) = old_head
            && (rand::random::<f32>() - 0.1).max(0.0) < info.1
        {
            let vel = [
                (rand::random::<f64>() - 0.5) * 0.2,
                0.2,
                (rand::random::<f64>() - 0.5) * 0.2,
            ];
            self.drop_item([pos[0], pos[1] + 0.5, pos[2]], vel, old, items::BLOCK_DELAY);
        }
        self.hub.send_about(
            id,
            play::set_equipment(self.ids.set_equipment, id, &[(4, Some(stack))]),
        );
        self.refresh_mob(id);
    }

    /// Контакт архетипа серного куба (`contact_damage`).
    /// `attribute` — урон от куба, а не от среды: цель запоминает обидчика.
    fn sulfur_contact_damage(
        &self,
        cube: u128,
        from: [f64; 3],
        target: u128,
        damage_type: &str,
        amount: f32,
        attribute: bool,
    ) {
        // `FloatProvider.sample`, без шкалы сложности: это не `attack_damage`.
        let mut damage = amount;
        if damage <= 0.0 {
            return;
        }
        let cause = Cause::from_damage_type(damage_type);
        let target_uuid = Uuid::from_u128(target);
        let player = self.hub.players.lock().unwrap().contains_key(&target_uuid);
        // Игроку источник — всегда куб; остальным — только если архетип просит.
        let attacker = (attribute || player).then_some(cube);
        let now = self.game_time.load(Ordering::Relaxed);
        {
            let mut hits = self.mob_hits.lock().unwrap();
            match hits.get(&target_uuid).copied() {
                Some((at, last)) if now.wrapping_sub(at) < 10 => {
                    if damage <= last {
                        return;
                    }
                    hits.insert(target_uuid, (at, damage));
                    damage -= last;
                }
                _ => {
                    hits.insert(target_uuid, (now, damage));
                }
            }
            if hits.len() > 256 {
                hits.retain(|_, (at, _)| now.wrapping_sub(*at) < 10);
            }
        }
        if player {
            if !self.client_loaded(target_uuid) {
                return;
            }
            if self.push_control(
                target_uuid,
                Control::Hurt(damage, cause, Some(from), 0.0, 0),
            ) && let Some(l) = self.live.lock().unwrap().get_mut(&target_uuid)
            {
                if let Some(who) = attacker {
                    l.last_hurt_by = Some(who);
                    l.last_hurt_by_at = now;
                }
            }
            return;
        }
        let mob_hit = {
            let mut mobs = self.sim().mobs.lock().unwrap();
            let mut found = None;
            for (&id, e) in mobs.iter_mut() {
                if e.mob.uuid == target && e.mob.alive() {
                    if let Some(dead) = crate::mobs::hurt(
                        &mut e.mob,
                        damage,
                        crate::mobs::Source::at(from, attacker),
                        0.4,
                    ) {
                        found = Some((id, e.mob.pos, dead, e.mob.health));
                    }
                    break;
                }
            }
            found
        };
        if let Some((id, pos, dead, health)) = mob_hit {
            self.hub
                .send_about(id, play::hurt_animation(self.ids.hurt_animation, id, 0.0));
            self.hub.send_about(
                id,
                play::mob_data(self.ids.set_entity_data, id, health, None, None, None),
            );
            self.emit_vibration(
                pos,
                if dead {
                    "minecraft:entity_die"
                } else {
                    "minecraft:entity_damage"
                },
            );
            return;
        }
        let villager = self
            .sim()
            .villagers
            .lock()
            .unwrap()
            .iter()
            .find(|(_, v)| v.uuid == target_uuid && v.health > 0.0)
            .map(|(&id, _)| id);
        if let Some(id) = villager {
            self.hurt_villager(id, damage, attacker.map(Uuid::from_u128));
        }
    }

    /// `ChargeAttack.dealDamageToTarget` + `dealKnockBack`:
    /// `hurtServer(mobAttack, attack_damage)` и `causeExtraKnockback` с
    /// направлением по yaw атакующего и `power` из `dealKnockBack`.
    fn nautilus_charge_hit(&self, hit: NautilusHit) {
        let NautilusHit {
            attacker,
            victim,
            species,
            from,
            yaw,
            attack,
            power,
        } = hit;
        let attacker_uuid = Uuid::from_u128(attacker);
        let victim_uuid = Uuid::from_u128(victim);
        let mut damage = survival::mob_damage_for(self.difficulty(), attack);
        if damage > 0.0 {
            let now = self.game_time.load(Ordering::Relaxed);
            let mut hits = self.mob_hits.lock().unwrap();
            match hits.get(&victim_uuid).copied() {
                Some((at, last)) if now.wrapping_sub(at) < 10 => {
                    if damage <= last {
                        damage = 0.0;
                    } else {
                        hits.insert(victim_uuid, (at, damage));
                        damage -= last;
                    }
                }
                _ => {
                    hits.insert(victim_uuid, (now, damage));
                }
            }
            if hits.len() > 256 {
                hits.retain(|_, (at, _)| now.wrapping_sub(*at) < 10);
            }
        }
        let yaw_rad = f64::from(yaw * 0.017453292f32);
        let xd = f64::from(chunkwake_worldgen::carver::sin(yaw_rad));
        let zd = -f64::from(chunkwake_worldgen::carver::cos(yaw_rad));
        let player = {
            let players = self.hub.players.lock().unwrap();
            players
                .get(&victim_uuid)
                .map(|p| (p.entity_id, p.pos, p.on_ground))
        };
        if let Some((entity, _pos, on_ground)) = player {
            if !self.client_loaded(victim_uuid) {
                return;
            }
            if damage > 0.0
                && self.push_control(
                    victim_uuid,
                    Control::Hurt(damage, Cause::Mob(species.name()), Some(from), 0.0, 0),
                )
                && let Some(l) = self.live.lock().unwrap().get_mut(&victim_uuid)
            {
                l.last_hurt_by = Some(attacker);
                l.last_hurt_by_at = self.game_time.load(Ordering::Relaxed);
            }
            if power > 0.0 {
                let len = (xd * xd + zd * zd).sqrt();
                if len > 1e-4 {
                    let p = f64::from(power);
                    let vel = [
                        -xd / len * p,
                        if on_ground { p.min(0.4) } else { 0.0 },
                        -zd / len * p,
                    ];
                    self.hub.send(
                        None,
                        play::set_entity_motion(self.ids.set_entity_motion, entity, vel),
                    );
                }
            }
            return;
        }
        let mut mob_hit = None;
        {
            let mut mobs = self.sim().mobs.lock().unwrap();
            for (&id, e) in mobs.iter_mut() {
                if e.mob.uuid != victim {
                    continue;
                }
                if damage > 0.0
                    && e.mob.alive()
                    && let Some(dead) = crate::mobs::hurt(
                        &mut e.mob,
                        damage,
                        crate::mobs::Source::at(from, Some(attacker)),
                        0.0,
                    )
                {
                    mob_hit = Some((id, e.mob.pos, dead, e.mob.health));
                }
                if power > 0.0 {
                    mb::knockback(&mut e.mob, f64::from(power), xd, zd);
                }
                break;
            }
        }
        if let Some((id, pos, dead, health)) = mob_hit {
            self.hub
                .send_about(id, play::hurt_animation(self.ids.hurt_animation, id, 0.0));
            self.hub.send_about(
                id,
                play::mob_data(self.ids.set_entity_data, id, health, None, None, None),
            );
            self.emit_vibration(
                pos,
                if dead {
                    "minecraft:entity_die"
                } else {
                    "minecraft:entity_damage"
                },
            );
            return;
        }
        let villager = self
            .sim()
            .villagers
            .lock()
            .unwrap()
            .iter()
            .find(|(_, v)| v.uuid == victim_uuid && v.health > 0.0)
            .map(|(&id, _)| id);
        if let Some(id) = villager
            && damage > 0.0
        {
            self.hurt_villager_by_mob(id, damage, attacker_uuid, species, from);
        }
    }

    fn mob_strike(
        &self,
        species: Species,
        attacker: Uuid,
        target: Uuid,
        from: [f64; 3],
        attack: f32,
    ) {
        // `Creeper.doHurtTarget`: удар засчитан, урона нет — он взрывается.
        if species == Species::Creeper {
            return;
        }
        // `Warden.doHurtTarget`: событие 4, звук `attack_impact` (10/тон)
        // и `SonicBoom.setCooldown(40)` до проверки неуязвимости цели.
        if species == Species::Warden {
            let id = {
                let mut mobs = self.sim().mobs.lock().unwrap();
                mobs.iter_mut()
                    .find(|(_, e)| e.mob.uuid == attacker.as_u128())
                    .map(|(&id, e)| {
                        e.mob.sonic_cooldown = 40;
                        id
                    })
            };
            if let Some(id) = id {
                self.hub
                    .send_about(id, inv::entity_event(self.ids.entity_event, id, 4));
            }
            self.play_sound(
                None,
                "minecraft:entity.warden.attack_impact",
                crate::sounds::HOSTILE,
                from,
                10.0,
                mob_pitch(false),
            );
        }
        let difficulty = self.difficulty().id();
        let mut damage = survival::mob_damage_for(self.difficulty(), attack);
        if damage <= 0.0 {
            return;
        }
        // `LivingEntity.hurtServer`: 10 тиков после удара (`invulnerableTime`
        // > 10) проходит только превышение над прошлым ударом. Слизень бьёт
        // касанием каждый тик — без этого он наносил бы 20 ударов в секунду.
        {
            let now = self.game_time.load(Ordering::Relaxed);
            let mut hits = self.mob_hits.lock().unwrap();
            match hits.get(&target).copied() {
                Some((at, last)) if now.wrapping_sub(at) < 10 => {
                    if damage <= last {
                        return;
                    }
                    hits.insert(target, (at, damage));
                    damage -= last;
                }
                _ => {
                    hits.insert(target, (now, damage));
                }
            }
            if hits.len() > 256 {
                hits.retain(|_, (at, _)| now.wrapping_sub(*at) < 10);
            }
        }
        let player = {
            let players = self.hub.players.lock().unwrap();
            players
                .get(&target)
                .map(|p| (p.entity_id, p.pos, p.on_ground))
        };
        let Some((entity, pos, on_ground)) = player else {
            // Не игрок: моб или житель. Урон и анимация — как у обычного удара.
            let mob_hit = {
                let mut mobs = self.sim().mobs.lock().unwrap();
                let mut found = None;
                for (&id, e) in mobs.iter_mut() {
                    if e.mob.uuid == target.as_u128() && e.mob.alive() {
                        if let Some(dead) = crate::mobs::hurt(
                            &mut e.mob,
                            damage,
                            crate::mobs::Source::at(from, Some(attacker.as_u128())),
                            0.4,
                        ) {
                            found = Some((id, e.mob.pos, dead, e.mob.health));
                        }
                        break;
                    }
                }
                found
            };
            if let Some((id, pos, dead, health)) = mob_hit {
                self.hub
                    .send_about(id, play::hurt_animation(self.ids.hurt_animation, id, 0.0));
                self.hub.send_about(
                    id,
                    play::mob_data(self.ids.set_entity_data, id, health, None, None, None),
                );
                self.emit_vibration(
                    pos,
                    if dead {
                        "minecraft:entity_die"
                    } else {
                        "minecraft:entity_damage"
                    },
                );
                return;
            }
            let villager = self
                .sim()
                .villagers
                .lock()
                .unwrap()
                .iter()
                .find(|(_, v)| v.uuid == target && v.health > 0.0)
                .map(|(&id, _)| id);
            if let Some(id) = villager {
                self.hurt_villager_by_mob(id, damage, attacker, species, from);
            }
            return;
        };
        // `isInvulnerableTo` раньше счёта неуязвимости: незагрузившегося
        // клиента удар не задевает и `lastHurt` не меняет.
        if !self.client_loaded(target) {
            return;
        }
        // Запоминаем удар раввагера: сессия защищающегося вызовет
        // `Ravager.blockedByItem`, если удар заблокирует щит.
        if species == Species::Ravager {
            let now = self.game_time.load(Ordering::Relaxed);
            self.mob_strikes
                .lock()
                .unwrap()
                .insert(target, (attacker.as_u128(), now));
        }
        if !self.push_control(
            target,
            Control::Hurt(damage, Cause::Mob(species.name()), Some(from), 0.0, 0),
        ) {
            if species == Species::Ravager {
                self.mob_strikes.lock().unwrap().remove(&target);
            }
            return;
        }
        if let Some(l) = self.live.lock().unwrap().get_mut(&target) {
            l.last_hurt_by = Some(attacker.as_u128());
            l.last_hurt_by_at = self.game_time.load(Ordering::Relaxed);
        }
        // `WitherSkeleton.doHurtTarget`: иссушение на 10 секунд.
        if species == Species::WitherSkeleton
            && let Some(id) = self.survival.effects.get("minecraft:wither").copied()
        {
            let _ = self.push_control(
                target,
                Control::Effect {
                    effect: crate::survival::Effect::plain(id, 0, 200),
                    force: false,
                    command: false,
                },
            );
        }
        // `Husk.doHurtTarget`: голод на 140 тиков.
        if species == Species::Husk
            && let Some(id) = self.survival.effects.get("minecraft:hunger").copied()
        {
            let _ = self.push_control(
                target,
                Control::Effect {
                    effect: crate::survival::Effect::plain(id, 0, 140),
                    force: false,
                    command: false,
                },
            );
        }
        // `CaveSpider.doHurtTarget`: яд 7 с на обычной, 15 с на сложной.
        if species == Species::CaveSpider {
            let duration = match difficulty {
                2 => 140,
                3 => 300,
                _ => 0,
            };
            if duration > 0
                && let Some(id) = self.survival.effects.get("minecraft:poison").copied()
            {
                let _ = self.push_control(
                    target,
                    Control::Effect {
                        effect: crate::survival::Effect::plain(id, 0, duration),
                        force: false,
                        command: false,
                    },
                );
            }
        }
        // `MagmaCube.doHurtTarget`: поджигает цель на 5 секунд.
        if species == Species::MagmaCube {
            let _ = self.push_control(target, Control::Ignite(5));
        }
        // `AbstractCubeMob.dealDamage`: звук удара после прошедшего урона.
        if species.is_cube() {
            let pitch = (rand::random::<f32>() - rand::random::<f32>()) * 0.2 + 1.0;
            let sound = if species == Species::Slime {
                "minecraft:entity.slime.attack"
            } else {
                "minecraft:entity.magma_cube.squish"
            };
            self.play_sound(None, sound, crate::sounds::HOSTILE, from, 1.0, pitch);
        }
        let d = [from[0] - pos[0], from[2] - pos[2]];
        let len = (d[0] * d[0] + d[1] * d[1]).sqrt();
        if len > 1e-4 {
            let vel = [
                -d[0] / len * mb::KNOCKBACK,
                if on_ground { mb::KNOCKBACK } else { 0.0 },
                -d[1] / len * mb::KNOCKBACK,
            ];
            self.hub.send(
                None,
                play::set_entity_motion(self.ids.set_entity_motion, entity, vel),
            );
        }
    }

    /// Естественный спавн по тику (`NaturalSpawner.spawnForChunk`): чанки
    /// симуляции в 128 блоках от игрока, лимит категории `max × чанки / 289`
    /// по мобам, которые могут исчезнуть. Монстры — каждый тик (не в мирной
    /// сложности и при `spawn_monsters`), существа — раз в 400 тиков; всё при
    /// `spawn_mobs`. Мир читается под одним замком, мобы появляются после.
    pub(super) fn tick_natural_spawn(&self) {
        use rand::Rng;
        use rand::seq::SliceRandom;
        if !self.vars.flag("spawn_mobs") {
            return;
        }
        let now = self.game_time.load(Ordering::Relaxed);
        let monsters =
            self.difficulty() != Difficulty::Peaceful && self.vars.flag("spawn_monsters");
        let creatures = now.rem_euclid(mb::CREATURE_SPAWN_PERIOD as i64) == 0;
        let dim = self.active_dim();
        let players: Vec<[f64; 3]> = {
            let players = self.hub.players.lock().unwrap();
            players
                .values()
                .filter(|p| p.collects && p.dimension == dim)
                .map(|p| p.pos)
                .collect()
        };
        if players.is_empty() {
            return;
        }
        let simulated = self.simulated_set();
        let near = mb::DESPAWN_DISTANCE * mb::DESPAWN_DISTANCE;
        let mut chunks: Vec<(i32, i32)> = simulated
            .iter()
            .copied()
            .filter(|&(cx, cz)| {
                let (x, z) = (f64::from(cx * 16 + 8), f64::from(cz * 16 + 8));
                players
                    .iter()
                    .any(|p| (p[0] - x).powi(2) + (p[2] - z).powi(2) < near)
            })
            .collect();
        if chunks.is_empty() {
            return;
        }
        let slot = |c: mb::Category| c as usize;
        let mut counts = [0usize; mb::Category::ALL.len()];
        // `NaturalSpawner.createState`: не считаются `isPersistenceRequired`
        // и `requiresCustomPersistence` (наездник, поводок, рейд, эндермен с блоком).
        let raiders: FastSet<u128> = self
            .raids
            .lock()
            .unwrap()
            .iter()
            .flat_map(|r| r.raiders.iter().copied())
            .collect();
        for e in self.sim().mobs.lock().unwrap().values() {
            let m = &e.mob;
            let chunk = (
                (m.pos[0].floor() as i32) >> 4,
                (m.pos[2].floor() as i32) >> 4,
            );
            // Кап считает только симуляцию. Дальние записи в карте сюда не входят.
            if !simulated.contains(&chunk) {
                continue;
            }
            let ctx = mb::DespawnCtx {
                passenger: e.vehicle.is_some(),
                in_raid: raiders.contains(&m.uuid),
            };
            if m.alive()
                && !m.persistent
                && !m.species.is_misc()
                && !mb::requires_custom_persistence(m, ctx)
            {
                counts[slot(m.species.category())] += 1;
            }
        }
        let weather = self.vars.weather();
        let light = SpawnLight {
            darken: self.sky_darken_now(dim, weather.rain, weather.thunder),
            thundering: weather.thunder,
            rules: if dim.environment() == DynamicEnvironment::Nether {
                mb::MonsterLight::NETHER
            } else {
                mb::MonsterLight::OVERWORLD
            },
            world_spawn: if dim.environment() == DynamicEnvironment::Normal {
                self.vars.world_spawn(dim.key())
            } else {
                None
            },
        };
        let player_chunks: Vec<(i32, i32)> = players
            .iter()
            .map(|p| ((p[0].floor() as i32) >> 4, (p[2].floor() as i32) >> 4))
            .collect();
        let cap_chunks = mb::spawn_cap_chunks(&player_chunks);
        let mut rng = rand::thread_rng();
        chunks.shuffle(&mut rng);
        let mut plan: Vec<(Species, [i32; 3], bool)> = Vec::new();
        // `LocalMobCapCalculator` и `PotentialCalculator` живут один цикл спавна.
        let mut local_counts = vec![[0u32; mb::Category::ALL.len()]; players.len()];
        let mut potential = mb::SpawnPotential::default();
        self.with_world(|w| {
            for cat in mb::Category::ALL {
                let on = match cat {
                    mb::Category::Monster => monsters,
                    mb::Category::Creature => creatures,
                    // `MobCategory.isFriendly`/`isPersistent`: амбиент и
                    // водные категории идут каждый тик, существа — раз в 400.
                    _ => true,
                };
                if !on {
                    continue;
                }
                let cap = mb::mob_cap(cat, cap_chunks);
                for &chunk in &chunks {
                    if counts[slot(cat)] >= cap {
                        break;
                    }
                    // `SpawnState.canSpawnForCategoryLocal`: достаточно одного
                    // nearby-игрока, у которого категория ещё не на лимите.
                    let near_counts: Vec<u32> = mb::players_near_chunk(&players, chunk)
                        .into_iter()
                        .map(|i| local_counts[i][slot(cat)])
                        .collect();
                    if !mb::local_cap_allows(&near_counts, cat.max()) {
                        continue;
                    }
                    let found = self.spawn_in_chunk(w, cat, chunk, light, &players, &mut potential);
                    for &(_, at, _) in &found {
                        let mob_chunk = (at[0] >> 4, at[2] >> 4);
                        for i in mb::players_near_chunk(&players, mob_chunk) {
                            local_counts[i][slot(cat)] += 1;
                        }
                    }
                    counts[slot(cat)] += found.len();
                    plan.extend(found);
                }
            }
        });
        // `ZombieGroupData`: 5 % на всю группу; `AgeableMobGroupData(0.05)`:
        // у животных 5 % только у членов группы после первого.
        let mut zombie_baby = false;
        let mut tried_camel = false;
        for (species, at, first) in plan {
            let zombie = species.is_zombie_like();
            if first {
                tried_camel = false;
                zombie_baby = zombie && rng.r#gen::<f64>() < 0.05;
            }
            let animal = matches!(
                species,
                Species::Cow
                    | Species::Pig
                    | Species::Sheep
                    | Species::Chicken
                    | Species::Wolf
                    | Species::Cat
                    | Species::Parrot
            );
            let baby = zombie_baby || (!first && animal && rng.r#gen::<f64>() < 0.05);
            let pos = [
                f64::from(at[0]) + 0.5,
                f64::from(at[1]),
                f64::from(at[2]) + 0.5,
            ];
            let yaw = rng.r#gen::<f32>() * 360.0;
            if species == Species::Husk
                && camel_husk_attempt(
                    &mut tried_camel,
                    || {
                        let (width, height) = Species::CamelHusk.size();
                        self.with_world(|w| {
                            mb::box_free(pos, width, height, &|cell| {
                                self.shape_at(w.block(cell), cell)
                            })
                        })
                    },
                    || rng.r#gen(),
                )
            {
                let Some(front) =
                    self.spawn_mob_with(species, pos, yaw, baby, Some("NATURAL"), |m| {
                        // Не резервировать ещё и курицу для детёныша-наездника.
                        m.passenger = true;
                        m.equipment[0] = self
                            .item_id("minecraft:iron_spear")
                            .map(|id| Stack::new(id, 1));
                    })
                else {
                    continue;
                };
                if let Some(mount) =
                    self.spawn_mob(Species::CamelHusk, pos, yaw, false, Some("NATURAL"))
                {
                    let mut riders = vec![front];
                    if let Some(rear) =
                        self.spawn_mob(Species::Parched, pos, yaw, false, Some("NATURAL"))
                    {
                        riders.push(rear);
                    }
                    self.seat_camel_husk(mount, &riders);
                }
            } else {
                self.spawn_mob(species, pos, yaw, baby, Some("NATURAL"));
            }
        }
    }

    /// `PhantomSpawner.tick`: раз в 60..119 секунд (Paper defaults) проверяет
    /// бессонных игроков (`time_since_rest`: `nextInt(t) >= 72000`), ночью и
    /// выше `sea_level` с открытым небом; над каждым с шансом по
    /// `DifficultyInstance` пытается призвать 1..(сложность+1) фантомов в
    /// `pos.above(20 + nextInt(15)).east(±10).south(±10)`. На каждого —
    /// отменяемое `PhantomPreSpawnEvent` (`c` — пропустить, `a` — прервать
    /// группу), затем спавн `NATURAL` с `Paper.SpawningEntity` = UUID игрока.
    pub(super) fn tick_phantom_spawner(&self) {
        use rand::Rng;
        if !self.vars.flag("spawn_phantoms") {
            return;
        }
        let dim = self.active_dim();
        // `PhantomSpawner` есть только у мира с небом (`Overworld`-подобные);
        // у Ада и Края `hasSkyLight` false и спавнера нет.
        if dim.environment() != DynamicEnvironment::Normal {
            return;
        }
        let state = self.dim_state();
        let prev = state.phantom_next_tick.load(Ordering::Relaxed);
        let now = prev.wrapping_sub(1);
        state.phantom_next_tick.store(now, Ordering::Relaxed);
        if now > 0 {
            return;
        }
        let mut rng = rand::thread_rng();
        let min = mb::PHANTOM_SPAWN_MIN_SECONDS;
        let max = mb::PHANTOM_SPAWN_MAX_SECONDS;
        let delay = (min + rng.gen_range(0..=(max - min).max(0))) * 20;
        state.phantom_next_tick.store(now + delay, Ordering::Relaxed);
        let has_sky = self.template().has_skylight;
        let weather = self.vars.weather();
        let darken = self.sky_darken_now(dim, weather.rain, weather.thunder);
        if darken < 5 && has_sky {
            return;
        }
        let players: Vec<(Uuid, [f64; 3], u8)> = {
            let players = self.hub.players.lock().unwrap();
            players
                .values()
                .filter(|p| p.collects && p.dimension == dim)
                .map(|p| (p.entry.uuid, p.pos, p.entry.game_mode as u8))
                .collect()
        };
        if players.is_empty() {
            return;
        }
        let difficulty = self.difficulty();
        let effective = mb::phantom_effective_difficulty(
            difficulty.id(),
            self.game_time.load(Ordering::Relaxed),
        );
        let key = (
            "minecraft:custom".to_owned(),
            "minecraft:time_since_rest".to_owned(),
        );
        let rests: Vec<i32> = {
            let stats = self.stats.lock().unwrap();
            players
                .iter()
                .map(|(uuid, _, _)| {
                    stats
                        .get(uuid)
                        .and_then(|s| s.get(&key))
                        .copied()
                        .unwrap_or(0)
                        .clamp(1, i32::MAX)
                })
                .collect()
        };
        let sea_level = self.login.spawn.sea_level;
        let mut plans: Vec<([i32; 3], i32, Uuid)> = Vec::new();
        for (idx, &(uuid, pos, game_mode)) in players.iter().enumerate() {
            // `phantomsDoNotSpawnOnCreativePlayers` и наблюдатели — не спавнят.
            if game_mode == 1 || game_mode == 3 {
                continue;
            }
            let block = [
                pos[0].floor() as i32,
                pos[1].floor() as i32,
                pos[2].floor() as i32,
            ];
            if has_sky {
                if block[1] < sea_level {
                    continue;
                }
                let top = self
                    .motion_blocking_top(block[0], block[2])
                    .unwrap_or(block[1]);
                if block[1] < top {
                    continue;
                }
            }
            // `difficultyInstance.isHarderThan(random.nextFloat() * 3.0F)`.
            if !(effective > rng.r#gen::<f32>() * 3.0) {
                continue;
            }
            // `if (random.nextInt(timeSinceRest) < playerInsomniaStartTicks) continue;`
            let rest = rests[idx];
            if rest <= 1 || rng.gen_range(0..rest) < mb::PHANTOM_INSOMNIA_TICKS {
                continue;
            }
            let spawn_pos = [
                block[0] + rng.gen_range(-10..=10),
                block[1] + 20 + rng.gen_range(0..15),
                block[2] + rng.gen_range(-10..=10),
            ];
            let valid = self.with_world(|w| {
                let Some(state) = w.block(spawn_pos) else {
                    return false;
                };
                let name = self.state_name(state);
                let full = mb::full_block(self.shape_at(Some(state), spawn_pos));
                let fluid = crate::fluids::state_fluid(&self.survival.placement, state).is_some();
                let signal = crate::redstone::is_signal_source(name);
                let prevent = self
                    .survival
                    .block_tags
                    .get("minecraft:prevent_mob_spawning_inside")
                    .is_some_and(|tags| tags.contains(name));
                mb::phantom_spawn_cell_ok(name, full, fluid, signal, prevent)
            });
            if !valid {
                continue;
            }
            let count = 1 + rng.gen_range(0..=i32::from(difficulty.id()));
            plans.push((spawn_pos, count, uuid));
        }
        drop(rng);
        for (spawn_pos, count, uuid) in plans {
            for _ in 0..count {
                if let Some(reply) = self.sync_event(Event::PhantomPreSpawn, || {
                    format!(
                        "{} {} {} {} {}",
                        dim.key(),
                        spawn_pos[0],
                        spawn_pos[1],
                        spawn_pos[2],
                        uuid
                    )
                }) {
                    let reply = reply.trim();
                    if reply == "a" {
                        break;
                    }
                    if reply == "c" {
                        continue;
                    }
                }
                let pos = [
                    f64::from(spawn_pos[0]) + 0.5,
                    f64::from(spawn_pos[1]),
                    f64::from(spawn_pos[2]) + 0.5,
                ];
                let spawner = uuid.as_u128();
                self.spawn_mob_with(Species::Phantom, pos, 0.0, false, Some("NATURAL"), |m| {
                    m.phantom_spawning_entity = Some(spawner);
                });
            }
        }
    }

    /// `Structure.spawnOverrides`: список мобов структуры в точке, если он есть.
    fn structure_spawn_entries(
        &self,
        pos: [i32; 3],
        cat: mb::Category,
    ) -> Option<Vec<mb::SpawnEntry>> {
        let at = self.structures_at_fn()?;
        let piece_names = at(pos);
        let full_names = self
            .structures_full_at_fn()
            .map_or_else(std::collections::HashSet::new, |full| full(pos));
        mb::structure_spawn_for(
            &piece_names,
            &full_names,
            &self.survival.structure_spawns,
            cat,
        )
        .map(|spawn| spawn.entries.clone())
    }

    /// Одна попытка категории в чанке (`spawnCategoryForChunk`): случайная
    /// точка от дна мира до поверхности + 1, список вида по биому этой точки.
    fn spawn_in_chunk(
        &self,
        w: &WorldView<'_>,
        cat: mb::Category,
        (cx, cz): (i32, i32),
        light: SpawnLight,
        players: &[[f64; 3]],
        potential: &mut mb::SpawnPotential,
    ) -> Vec<(Species, [i32; 3], bool)> {
        use rand::Rng;
        let mut rng = rand::thread_rng();
        let (x, z) = (
            cx * 16 + rng.gen_range(0..16),
            cz * 16 + rng.gen_range(0..16),
        );
        let Some(top) = self.surface_y(w, x, z) else {
            return Vec::new();
        };
        let start = [x, rng.gen_range(self.min_y()..=top + 1), z];
        // Внутри полного блока (`isRedstoneConductor`) чанк пропускается.
        if w.block(start)
            .is_some_and(|s| mb::full_block(self.shape_at(Some(s), start)))
        {
            return Vec::new();
        }
        let table = match cat {
            mb::Category::Monster => &self.survival.monster_spawns,
            mb::Category::Creature => &self.survival.creature_spawns,
            mb::Category::Ambient => &self.survival.ambient_spawns,
            mb::Category::Axolotls => &self.survival.axolotl_spawns,
            mb::Category::UndergroundWaterCreature => &self.survival.underground_water_spawns,
            mb::Category::WaterCreature => &self.survival.water_creature_spawns,
            mb::Category::WaterAmbient => &self.survival.water_ambient_spawns,
        };
        let spawns = self.biome_in(w, start).and_then(|b| table.get(b as usize));
        let entries: Vec<mb::SpawnEntry> = spawns
            .map(|b| {
                b.entries
                    .iter()
                    .map(|(name, weight, min, max)| mb::SpawnEntry {
                        species: Species::from_name(name),
                        weight: *weight,
                        min: *min,
                        max: *max,
                    })
                    .collect()
            })
            .unwrap_or_default();
        // `getMobsAt` без структур не может дать других записей: пустой список
        // биома не требует перебора групп и случайных шагов.
        if entries.is_empty() && self.structures_at_fn().is_none() {
            return Vec::new();
        }
        let costs = spawns.map_or(&[][..], |b| b.costs.as_slice());
        let mut nearest = |p: [i32; 3]| {
            let c = [
                f64::from(p[0]) + 0.5,
                f64::from(p[1]),
                f64::from(p[2]) + 0.5,
            ];
            players
                .iter()
                .map(|q| mb::dist2(*q, c))
                .min_by(f64::total_cmp)
        };
        let mut fit_rng = rand::thread_rng();
        let mut fits = |species: Species, pos: [i32; 3], _: f64| {
            if !self.spawn_fits(w, species, pos, light, &mut fit_rng) {
                return false;
            }
            // `SpawnState.canSpawn`: заряд моба в биоме должен оставить
            // потенциальную энергию в пределах `energy_budget`.
            if let Some((_, budget, charge)) =
                costs.iter().find(|(name, _, _)| name == species.name())
            {
                let charge = *charge;
                if potential.energy(pos, charge) > *budget {
                    return false;
                }
                potential.add(pos, charge);
            }
            true
        };
        let mut roll = || rng.r#gen::<f64>();
        let mut override_at = |p: [i32; 3]| self.structure_spawn_entries(p, cat);
        mb::spawn_packs(
            start,
            &entries,
            &mut override_at,
            &mut nearest,
            &mut fits,
            &mut roll,
        )
    }

    /// Место для моба (`SpawnPlacementTypes.ON_GROUND`, `noCollision` рамки
    /// и правила вида): прочная опора, не запрещённый пол, свободные клетка и
    /// клетка над ней без жидкости и опасных блоков, место под рамку; монстру —
    /// темнота (`isDarkEnoughToSpawn`), животному — трава и свет больше 8.
    fn spawn_fits(
        &self,
        w: &WorldView<'_>,
        species: Species,
        pos: [i32; 3],
        light: SpawnLight,
        rng: &mut impl rand::Rng,
    ) -> bool {
        let feet = [
            f64::from(pos[0]) + 0.5,
            f64::from(pos[1]),
            f64::from(pos[2]) + 0.5,
        ];
        if let Some(spawn) = light.world_spawn
            && mb::dist2(spawn, feet) < mb::MIN_SPAWN_DISTANCE * mb::MIN_SPAWN_DISTANCE
        {
            return false;
        }
        // `SpawnPlacementTypes.IN_WATER`: другая ветка правил, без опоры.
        if species.category().is_water() || matches!(species, Species::Guardian | Species::Drowned)
        {
            return self.water_spawn_fits(w, species, pos, light, rng);
        }
        let sky = w.sky_light_at(pos).unwrap_or(0);
        let block = w.block_light_at(pos).unwrap_or(0);
        // Днём на поверхности монстры (кроме слизней и магмовых кубов) не
        // спавнятся при любом броске: отсекаем до расчёта формы и опоры,
        // иначе перебор всех чанков в ясный полдень стоял сотни микроссекунд.
        if species.category() == mb::Category::Monster
            && !matches!(species, Species::Slime | Species::MagmaCube)
        {
            let darken = if light.thundering { 10 } else { light.darken };
            if i32::from(mb::raw_brightness(sky, block, darken)) > i32::from(light.rules.level.1)
                || (light.rules.block_limit < 15 && block > light.rules.block_limit)
            {
                return false;
            }
        }
        let below = [pos[0], pos[1] - 1, pos[2]];
        let Some(floor) = w.block(below) else {
            return false;
        };
        if !mb::sturdy_top(self.shape_at(Some(floor), below))
            || mb::spawn_floor_forbidden(self.state_name(floor))
        {
            return false;
        }
        for cell in [pos, [pos[0], pos[1] + 1, pos[2]]] {
            let Some(s) = w.block(cell) else {
                return false;
            };
            if mb::full_block(self.shape_at(Some(s), cell))
                || crate::fluids::state_fluid(&self.survival.placement, s).is_some()
                || mb::spawn_cell_forbidden(self.state_name(s))
            {
                return false;
            }
        }
        let (width, height) = species.size();
        let shape = |c: [i32; 3]| self.shape_at(w.block(c), c);
        if !mb::box_free(feet, width, height, &shape) {
            return false;
        }
        // `Bat.checkBatSpawnRules`: ниже поверхности, 50 %, не ярче
        // `nextInt(4)`, опора из `#minecraft:bats_spawnable_on`.
        if species.category() == mb::Category::Ambient {
            let Some(surface) = self.surface_y(w, pos[0], pos[2]) else {
                return false;
            };
            if pos[1] >= surface || rng.r#gen::<bool>() {
                return false;
            }
            let raw = i32::from(mb::raw_brightness(sky, block, light.darken));
            if raw > rng.gen_range(0..4) {
                return false;
            }
            return self
                .survival
                .block_tags
                .get("minecraft:bats_spawnable_on")
                .is_some_and(|tags| tags.contains(self.state_name(floor)));
        }
        // `Slime.checkSlimeSpawnRules`: темнота не нужна. Болото на высоте
        // 51–69 — по шансу луны и свету; иначе слизневый чанк ниже y 40.
        if species == Species::Slime {
            let swamp = self.biome_in(w, pos).is_some_and(|b| {
                let names = &self.survival.biome_names;
                let tags = self
                    .survival
                    .biome_tags
                    .get("minecraft:allows_surface_slime_spawns");
                names
                    .get(b as usize)
                    .is_some_and(|n| tags.is_some_and(|t| t.contains(n.as_str())))
            });
            if swamp && pos[1] > 50 && pos[1] < 70 {
                let chance = mb::cube::surface_spawn_chance(self.day_time.load(Ordering::Relaxed));
                if rng.r#gen::<f32>() < chance
                    && i32::from(mb::raw_brightness(sky, block, light.darken))
                        <= rng.gen_range(0..8)
                {
                    return true;
                }
            }
            let roll = rng.gen_range(0..10) == 0;
            return roll
                && mb::cube::slime_chunk(pos[0] >> 4, pos[2] >> 4, self.seed)
                && pos[1] < 40;
        }
        // `MagmaCube.checkMagmaCubeSpawnRules` — только сложность; тьма не
        // проверяется, поэтому в крепости Ада они спавнятся при любом свете.
        if species == Species::MagmaCube {
            return true;
        }
        match species.category() {
            mb::Category::Monster => {
                let mut roll = || rng.r#gen::<f64>();
                mb::dark_enough(
                    sky,
                    block,
                    light.darken,
                    light.thundering,
                    light.rules,
                    &mut roll,
                )
            }
            mb::Category::Creature => {
                chunkwake_world::has_flag(floor, chunkwake_world::flags::GRASS)
                    && mb::bright_enough(sky, block)
            }
            _ => false,
        }
    }

    /// `WaterAnimal.checkSurfaceWaterAnimalSpawnRules` + `IN_WATER`: y в
    /// `[sea-13, sea]`, вода в клетке и снизу, над клеткой — вода, рамка свободна.
    /// Светящийся спрут — отдельное правило: ниже `sea−33`, абсолютная тьма.
    /// Проверка места для `BaseSpawner`: без дистанции до игрока и без света,
    /// только `SpawnPlacements`-геометрия (вода или твёрдая опора и свободная
    /// рамка). Точка уже выбрана в окне спавнера.
    pub(super) fn spawner_fits(&self, species: Species, pos: [i32; 3]) -> bool {
        let water = |p: [i32; 3]| {
            self.block(p)
                .and_then(|s| crate::fluids::state_fluid(&self.survival.placement, s))
                .is_some_and(|f| f.kind == crate::fluids::Kind::Water)
        };
        if species.category().is_water() || matches!(species, Species::Guardian | Species::Drowned)
        {
            if !water(pos) || !water([pos[0], pos[1] - 1, pos[2]]) {
                return false;
            }
            let above = [pos[0], pos[1] + 1, pos[2]];
            return self
                .block(above)
                .is_none_or(|s| !mb::full_block(self.shape_at(Some(s), above)));
        }
        let below = [pos[0], pos[1] - 1, pos[2]];
        let Some(floor) = self.block(below) else {
            return false;
        };
        if !mb::sturdy_top(self.shape_at(Some(floor), below))
            || mb::spawn_floor_forbidden(self.state_name(floor))
        {
            return false;
        }
        for cell in [pos, [pos[0], pos[1] + 1, pos[2]]] {
            let Some(s) = self.block(cell) else {
                return false;
            };
            if mb::full_block(self.shape_at(Some(s), cell))
                || crate::fluids::state_fluid(&self.survival.placement, s).is_some()
                || mb::spawn_cell_forbidden(self.state_name(s))
            {
                return false;
            }
        }
        let (width, height) = species.size();
        let feet = [
            f64::from(pos[0]) + 0.5,
            f64::from(pos[1]),
            f64::from(pos[2]) + 0.5,
        ];
        let shape = |c: [i32; 3]| self.shape_at(self.block(c), c);
        mb::box_free(feet, width, height, &shape)
    }

    fn water_spawn_fits(
        &self,
        w: &WorldView<'_>,
        species: Species,
        pos: [i32; 3],
        light: SpawnLight,
        rng: &mut impl rand::Rng,
    ) -> bool {
        let sea = self.login.spawn.sea_level;
        let water = |p: [i32; 3]| {
            w.block(p)
                .and_then(|s| crate::fluids::state_fluid(&self.survival.placement, s))
                .is_some_and(|f| f.kind == crate::fluids::Kind::Water)
        };
        if species == Species::Guardian {
            // `SpawnPlacements.Type.IN_WATER` без высотного окна WaterAnimal;
            // `Guardian.checkSpawnRules` — только сложность (уже проверена).
            if !water(pos) {
                return false;
            }
            let above = [pos[0], pos[1] + 1, pos[2]];
            return self
                .block(above)
                .is_none_or(|s| !mb::full_block(self.shape_at(Some(s), above)));
        }
        if species == Species::Drowned {
            if !water(pos)
                || !water([pos[0], pos[1] - 1, pos[2]])
                || !mb::dark_enough(
                    w.sky_light_at(pos).unwrap_or(0),
                    w.block_light_at(pos).unwrap_or(0),
                    light.darken,
                    light.thundering,
                    light.rules,
                    &mut || rng.r#gen::<f64>(),
                )
            {
                return false;
            }
            let frequent = self
                .biome_in(w, pos)
                .and_then(|b| self.survival.biome_names.get(b as usize))
                .is_some_and(|name| {
                    self.survival
                        .biome_tags
                        .get(FREQUENT_DROWNED)
                        .is_some_and(|s| s.contains(name.as_str()))
                });
            if !drowned_spawn_roll(pos[1], sea, frequent, |n| rng.gen_range(0..n)) {
                return false;
            }
        } else if species.category() == mb::Category::Axolotls {
            // `Axolotl.checkAxolotlSpawnRules`: только тег
            // `#minecraft:axolotls_spawnable_on` под водой; остальное — IN_WATER.
            if !water(pos) {
                return false;
            }
            let below = [pos[0], pos[1] - 1, pos[2]];
            let Some(floor) = self.block(below) else {
                return false;
            };
            if !self
                .survival
                .block_tags
                .get("minecraft:axolotls_spawnable_on")
                .is_some_and(|tags| tags.contains(self.state_name(floor)))
            {
                return false;
            }
        } else if species.category() == mb::Category::UndergroundWaterCreature {
            if pos[1] > sea - 33 {
                return false;
            }
            let sky = w.sky_light_at(pos).unwrap_or(0);
            let block = w.block_light_at(pos).unwrap_or(0);
            if i32::from(mb::raw_brightness(sky, block, light.darken)) != 0 {
                return false;
            }
            if !water(pos) {
                return false;
            }
            let above = [pos[0], pos[1] + 1, pos[2]];
            if self
                .block(above)
                .is_some_and(|s| mb::full_block(self.shape_at(Some(s), above)))
            {
                return false;
            }
        } else {
            let valid_height = if species == Species::Nautilus {
                nautilus_spawn_height(pos[1], sea)
            } else {
                (sea - 13..=sea).contains(&pos[1])
            };
            if !valid_height {
                return false;
            }
            if !water(pos) || !water([pos[0], pos[1] - 1, pos[2]]) {
                return false;
            }
            if w.block([pos[0], pos[1] + 1, pos[2]])
                .is_none_or(|s| self.state_name(s) != "minecraft:water")
            {
                return false;
            }
        }
        let feet = [
            f64::from(pos[0]) + 0.5,
            f64::from(pos[1]),
            f64::from(pos[2]) + 0.5,
        ];
        let (width, height) = species.size();
        let shape = |c: [i32; 3]| self.shape_at(w.block(c), c);
        mb::box_free(feet, width, height, &shape)
    }

    /// Верхний не воздушный блок столбца (карта высот `WORLD_SURFACE`).
    pub(super) fn surface_y(&self, w: &WorldView<'_>, x: i32, z: i32) -> Option<i32> {
        let column = match w.columns.get(&(x >> 4, z >> 4)) {
            Some((column, _)) => column,
            None if w.flat => w.template,
            None => return None,
        };
        let top = column.top_surface((x & 15) as usize, (z & 15) as usize)?;
        Some(self.min_y() + top as i32)
    }

    /// Биом (сетевой ID) в клетке: палитра 4×4×4 секции.
    fn biome_in(&self, w: &WorldView<'_>, [x, y, z]: [i32; 3]) -> Option<u32> {
        let ry = (y - self.min_y()).max(0) as usize;
        let column = match w.columns.get(&(x >> 4, z >> 4)) {
            Some((column, _)) => column,
            None => self.template(),
        };
        let section = column.sections.get(ry / 16)?;
        Some(section.biome_at(
            ((x & 15) / 4) as usize,
            (ry % 16) / 4,
            ((z & 15) / 4) as usize,
        ))
    }
}

/// `CropBlock.getStateForAge(age + 1)` для тега `bee_growables`.
fn bee_crop_next_age(name: &str, age: u8) -> Option<u8> {
    let max = crate::plants::age_limit(name)?;
    (age < max).then_some(age + 1)
}

/// `Direction.fromYRot`: 0 — юг, 90 — запад, 180 — север, 270 — восток.
fn statue_facing(yaw: f32) -> &'static str {
    match ((yaw.rem_euclid(360.0) + 45.0) / 90.0) as i32 % 4 {
        0 => "south",
        1 => "west",
        2 => "north",
        _ => "east",
    }
}

impl PlayPlan {
    /// `TransportItemsBetweenContainers`: перенос предметов медным големом.
    fn copper_golem_transport_tick(
        &self,
        m: &mut Mob,
        w: &WorldView<'_>,
        world: &mb::World<'_, '_, '_>,
        senses: &mut mb::Senses<'_>,
        viewed_chests: &FastSet<[i32; 3]>,
        sitting_cats: &[([f64; 3], f64, f64)],
    ) {
        // `Mob.isEffectiveAi`: без ИИ (`NoAI`, наездник, смерть) мозг не
        // тикает — поведение транспорта тоже.
        if m.no_ai || m.ridden || !m.alive() {
            return;
        }
        // `CountDownCooldownTicks` для `TRANSPORT_ITEMS_COOLDOWN_TICKS`.
        if let Some(c) = m.transport_cooldown {
            if c > 0 {
                m.transport_cooldown = Some(c - 1);
            } else {
                m.transport_cooldown = None;
            }
        }
        // `canStillUse`: вне активности поведение остановлено (`stop`).
        if !m.transport_active() {
            self.transport_on_start_travelling(m);
            m.nav.can_path_to_targets_below_surface = false;
            return;
        }
        // `start()`: путь ищется без `findSurfacePosition`.
        m.nav.can_path_to_targets_below_surface = true;
        let changed =
            self.transport_update_invalid_target(m, w, world, senses.difficulty, sitting_cats);
        if m.transport_target.is_none() {
            self.transport_on_start_travelling(m);
            m.nav.can_path_to_targets_below_surface = false;
            return;
        }
        if changed {
            return;
        }
        if m.transport_state == mb::TRANSPORT_QUEUING {
            self.transport_on_queuing_for_target(m, w, world, senses, viewed_chests);
        }
        if m.transport_state == mb::TRANSPORT_TRAVELLING {
            self.transport_on_travel_to_target(m, w, world, senses, viewed_chests);
        }
        if m.transport_state == mb::TRANSPORT_INTERACTING {
            self.transport_on_reached_target(m, w);
        }
    }

    fn transport_on_start_travelling(&self, m: &mut Mob) {
        self.transport_clear_opened_chest(m);
        m.golem_state = mb::GOLEM_STATE_IDLE;
        m.transport_state = mb::TRANSPORT_TRAVELLING;
        m.transport_interaction = mb::TRANSPORT_INTERACT_NONE;
        m.transport_ticks = 0;
    }

    fn transport_clear_opened_chest(&self, m: &mut Mob) {
        if let Some(pos) = m.opened_chest_pos.take() {
            m.transport_ops
                .push(mb::TransportOp::Close { uuid: m.uuid, pos });
        }
    }

    fn transport_stop_targeting_current_target(&self, m: &mut Mob) {
        m.transport_ticks = 0;
        m.transport_target = None;
        m.nav.stop();
    }

    fn transport_clear_memories_after_matching_target_found(&self, m: &mut Mob) {
        self.transport_stop_targeting_current_target(m);
        m.transport_visited = None;
        m.transport_unreachable = None;
    }

    fn transport_enter_cooldown(&self, m: &mut Mob) {
        self.transport_stop_targeting_current_target(m);
        m.transport_cooldown = Some(TRANSPORT_IDLE_COOLDOWN);
        m.transport_visited = None;
        m.transport_unreachable = None;
    }

    fn transport_live_memory(memory: &Option<(Vec<[i32; 3]>, u32)>, tick: u32) -> Vec<[i32; 3]> {
        match memory {
            Some((positions, expiry)) if tick.wrapping_sub(*expiry) as i32 <= 0 => {
                positions.clone()
            }
            _ => Vec::new(),
        }
    }

    fn transport_set_visited_block_pos(&self, m: &mut Mob, pos: [i32; 3]) {
        let tick = m.tick_count;
        let mut visited = Self::transport_live_memory(&m.transport_visited, tick);
        if !visited.contains(&pos) {
            visited.push(pos);
        }
        if visited.len() > TRANSPORT_MAX_VISITED {
            self.transport_enter_cooldown(m);
        } else {
            let expiry = tick.wrapping_add(TRANSPORT_MEMORY_TIME);
            m.transport_visited = Some((visited, expiry));
        }
    }

    fn transport_mark_visited_unreachable(&self, m: &mut Mob, pos: [i32; 3]) {
        let tick = m.tick_count;
        let mut visited = Self::transport_live_memory(&m.transport_visited, tick);
        visited.retain(|p| *p != pos);
        let mut unreachable = Self::transport_live_memory(&m.transport_unreachable, tick);
        if !unreachable.contains(&pos) {
            unreachable.push(pos);
        }
        if unreachable.len() > TRANSPORT_MAX_UNREACHABLE {
            self.transport_enter_cooldown(m);
        } else {
            let expiry = tick.wrapping_add(TRANSPORT_MEMORY_TIME);
            m.transport_visited = Some((visited, expiry));
            m.transport_unreachable = Some((unreachable, expiry));
        }
    }

    fn transport_chest_at(&self, w: &WorldView<'_>, pos: [i32; 3]) -> Option<ChestState> {
        self.survival.chests.get(&w.block(pos)?).copied()
    }

    fn transport_chest_partner(
        &self,
        w: &WorldView<'_>,
        pos: [i32; 3],
    ) -> Option<([i32; 3], bool)> {
        let c = self
            .transport_chest_at(w, pos)
            .filter(|c| c.kind != CHEST_SINGLE)?;
        let other = offset(pos, c.connected());
        let o = self.transport_chest_at(w, other)?;
        (o.same_family(c) && o.facing == c.facing && o.kind == 3 - c.kind)
            .then_some((other, c.kind == CHEST_RIGHT))
    }

    fn transport_container_positions(&self, w: &WorldView<'_>, pos: [i32; 3]) -> Vec<[i32; 3]> {
        match self.transport_chest_partner(w, pos) {
            Some((partner, clicked_right)) => {
                if clicked_right {
                    vec![pos, partner]
                } else {
                    vec![partner, pos]
                }
            }
            None => vec![pos],
        }
    }

    fn transport_container_items(&self, w: &WorldView<'_>, pos: [i32; 3]) -> Vec<Slot> {
        let size = w
            .block(pos)
            .map_or(27, |s| container_size(self.state_name(s)));
        let mut slots = vec![None; size];
        let Some(be) = w.block_entity_at(pos) else {
            return slots;
        };
        for t in be.nbt.get("Items").and_then(Tag::as_list).unwrap_or(&[]) {
            let Some(c) = t.as_compound() else { continue };
            let slot = c.get("Slot").and_then(Tag::as_i64).unwrap_or(-1);
            if let Some(dst) = slots.get_mut(slot.max(0) as usize).filter(|_| slot >= 0) {
                *dst = crate::stack_nbt::from_nbt(c, |n| self.item_id(n));
            }
        }
        slots
    }

    fn transport_container_slots(&self, w: &WorldView<'_>, pos: [i32; 3]) -> Vec<Slot> {
        self.transport_container_positions(w, pos)
            .into_iter()
            .flat_map(|part| self.transport_container_items(w, part))
            .collect()
    }

    fn transport_try_create_target(
        &self,
        w: &WorldView<'_>,
        pos: [i32; 3],
    ) -> Option<mb::TransportTarget> {
        let state = w.block(pos)?;
        let be = w.block_entity_at(pos)?;
        if container_entity(self.state_name(state)) != Some(be.id.as_str()) {
            return None;
        }
        if let Some(c) = self.survival.chests.get(&state).copied()
            && c.kind != CHEST_SINGLE
        {
            let partner = self.transport_chest_partner(w, pos)?;
            let other_be = w.block_entity_at(partner.0)?;
            let other_state = w.block(partner.0)?;
            if container_entity(self.state_name(other_state)) != Some(other_be.id.as_str()) {
                return None;
            }
        }
        Some(mb::TransportTarget { pos, state })
    }

    fn transport_is_wanted_block(&self, m: &Mob, state: u32) -> bool {
        let name = self.state_name(state);
        if m.item(0).is_none() {
            is_copper_chest(name)
        } else {
            matches!(name, "minecraft:chest" | "minecraft:trapped_chest")
        }
    }

    fn transport_target_has_not_changed(
        &self,
        w: &WorldView<'_>,
        target: &mb::TransportTarget,
    ) -> bool {
        let Some(be) = w.block_entity_at(target.pos) else {
            return false;
        };
        container_entity(self.state_name(target.state)) == Some(be.id.as_str())
    }

    fn transport_is_container_locked(
        &self,
        w: &WorldView<'_>,
        target: &mb::TransportTarget,
    ) -> bool {
        w.block_entity_at(target.pos)
            .and_then(|be| be.nbt.get("lock"))
            .and_then(Tag::as_compound)
            .is_some()
    }

    fn transport_is_target_blocked(
        &self,
        w: &WorldView<'_>,
        target: &mb::TransportTarget,
        sitting_cats: &[([f64; 3], f64, f64)],
    ) -> bool {
        let above = [target.pos[0], target.pos[1] + 1, target.pos[2]];
        if w.block(above)
            .is_some_and(|s| mb::full_block(self.shape_at(Some(s), above)))
        {
            return true;
        }
        Self::transport_cat_blocks(target.pos, sitting_cats)
    }

    fn transport_connected_targets(
        &self,
        w: &WorldView<'_>,
        target: &mb::TransportTarget,
    ) -> Vec<mb::TransportTarget> {
        let mut out = vec![*target];
        if let Some(c) = self.survival.chests.get(&target.state).copied()
            && c.kind != CHEST_SINGLE
            && let Some(other) =
                self.transport_try_create_target(w, offset(target.pos, c.connected()))
        {
            out.push(other);
        }
        out
    }

    fn transport_is_position_already_visited(
        &self,
        w: &WorldView<'_>,
        target: &mb::TransportTarget,
        visited: &[[i32; 3]],
        unreachable: &[[i32; 3]],
    ) -> bool {
        self.transport_connected_targets(w, target)
            .iter()
            .any(|t| visited.contains(&t.pos) || unreachable.contains(&t.pos))
    }

    fn transport_get_target(&self, m: &Mob, w: &WorldView<'_>) -> Option<mb::TransportTarget> {
        let horizontal = if m.passenger {
            1
        } else {
            TRANSPORT_SEARCH_HORIZONTAL
        };
        let vertical = if m.passenger {
            1
        } else {
            TRANSPORT_SEARCH_VERTICAL
        };
        let base = [
            m.pos[0].floor() as i32,
            m.pos[1].floor() as i32,
            m.pos[2].floor() as i32,
        ];
        let lo = [
            f64::from(base[0] - horizontal),
            f64::from(base[1] - vertical),
            f64::from(base[2] - horizontal),
        ];
        let hi = [
            f64::from(base[0] + 1 + horizontal),
            f64::from(base[1] + 1 + vertical),
            f64::from(base[2] + 1 + horizontal),
        ];
        let in_area = |p: [i32; 3]| {
            let x = f64::from(p[0]);
            let y = f64::from(p[1]);
            let z = f64::from(p[2]);
            x >= lo[0] && x < hi[0] && y >= lo[1] && y < hi[1] && z >= lo[2] && z < hi[2]
        };
        let tick = m.tick_count;
        let visited = Self::transport_live_memory(&m.transport_visited, tick);
        let unreachable = Self::transport_live_memory(&m.transport_unreachable, tick);
        let chunk_x = base[0] >> 4;
        let chunk_z = base[2] >> 4;
        let radius = horizontal.div_euclid(16) + 1;
        let mut best: Option<(mb::TransportTarget, f64)> = None;
        for dx in -radius..=radius {
            for dz in -radius..=radius {
                w.for_each_block_entity_in_chunk(chunk_x + dx, chunk_z + dz, |pos, be| {
                    if be.id != "minecraft:chest" && be.id != "minecraft:trapped_chest" {
                        return;
                    }
                    let d = (f64::from(pos[0]) + 0.5 - m.pos[0]).powi(2)
                        + (f64::from(pos[1]) + 0.5 - m.pos[1]).powi(2)
                        + (f64::from(pos[2]) + 0.5 - m.pos[2]).powi(2);
                    if best.as_ref().is_some_and(|(_, bd)| d >= *bd) || !in_area(pos) {
                        return;
                    }
                    let Some(target) = self.transport_try_create_target(w, pos) else {
                        return;
                    };
                    if !self.transport_is_wanted_block(m, target.state)
                        || self.transport_is_position_already_visited(
                            w,
                            &target,
                            &visited,
                            &unreachable,
                        )
                        || self.transport_is_container_locked(w, &target)
                    {
                        return;
                    }
                    best = Some((target, d));
                });
            }
        }
        best.map(|(t, _)| t)
    }

    fn transport_update_invalid_target(
        &self,
        m: &mut Mob,
        w: &WorldView<'_>,
        world: &mb::World<'_, '_, '_>,
        difficulty: u8,
        sitting_cats: &[([f64; 3], f64, f64)],
    ) -> bool {
        if self.transport_has_valid_target(m, w, world, difficulty, sitting_cats) {
            return false;
        }
        self.transport_stop_targeting_current_target(m);
        if let Some(target) = self.transport_get_target(m, w) {
            m.transport_target = Some(target);
            self.transport_on_start_travelling(m);
            self.transport_set_visited_block_pos(m, target.pos);
            true
        } else {
            self.transport_enter_cooldown(m);
            true
        }
    }

    fn transport_has_valid_target(
        &self,
        m: &mut Mob,
        w: &WorldView<'_>,
        world: &mb::World<'_, '_, '_>,
        difficulty: u8,
        sitting_cats: &[([f64; 3], f64, f64)],
    ) -> bool {
        let Some(target) = m.transport_target else {
            return false;
        };
        let valid = self.transport_is_wanted_block(m, target.state)
            && self.transport_target_has_not_changed(w, &target);
        if !valid {
            return false;
        }
        if self.transport_is_target_blocked(w, &target, sitting_cats) {
            return false;
        }
        if m.transport_state != mb::TRANSPORT_TRAVELLING {
            return true;
        }
        if self.transport_has_valid_travelling_path(m, w, world, difficulty, &target) {
            return true;
        }
        self.transport_mark_visited_unreachable(m, target.pos);
        false
    }

    fn transport_position_to_reach(m: &Mob, path: Option<&mb::path::Path>) -> [f64; 3] {
        let base = path.and_then(|p| p.end()).map_or(m.pos, |e| {
            [
                f64::from(e[0]) + 0.5,
                f64::from(e[1]),
                f64::from(e[2]) + 0.5,
            ]
        });
        [base[0], base[1] + m.size().1 / 2.0, base[2]]
    }

    fn transport_interaction_range(m: &Mob) -> f64 {
        if m.nav.path.as_ref().is_some_and(|p| p.is_done()) {
            TRANSPORT_INTERACT_PATH_DISTANCE
        } else {
            TRANSPORT_INTERACT_DISTANCE
        }
    }

    fn transport_has_valid_travelling_path(
        &self,
        m: &mut Mob,
        w: &WorldView<'_>,
        world: &mb::World<'_, '_, '_>,
        difficulty: u8,
        target: &mb::TransportTarget,
    ) -> bool {
        let path = if m.nav.path.is_some() {
            m.nav.path.clone()
        } else {
            let in_water = (world.water)([
                m.pos[0].floor() as i32,
                (m.pos[1] + 0.1).floor() as i32,
                m.pos[2].floor() as i32,
            ]);
            let follow = m.species.follow_range();
            let walk = mb::walker(m, world, difficulty, in_water);
            m.nav.create_path(world, &walk, target.pos, 0, follow)
        };
        let reach = Self::transport_position_to_reach(m, path.as_ref());
        let within = self.transport_is_within_target_distance(
            Self::transport_interaction_range(m),
            target,
            m,
            reach,
        );
        (path.is_none() && !within)
            || (within && self.transport_can_see_any_target_side(target, w, reach))
    }

    fn transport_shape_bounds(boxes: &[[f64; 6]]) -> [f64; 6] {
        if boxes.is_empty() {
            return [0.0; 6];
        }
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for b in boxes {
            for i in 0..3 {
                lo[i] = lo[i].min(b[i]);
                hi[i] = hi[i].max(b[i + 3]);
            }
        }
        [lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]]
    }

    fn transport_is_within_target_distance(
        &self,
        d: f64,
        target: &mb::TransportTarget,
        m: &Mob,
        center: [f64; 3],
    ) -> bool {
        let (width, height) = m.size();
        let mob_lo = [
            center[0] - width / 2.0,
            center[1] - height / 2.0,
            center[2] - width / 2.0,
        ];
        let mob_hi = [
            center[0] + width / 2.0,
            center[1] + height / 2.0,
            center[2] + width / 2.0,
        ];
        let bounds = Self::transport_shape_bounds(self.shape_at(Some(target.state), target.pos));
        let tx = f64::from(target.pos[0]);
        let ty = f64::from(target.pos[1]);
        let tz = f64::from(target.pos[2]);
        let tgt_lo = [bounds[0] - d + tx, bounds[1] - 0.5 + ty, bounds[2] - d + tz];
        let tgt_hi = [bounds[3] + d + tx, bounds[4] + 0.5 + ty, bounds[5] + d + tz];
        mob_lo[0] < tgt_hi[0]
            && mob_hi[0] > tgt_lo[0]
            && mob_lo[1] < tgt_hi[1]
            && mob_hi[1] > tgt_lo[1]
            && mob_lo[2] < tgt_hi[2]
            && mob_hi[2] > tgt_lo[2]
    }

    fn transport_ray_box(from: [f64; 3], dir: [f64; 3], min: [f64; 3], max: [f64; 3]) -> bool {
        let mut tmin = 0.0f64;
        let mut tmax = 1.0f64;
        for axis in 0..3 {
            if dir[axis].abs() < 1e-12 {
                if from[axis] < min[axis] || from[axis] > max[axis] {
                    return false;
                }
            } else {
                let inv = 1.0 / dir[axis];
                let mut t1 = (min[axis] - from[axis]) * inv;
                let mut t2 = (max[axis] - from[axis]) * inv;
                if t1 > t2 {
                    std::mem::swap(&mut t1, &mut t2);
                }
                tmin = tmin.max(t1);
                tmax = tmax.min(t2);
                if tmin > tmax + 1e-9 {
                    return false;
                }
            }
        }
        tmax >= -1e-9 && tmin <= 1.0 + 1e-9
    }

    fn transport_can_see_any_target_side(
        &self,
        target: &mb::TransportTarget,
        w: &WorldView<'_>,
        from: [f64; 3],
    ) -> bool {
        const DIRS: [[i32; 3]; 6] = [
            [0, -1, 0],
            [0, 1, 0],
            [0, 0, -1],
            [0, 0, 1],
            [-1, 0, 0],
            [1, 0, 0],
        ];
        let center = [
            f64::from(target.pos[0]) + 0.5,
            f64::from(target.pos[1]) + 0.5,
            f64::from(target.pos[2]) + 0.5,
        ];
        for d in DIRS {
            let to = [
                center[0] + 0.5 * f64::from(d[0]),
                center[1] + 0.5 * f64::from(d[1]),
                center[2] + 0.5 * f64::from(d[2]),
            ];
            if self.transport_clip(w, from, to) == Some(target.pos) {
                return true;
            }
        }
        false
    }

    fn transport_clip(&self, w: &WorldView<'_>, from: [f64; 3], to: [f64; 3]) -> Option<[i32; 3]> {
        let dir = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
        if dir.iter().all(|v| v.abs() < 1e-12) {
            return None;
        }
        let hit = |cell: [i32; 3]| {
            self.shape_at(w.block(cell), cell).iter().any(|b| {
                let min = [
                    f64::from(cell[0]) + b[0],
                    f64::from(cell[1]) + b[1],
                    f64::from(cell[2]) + b[2],
                ];
                let max = [
                    f64::from(cell[0]) + b[3],
                    f64::from(cell[1]) + b[4],
                    f64::from(cell[2]) + b[5],
                ];
                Self::transport_ray_box(from, dir, min, max)
            })
        };
        crate::fluids::trace(from, dir, 1.0 + 1e-9, hit).map(|(p, _)| p)
    }

    fn transport_is_another_mob_interacting_with_target(
        &self,
        w: &WorldView<'_>,
        target: &mb::TransportTarget,
        viewed_chests: &FastSet<[i32; 3]>,
    ) -> bool {
        self.transport_connected_targets(w, target).iter().any(|t| {
            w.block_entity_at(t.pos).is_some_and(|be| {
                matches!(
                    be.id.as_str(),
                    "minecraft:chest" | "minecraft:trapped_chest"
                ) && viewed_chests.contains(&t.pos)
            })
        })
    }

    fn transport_center_pos(m: &Mob) -> [f64; 3] {
        [m.pos[0], m.pos[1] + m.size().1 / 2.0, m.pos[2]]
    }

    fn transport_stop_in_place(m: &mut Mob) {
        m.nav.stop();
        m.xxa = 0.0;
        m.yya = 0.0;
        m.set_speed(0.0);
        m.vel[0] = 0.0;
        m.vel[2] = 0.0;
    }

    fn transport_walk_towards_target(
        &self,
        m: &mut Mob,
        world: &mb::World<'_, '_, '_>,
        senses: &mut mb::Senses<'_>,
    ) {
        let Some(target) = m.transport_target else {
            return;
        };
        let center = [
            f64::from(target.pos[0]) + 0.5,
            f64::from(target.pos[1]) + 0.5,
            f64::from(target.pos[2]) + 0.5,
        ];
        {
            let mut ctx = mb::goals::Ctx {
                w: world,
                s: senses,
            };
            mb::goals::move_to(m, &mut ctx, center, 0, 1.0);
        }
        m.look_ctl.look(center);
    }

    fn transport_on_queuing_for_target(
        &self,
        m: &mut Mob,
        w: &WorldView<'_>,
        world: &mb::World<'_, '_, '_>,
        senses: &mut mb::Senses<'_>,
        viewed_chests: &FastSet<[i32; 3]>,
    ) {
        let Some(target) = m.transport_target else {
            return;
        };
        if !self.transport_is_another_mob_interacting_with_target(w, &target, viewed_chests) {
            m.transport_state = mb::TRANSPORT_TRAVELLING;
            self.transport_walk_towards_target(m, world, senses);
        }
    }

    fn transport_on_travel_to_target(
        &self,
        m: &mut Mob,
        w: &WorldView<'_>,
        world: &mb::World<'_, '_, '_>,
        senses: &mut mb::Senses<'_>,
        viewed_chests: &FastSet<[i32; 3]>,
    ) {
        let Some(target) = m.transport_target else {
            return;
        };
        let center = Self::transport_center_pos(m);
        if self.transport_is_within_target_distance(TRANSPORT_QUEUING_DISTANCE, &target, m, center)
            && self.transport_is_another_mob_interacting_with_target(w, &target, viewed_chests)
        {
            Self::transport_stop_in_place(m);
            m.transport_state = mb::TRANSPORT_QUEUING;
        } else if self.transport_is_within_target_distance(
            Self::transport_interaction_range(m),
            &target,
            m,
            center,
        ) {
            self.transport_start_on_reached_target_interaction(m, w, &target);
        } else {
            self.transport_walk_towards_target(m, world, senses);
        }
    }

    fn transport_interaction_for(hand: Option<Stack>, slots: &[Slot]) -> u8 {
        if hand.is_none() {
            if slots.iter().any(Option::is_some) {
                mb::TRANSPORT_INTERACT_PICKUP_ITEM
            } else {
                mb::TRANSPORT_INTERACT_PICKUP_NO_ITEM
            }
        } else if slots.iter().all(Option::is_none)
            || slots
                .iter()
                .flatten()
                .any(|s| hand.is_some_and(|h| s.item == h.item))
        {
            mb::TRANSPORT_INTERACT_PLACE_ITEM
        } else {
            mb::TRANSPORT_INTERACT_PLACE_NO_ITEM
        }
    }

    fn transport_pick_first(slots: &mut [Slot]) -> Option<Stack> {
        let (index, stack) = slots
            .iter()
            .enumerate()
            .find_map(|(i, s)| s.map(|s| (i, s)))?;
        let n = stack.count.min(TRANSPORT_MAX_STACK);
        let rest = stack.count - n;
        slots[index] = (rest > 0).then_some(Stack {
            count: rest,
            ..stack
        });
        Some(Stack { count: n, ..stack })
    }

    fn transport_put_hand_in_slots(
        slots: &mut [Slot],
        hand: Stack,
        max_stack: impl Fn(i32) -> i32,
    ) -> Option<Stack> {
        let mut hand = hand;
        for slot in slots.iter_mut() {
            if slot.is_none() {
                *slot = Some(hand);
                return None;
            }
            if let Some(existing) = slot.as_mut()
                && existing.same_kind(&hand)
            {
                let max = max_stack(existing.item);
                if existing.count < max {
                    let space = max - existing.count;
                    let take = space.min(hand.count);
                    existing.count += take;
                    hand.count -= take;
                    if hand.count <= 0 {
                        return None;
                    }
                }
            }
        }
        Some(hand)
    }

    fn transport_cat_blocks(pos: [i32; 3], sitting_cats: &[([f64; 3], f64, f64)]) -> bool {
        let lo = [
            f64::from(pos[0]),
            f64::from(pos[1]) + 1.0,
            f64::from(pos[2]),
        ];
        let hi = [lo[0] + 1.0, lo[1] + 1.0, lo[2] + 1.0];
        sitting_cats.iter().any(|&(cat, width, height)| {
            let clo = [cat[0] - width / 2.0, cat[1], cat[2] - width / 2.0];
            let chi = [cat[0] + width / 2.0, cat[1] + height, cat[2] + width / 2.0];
            clo[0] < hi[0]
                && chi[0] > lo[0]
                && clo[1] < hi[1]
                && chi[1] > lo[1]
                && clo[2] < hi[2]
                && chi[2] > lo[2]
        })
    }

    fn transport_start_on_reached_target_interaction(
        &self,
        m: &mut Mob,
        w: &WorldView<'_>,
        target: &mb::TransportTarget,
    ) {
        let slots = self.transport_container_slots(w, target.pos);
        m.transport_interaction = Self::transport_interaction_for(m.item(0), &slots);
        m.transport_state = mb::TRANSPORT_INTERACTING;
    }

    fn transport_on_reached_target(&self, m: &mut Mob, w: &WorldView<'_>) {
        let Some(target) = m.transport_target else {
            return;
        };
        let center = Self::transport_center_pos(m);
        if !self.transport_is_within_target_distance(
            TRANSPORT_CONTINUE_INTERACT_DISTANCE,
            &target,
            m,
            center,
        ) {
            self.transport_on_start_travelling(m);
            return;
        }
        m.transport_ticks += 1;
        self.transport_on_target_interaction(m, &target);
        if m.transport_ticks >= TRANSPORT_TARGET_INTERACTION_TIME {
            self.transport_do_reached_target_interaction(m, w, &target);
            self.transport_on_start_travelling(m);
        }
    }

    fn transport_on_target_interaction(&self, m: &mut Mob, target: &mb::TransportTarget) {
        let center = [
            f64::from(target.pos[0]) + 0.5,
            f64::from(target.pos[1]) + 0.5,
            f64::from(target.pos[2]) + 0.5,
        ];
        m.look_ctl.look(center);
        Self::transport_stop_in_place(m);
        if m.transport_interaction == mb::TRANSPORT_INTERACT_NONE {
            return;
        }
        let (golem_state, sound) = match m.transport_interaction {
            mb::TRANSPORT_INTERACT_PICKUP_ITEM => (
                mb::GOLEM_STATE_GETTING_ITEM,
                "minecraft:entity.copper_golem.no_item_get",
            ),
            mb::TRANSPORT_INTERACT_PICKUP_NO_ITEM => (
                mb::GOLEM_STATE_GETTING_NO_ITEM,
                "minecraft:entity.copper_golem.no_item_no_get",
            ),
            mb::TRANSPORT_INTERACT_PLACE_ITEM => (
                mb::GOLEM_STATE_DROPPING_ITEM,
                "minecraft:entity.copper_golem.item_drop",
            ),
            mb::TRANSPORT_INTERACT_PLACE_NO_ITEM => (
                mb::GOLEM_STATE_DROPPING_NO_ITEM,
                "minecraft:entity.copper_golem.item_no_drop",
            ),
            _ => return,
        };
        if m.transport_ticks == 1 {
            m.transport_ops.push(mb::TransportOp::Open {
                uuid: m.uuid,
                pos: target.pos,
            });
            m.opened_chest_pos = Some(target.pos);
            m.golem_state = golem_state;
        }
        if m.transport_ticks == 9 {
            m.transport_ops
                .push(mb::TransportOp::Sound { sound, pos: m.pos });
        }
        if m.transport_ticks == 60 {
            self.transport_clear_opened_chest(m);
        }
    }

    fn transport_do_reached_target_interaction(
        &self,
        m: &mut Mob,
        w: &WorldView<'_>,
        target: &mb::TransportTarget,
    ) {
        let slots = self.transport_container_slots(w, target.pos);
        match Self::transport_interaction_for(m.item(0), &slots) {
            mb::TRANSPORT_INTERACT_PICKUP_ITEM => {
                self.transport_pick_up_items(m, target, slots);
            }
            mb::TRANSPORT_INTERACT_PLACE_ITEM => {
                self.transport_put_down_item(m, target, slots);
            }
            _ => self.transport_stop_targeting_current_target(m),
        }
    }

    fn transport_pick_up_items(
        &self,
        m: &mut Mob,
        target: &mb::TransportTarget,
        mut slots: Vec<Slot>,
    ) {
        let Some(picked) = Self::transport_pick_first(&mut slots) else {
            return;
        };
        m.set_item(0, Some(picked));
        m.drop_chances[0] = 2.0;
        m.transport_ops.push(mb::TransportOp::Save {
            pos: target.pos,
            slots,
        });
        self.transport_clear_memories_after_matching_target_found(m);
    }

    fn transport_put_down_item(
        &self,
        m: &mut Mob,
        target: &mb::TransportTarget,
        mut slots: Vec<Slot>,
    ) {
        let Some(hand) = m.item(0) else {
            self.transport_stop_targeting_current_target(m);
            return;
        };
        let remainder =
            Self::transport_put_hand_in_slots(&mut slots, hand, |item| self.max_stack(item));
        m.set_item(0, remainder);
        m.transport_ops.push(mb::TransportOp::Save {
            pos: target.pos,
            slots,
        });
        if remainder.is_none() {
            self.transport_clear_memories_after_matching_target_found(m);
        } else {
            self.transport_stop_targeting_current_target(m);
        }
    }

    /// Применяет накопленные `TransportOp` после выхода из `with_world`.
    fn apply_copper_transport_ops(&self, ops: Vec<mb::TransportOp>) {
        for op in ops {
            match op {
                mb::TransportOp::Open { uuid, pos } => {
                    let positions = self.container_positions(pos);
                    for (part, n) in self.container_viewers(Uuid::from_u128(uuid), &positions, true)
                    {
                        self.show_container(part, n, true);
                    }
                }
                mb::TransportOp::Close { uuid, .. } => {
                    self.release_viewer(Uuid::from_u128(uuid));
                }
                mb::TransportOp::Save { pos, slots } => {
                    self.set_container_slots_for_block(pos, &slots);
                }
                mb::TransportOp::Sound { sound, pos } => {
                    self.play_sound(None, sound, crate::sounds::NEUTRAL, pos, 1.0, 1.0);
                }
            }
        }
    }
}

const TRANSPORT_TARGET_INTERACTION_TIME: i32 = 60;
const TRANSPORT_MEMORY_TIME: u32 = 6000;
const TRANSPORT_MAX_STACK: i32 = 16;
const TRANSPORT_MAX_VISITED: usize = 10;
const TRANSPORT_MAX_UNREACHABLE: usize = 50;
const TRANSPORT_IDLE_COOLDOWN: i32 = 140;
const TRANSPORT_QUEUING_DISTANCE: f64 = 3.0;
const TRANSPORT_INTERACT_DISTANCE: f64 = 0.5;
const TRANSPORT_INTERACT_PATH_DISTANCE: f64 = 1.0;
const TRANSPORT_CONTINUE_INTERACT_DISTANCE: f64 = 2.0;
const TRANSPORT_SEARCH_HORIZONTAL: i32 = 32;
const TRANSPORT_SEARCH_VERTICAL: i32 = 8;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_jockey_restores_the_rider_only_once() {
        for (mount, kind) in [
            (Species::Chicken, Species::Husk),
            (Species::Chicken, Species::Drowned),
            (Species::ZombieNautilus, Species::Drowned),
        ] {
            let mut mob = Mob::new(kind, [0.5, 47.0, 0.5], 29);
            if mount == Species::Chicken {
                assert!(!jockey_pair(mount, &mob));
                mob.age = crate::mobs::BABY_AGE;
            }
            assert!(jockey_pair(mount, &mob));
            let mut tag = mob_to_nbt(&mob, &HashMap::new(), &[]);
            tag.insert("Tags".into(), Tag::List(vec![Tag::String("rider".into())]));
            let nbt = Compound::from([("Passengers".into(), Tag::List(vec![Tag::Compound(tag)]))]);
            let decode = |tag: &Compound| mob_from_nbt(tag, &HashMap::new(), &HashMap::new());
            let mut seen = std::collections::HashSet::new();
            assert!(saved_jockeys(Species::Cow, &nbt, decode, |id| seen.insert(id)).is_empty());
            let rider = saved_jockeys(mount, &nbt, decode, |id| seen.insert(id))
                .pop()
                .unwrap();
            assert_eq!(rider.mob.uuid, mob.uuid);
            assert_eq!(rider.mob.species, kind);
            assert_eq!(rider.mob.is_baby(), mob.is_baby());
            assert!(rider.tags.iter().any(|t| t == "rider"));
            let vehicle = MobEntry::new(Mob::new(mount, mob.pos, 30));
            let mount_uuid = vehicle.mob.uuid;
            seen.clear();
            register_queued_mobs(&mut seen, &[(vehicle, vec![rider])]);
            assert!(seen.contains(&mount_uuid));
            assert!(saved_jockeys(mount, &nbt, decode, |id| seen.insert(id)).is_empty());
        }
    }

    #[test]
    fn camel_husk_attempt_marks_only_clear_space() {
        let mut tried = false;
        let mut rolled = false;
        assert!(!camel_husk_attempt(
            &mut tried,
            || false,
            || {
                rolled = true;
                0.0
            }
        ));
        assert!(!tried && !rolled);
        assert!(!camel_husk_attempt(
            &mut tried,
            || true,
            || {
                rolled = true;
                0.5
            }
        ));
        assert!(tried && rolled);
        assert!(!camel_husk_attempt(
            &mut tried,
            || panic!("clear"),
            || panic!("roll")
        ));
    }

    #[test]
    fn camel_husk_saved_jockeys_keep_two_valid_in_order() {
        let mob = |species, yaw| Mob::new(species, [0.5, 47.0, 0.5], yaw);
        let drowned = mob(Species::Drowned, 1);
        let front = mob(Species::Husk, 2);
        let rear = mob(Species::Parched, 3);
        let spare = mob(Species::Husk, 4);
        let tag = |m: &Mob| Tag::Compound(mob_to_nbt(m, &HashMap::new(), &[]));
        let nbt = Compound::from([(
            "Passengers".into(),
            Tag::List(vec![
                tag(&drowned),
                tag(&front),
                tag(&rear),
                tag(&front),
                tag(&spare),
            ]),
        )]);
        let decode = |tag: &Compound| mob_from_nbt(tag, &HashMap::new(), &HashMap::new());
        let mut seen = std::collections::HashSet::new();
        let riders = saved_jockeys(Species::CamelHusk, &nbt, decode, |id| seen.insert(id));
        assert_eq!(riders.len(), 2);
        assert_eq!(riders[0].mob.species, Species::Husk);
        assert_eq!(riders[1].mob.species, Species::Parched);
        assert_eq!(riders[0].mob.uuid, front.uuid);
        assert_eq!(riders[1].mob.uuid, rear.uuid);
    }

    #[test]
    fn camel_husk_reseat_puts_players_before_mobs() {
        let mut mobs = FastMap::default();
        let mut mount = MobEntry::new(Mob::new(Species::CamelHusk, [0.5, 64.0, 0.5], 1));
        mount.rider = Some((Uuid::from_u128(90), 42));
        mobs.insert(7, mount);
        for (id, species, seat) in [(3, Species::Husk, 1), (5, Species::Parched, 0)] {
            let mut e = MobEntry::new(Mob::new(species, [0.5, 64.0, 0.5], 2));
            e.set_vehicle(Some(7));
            e.vehicle_seat = seat;
            mobs.insert(id, e);
        }
        assert_eq!(reseat(&mut mobs, 7), vec![42, 5, 3]);
        assert_eq!(mobs[&5].vehicle_seat, 1);
        assert_eq!(mobs[&3].vehicle_seat, 2);
        mobs.get_mut(&7).unwrap().rider = None;
        assert_eq!(reseat(&mut mobs, 7), vec![5, 3]);
        assert_eq!(mobs[&5].vehicle_seat, 0);
        assert_eq!(mobs[&3].vehicle_seat, 1);
    }

    #[test]
    fn camel_husk_player_seat_respects_two_passengers() {
        let mut mount = MobEntry::new(Mob::new(Species::CamelHusk, [0.5, 64.0, 0.5], 1));
        let empty = FastMap::default();
        assert_eq!(mount.player_seat(&empty, 7), Some(0));
        mount.rider = Some((Uuid::from_u128(1), 10));
        assert_eq!(mount.player_seat(&empty, 7), Some(1));
        let mut one_mob = FastMap::default();
        let mut rider = MobEntry::new(Mob::new(Species::Husk, [0.5, 64.0, 0.5], 2));
        rider.set_vehicle(Some(7));
        one_mob.insert(3, rider);
        assert_eq!(mount.player_seat(&one_mob, 7), None);
        mount.rider = None;
        assert_eq!(mount.player_seat(&one_mob, 7), Some(0));
        mount.rider = Some((Uuid::from_u128(1), 10));
        mount.rear_rider = Some((Uuid::from_u128(2), 11));
        assert_eq!(mount.player_seat(&one_mob, 7), None);
    }

    #[test]
    fn camel_husk_nbt_keeps_last_pose_and_resets_age() {
        let mut m = Mob::new(Species::CamelHusk, [0.5, 47.0, 0.5], 3);
        m.age = crate::mobs::BABY_AGE;
        m.love = 600;
        m.camel_last_pose_tick = -12345;
        let nbt = mob_to_nbt(&m, &HashMap::new(), &[]);
        assert_eq!(nbt.get("LastPoseTick"), Some(&Tag::Long(-12345)));
        let back = mob_from_nbt(&nbt, &HashMap::new(), &HashMap::new()).unwrap();
        assert_eq!(back.camel_last_pose_tick, -12345);
        assert_eq!(back.age, 0);
        assert_eq!(back.love, 0);
        assert!(!back.is_baby());
        assert_eq!(
            MobMeta::of(&m).fields(Species::CamelHusk, Some(MobMeta::default())),
            vec![(20, play::Meta::VarLong(-12345))]
        );
    }

    #[test]
    fn drowned_nautilus_roll_order_and_guaranteed_shell() {
        let items = HashMap::from([
            ("minecraft:trident".to_string(), 1),
            ("minecraft:nautilus_shell".to_string(), 2),
        ]);
        let item = |name: &str| items.get(name).copied();
        let mut m = Mob::new(Species::Drowned, [0.5, 45.0, 0.5], 3);
        m.set_item(0, Some(Stack::new(1, 1)));
        let mut rolls = [0.02999, 0.49999].into_iter();
        assert!(finalize_drowned(
            &mut m,
            Some("NATURAL"),
            item,
            || rolls.next().unwrap(),
            || false
        ));
        assert_eq!(m.item(1).unwrap().item, 2);
        assert_eq!(m.drop_chance(1), 2.0);
        let names = [
            "minecraft:air".into(),
            "minecraft:trident".into(),
            "minecraft:nautilus_shell".into(),
        ];
        let tag = mob_to_nbt(&m, &HashMap::new(), &names);
        let mut restored = mob_from_nbt(&tag, &HashMap::new(), &items).unwrap();
        assert_eq!(restored.drop_chance(1), 2.0);
        assert_eq!(restored.item(1).unwrap().item, 2);
        restored.set_item(1, Some(Stack::new(1, 1)));
        let mut rolls = [0.4].into_iter();
        assert!(finalize_drowned(
            &mut restored,
            Some("STRUCTURE"),
            item,
            || rolls.next().unwrap(),
            || false
        ));
        assert_eq!(restored.item(1).unwrap().item, 1);
        for reason in [
            "COMMAND",
            "SPAWNER",
            "JOCKEY",
            "CONVERSION",
            "REINFORCEMENT",
        ] {
            assert!(!finalize_drowned(
                &mut restored,
                Some(reason),
                item,
                || panic!(),
                || panic!()
            ));
        }
        assert!(!finalize_drowned(
            &mut m,
            Some("NATURAL"),
            item,
            || 0.5,
            || panic!()
        ));
        assert!(!finalize_drowned(
            &mut m,
            Some("NATURAL"),
            item,
            || 0.0,
            || true
        ));
        m.age = mb::BABY_AGE;
        assert!(!finalize_drowned(
            &mut m,
            Some("NATURAL"),
            item,
            || 0.0,
            || panic!()
        ));
        m.set_item(0, None);
        m.set_item(1, None);
        assert!(!finalize_drowned(
            &mut m,
            Some("CONVERSION"),
            item,
            || panic!(),
            || panic!()
        ));
        assert!(!finalize_drowned(
            &mut m,
            Some("COMMAND"),
            item,
            || 0.03,
            || panic!()
        ));
        assert!(m.item(1).is_none());
        assert!(!finalize_drowned(
            &mut m,
            Some("COMMAND"),
            item,
            || 0.0,
            || panic!()
        ));
        assert_eq!(m.item(1).unwrap().item, 2);
    }

    #[test]
    fn nautilus_spawn_depth_and_river_exception() {
        assert!(!nautilus_spawn_height(37, 63));
        assert!(nautilus_spawn_height(38, 63));
        assert!(nautilus_spawn_height(58, 63));
        assert!(!nautilus_spawn_height(59, 63));
        assert!(drowned_spawn_roll(57, 63, false, |n| {
            assert_eq!(n, 40);
            0
        }));
        assert!(!drowned_spawn_roll(58, 63, false, |_| 0));
        assert!(drowned_spawn_roll(61, 63, true, |n| {
            assert_eq!(n, 15);
            0
        }));
        assert!(!drowned_spawn_roll(61, 63, true, |_| 1));
    }

    #[test]
    fn nautilus_variant_age_air_and_armor() {
        let mut m = Mob::new(Species::ZombieNautilus, [0.5, 51.0, 0.5], 2);
        m.persistent = true;
        m.age = -1200;
        let before = MobMeta::of(&m);
        read_nautilus(
            &mut m,
            &Compound::from([("variant".into(), Tag::String("minecraft:warm".into()))]),
        );
        assert!(!m.is_baby());
        assert_eq!(
            MobMeta::of(&m).fields(m.species, Some(before)),
            vec![(21, play::Meta::ZombieNautilusVariant(1))]
        );
        let tag = mob_to_nbt(&m, &HashMap::new(), &[]);
        assert_eq!(tag["variant"], Tag::String("minecraft:warm".into()));
        let mut back = mob_from_nbt(&tag, &HashMap::new(), &HashMap::new()).unwrap();
        assert!(back.nautilus_warm && back.persistent);
        back.body_armor = Some(Stack::new(1, 1));
        assert_eq!(wear_sun_helmet(&mut back, 1, 1), Some(true));
        assert!(back.body_armor.is_none());
        let mut n = Mob::new(Species::Nautilus, m.pos, 4);
        for _ in 0..319 {
            assert!(!nautilus_dry_out(&mut n, false));
        }
        let tag = mob_to_nbt(&n, &HashMap::new(), &[]);
        let mut n = mob_from_nbt(&tag, &HashMap::new(), &HashMap::new()).unwrap();
        assert!(nautilus_dry_out(&mut n, false));
        assert!(!nautilus_dry_out(&mut n, true));
        assert_eq!(n.nautilus_air, 300);
    }

    #[test]
    fn warden_anger_nbt_and_meta_match_vanilla() {
        let mut m = Mob::new(Species::Warden, [0.5, 64.0, 0.5], 1);
        m.warden_increase_anger(0x1234, 35);
        m.warden_increase_anger(0x5678, 105);
        let mut c = Compound::new();
        c.insert("anger".into(), warden_anger_to_nbt(&m));
        assert_eq!(warden_anger_from_nbt(&c), m.warden_anger);

        assert!(
            MobMeta::of(&m)
                .fields(Species::Warden, Some(MobMeta::default()))
                .is_empty()
        );
        m.warden_client_anger = 35;
        assert!(
            MobMeta::of(&m)
                .fields(Species::Warden, Some(MobMeta::default()))
                .contains(&(16, play::Meta::Int(35)))
        );
        m.pose = crate::mobs::POSE_ROARING;
        let fields = MobMeta::of(&m).fields(Species::Warden, Some(MobMeta::default()));
        assert!(fields.contains(&(6, play::Meta::Pose(crate::mobs::POSE_ROARING))));
    }

    #[test]
    fn zombie_pickup_slots_and_comparison() {
        assert_eq!(pickup_slot(Some("head"), 0.0), Some(5));
        assert_eq!(pickup_slot(Some("chest"), 0.0), Some(4));
        assert_eq!(pickup_slot(Some("legs"), 0.0), Some(3));
        assert_eq!(pickup_slot(Some("feet"), 0.0), Some(2));
        assert_eq!(pickup_slot(Some("offhand"), 0.0), Some(1));
        assert_eq!(pickup_slot(Some("mainhand"), 0.0), Some(0));
        assert_eq!(pickup_slot(None, 4.0), Some(0));
        assert_eq!(pickup_slot(None, 1.0), None);
        assert!(!pickup_better(0, (4.0, 0.0, 0.0), Some((5.0, 0.0, 0.0))));
        assert!(pickup_better(0, (6.0, 0.0, 0.0), Some((5.0, 0.0, 0.0))));
        assert!(pickup_better(5, (0.0, 2.0, 0.0), Some((0.0, 1.0, 0.0))));
        assert!(!pickup_better(5, (0.0, 1.0, 0.0), Some((0.0, 2.0, 0.0))));
    }

    #[test]
    fn zombie_prey_includes_golems_and_baby_turtles_on_land() {
        assert!(zombie_prey_target(Species::IronGolem));
        assert!(!zombie_prey_target(Species::Cow));
        assert!(!zombie_prey_target(Species::Zombie));

        let mut turtle = crate::mobs::Mob::new(Species::Turtle, [0.5, 64.0, 0.5], 1);
        assert!(!turtle_baby_on_land(&turtle), "adults are ignored");
        turtle.age = crate::mobs::BABY_AGE;
        assert!(turtle_baby_on_land(&turtle));
        turtle.in_water = true;
        assert!(
            !turtle_baby_on_land(&turtle),
            "turtles in water are ignored"
        );
        let cow = crate::mobs::Mob::new(Species::Cow, [0.5, 64.0, 0.5], 1);
        assert!(!turtle_baby_on_land(&cow));
    }

    #[test]
    fn spider_effects_follow_next_int_five() {
        assert_eq!(spider_effect(0), "minecraft:speed");
        assert_eq!(spider_effect(1), "minecraft:speed");
        assert_eq!(spider_effect(2), "minecraft:strength");
        assert_eq!(spider_effect(3), "minecraft:regeneration");
        assert_eq!(spider_effect(4), "minecraft:invisibility");
    }

    #[test]
    fn zombie_reinforcement_offsets_and_chance() {
        assert_eq!(reinforcement_offset(0, 0), -7);
        assert_eq!(reinforcement_offset(0, 1), 0);
        assert_eq!(reinforcement_offset(0, 2), 7);
        assert_eq!(reinforcement_offset(33, 2), 40);
        assert!((reinforcement_chance_after_spawn(0.07) - 0.02).abs() < 1e-9);
        assert_eq!(reinforcement_chance_after_spawn(0.0), 0.0);
    }

    #[test]
    fn spider_jockey_rolls_one_in_a_hundred() {
        assert!(spider_jockey(0));
        assert!(spider_jockey(100));
        assert!(!spider_jockey(1));
        assert!(!spider_jockey(99));
    }

    #[test]
    fn sun_helmet_wears_and_breaks() {
        let mut m = Mob::new(Species::Zombie, [0.5, 64.0, 0.5], 1);
        assert_eq!(wear_sun_helmet(&mut m, 1, 10), None);
        m.equipment[5] = Some(Stack::new(1, 1));
        assert_eq!(wear_sun_helmet(&mut m, 0, 10), None);
        assert_eq!(wear_sun_helmet(&mut m, 1, 2), Some(false));
        assert_eq!(m.equipment[5].unwrap().damage, 1);
        assert_eq!(wear_sun_helmet(&mut m, 1, 2), Some(true));
        assert!(m.equipment[5].is_none());
    }

    #[test]
    fn zombie_drowned_conversion_metadata_is_synced() {
        let mut m = Mob::new(Species::Zombie, [0.5, 64.0, 0.5], 1);
        let idle = MobMeta::of(&m);
        assert!(!idle.drowned_converting);
        m.husk_conversion_time = 300;
        let converting = MobMeta::of(&m);
        assert!(converting.drowned_converting);
        assert!(
            converting
                .fields(Species::Zombie, Some(idle))
                .contains(&(18, play::Meta::Bool(true)))
        );
        m.husk_conversion_time = -1;
        let done = MobMeta::of(&m);
        assert!(
            done.fields(Species::Zombie, Some(converting))
                .contains(&(18, play::Meta::Bool(false)))
        );
    }

    /// `Enderman.DATA_CARRY_STATE`: блок уходит в метаданные 16 как
    /// `OptBlockState`, при сбросе — `None`.
    #[test]
    fn enderman_carry_state_metadata_is_synced() {
        let mut m = Mob::new(Species::Enderman, [0.5, 64.0, 0.5], 1);
        let idle = MobMeta::of(&m);
        m.carried_block = Some(7);
        let carrying = MobMeta::of(&m);
        assert_eq!(carrying.carried_block, Some(7));
        assert!(
            carrying
                .fields(Species::Enderman, Some(idle))
                .contains(&(16, play::Meta::OptBlockState(Some(7))))
        );
        m.carried_block = None;
        assert!(
            MobMeta::of(&m)
                .fields(Species::Enderman, Some(carrying))
                .contains(&(16, play::Meta::OptBlockState(None)))
        );
    }

    /// `Enderman.addAdditionalSaveData`: `carriedBlockState` переживает
    /// сохранение и загрузку через палитру блоков.
    #[test]
    fn enderman_carried_block_round_trips_nbt() {
        let mut m = Mob::new(Species::Enderman, [0.5, 64.0, 0.5], 1);
        m.carried_block = Some(2);
        let names: Vec<Arc<str>> = ["minecraft:air", "minecraft:dirt", "minecraft:grass_block"]
            .into_iter()
            .map(Arc::from)
            .collect();
        let nbt = mob_to_nbt_with_blocks(&m, &std::collections::HashMap::new(), &[], &names);
        let state = nbt
            .get("carriedBlockState")
            .and_then(Tag::as_compound)
            .unwrap();
        assert_eq!(
            state.get("Name"),
            Some(&Tag::String("minecraft:grass_block".into()))
        );
        let blocks = std::collections::HashMap::from([("minecraft:grass_block".to_owned(), 2u32)]);
        let back = mob_from_nbt_with_blocks(
            &nbt,
            &std::collections::HashMap::new(),
            &std::collections::HashMap::new(),
            &blocks,
        )
        .unwrap();
        assert_eq!(back.carried_block, Some(2));
    }

    #[test]
    fn iron_golem_player_created_metadata_and_nbt() {
        let mut m = Mob::new(Species::IronGolem, [0.5, 64.0, 0.5], 1);
        let normal = MobMeta::of(&m);
        assert!(!normal.iron_golem_created);
        m.player_created = true;
        let created = MobMeta::of(&m);
        assert!(
            created
                .fields(Species::IronGolem, Some(normal))
                .contains(&(16, play::Meta::Byte(1)))
        );
        m.player_created = false;
        assert!(
            MobMeta::of(&m)
                .fields(Species::IronGolem, Some(created))
                .contains(&(16, play::Meta::Byte(0)))
        );

        m.player_created = true;
        let nbt = mob_to_nbt_with_blocks(&m, &std::collections::HashMap::new(), &[], &[]);
        assert_eq!(nbt.get("PlayerCreated"), Some(&Tag::Byte(1)));
        let back = mob_from_nbt_with_blocks(
            &nbt,
            &std::collections::HashMap::new(),
            &std::collections::HashMap::new(),
            &std::collections::HashMap::new(),
        )
        .unwrap();
        assert!(back.player_created);
    }

    #[test]
    fn ravager_nbt_ticks_roundtrip() {
        let mut m = Mob::new(Species::Ravager, [0.5, 64.0, 0.5], 1);
        m.ravager_attack_tick = 7;
        m.ravager_stun_tick = 40;
        m.ravager_roar_tick = 20;
        let nbt = mob_to_nbt_with_blocks(&m, &std::collections::HashMap::new(), &[], &[]);
        assert_eq!(nbt.get("AttackTick"), Some(&Tag::Int(7)));
        assert_eq!(nbt.get("StunTick"), Some(&Tag::Int(40)));
        assert_eq!(nbt.get("RoarTick"), Some(&Tag::Int(20)));
        let back = mob_from_nbt_with_blocks(
            &nbt,
            &std::collections::HashMap::new(),
            &std::collections::HashMap::new(),
            &std::collections::HashMap::new(),
        )
        .unwrap();
        assert_eq!(back.ravager_attack_tick, 7);
        assert_eq!(back.ravager_stun_tick, 40);
        assert_eq!(back.ravager_roar_tick, 20);
    }

    #[test]
    fn witch_using_item_metadata_is_synced() {
        let mut m = Mob::new(Species::Witch, [0.5, 64.0, 0.5], 1);
        let idle = MobMeta::of(&m);
        assert!(!idle.witch_using_item);
        m.witch_drink_time = 32;
        let drinking = MobMeta::of(&m);
        assert!(drinking.witch_using_item);
        assert!(
            drinking
                .fields(Species::Witch, Some(idle))
                .contains(&(17, play::Meta::Bool(true)))
        );
        m.witch_drink_time = 0;
        assert!(
            MobMeta::of(&m)
                .fields(Species::Witch, Some(drinking))
                .contains(&(17, play::Meta::Bool(false)))
        );
    }

    #[test]
    fn skeleton_stray_conversion_metadata_is_synced() {
        let mut m = Mob::new(Species::Skeleton, [0.5, 64.0, 0.5], 1);
        let idle = MobMeta::of(&m);
        assert!(!idle.stray_converting);
        m.husk_conversion_time = 300;
        let converting = MobMeta::of(&m);
        assert!(converting.stray_converting);
        assert!(
            converting
                .fields(Species::Skeleton, Some(idle))
                .contains(&(16, play::Meta::Bool(true)))
        );
        m.husk_conversion_time = -1;
        let done = MobMeta::of(&m);
        assert!(
            done.fields(Species::Skeleton, Some(converting))
                .contains(&(16, play::Meta::Bool(false)))
        );
    }

    #[test]
    fn sniffer_diggable_tag_contains_dirt() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/release/generated/26.3");
        if !root
            .join("data/minecraft/tags/block/sniffer_diggable_block.json")
            .exists()
        {
            return;
        }
        let tags = crate::play::load_registry_tags(&root, "block");
        let set = tags
            .get("minecraft:sniffer_diggable_block")
            .expect("sniffer tag");
        assert!(set.contains("minecraft:dirt"), "{set:?}");
    }

    #[test]
    fn statue_facing_follows_yaw() {
        assert_eq!(statue_facing(0.0), "south");
        assert_eq!(statue_facing(90.0), "west");
        assert_eq!(statue_facing(180.0), "north");
        assert_eq!(statue_facing(-90.0), "east");
        assert_eq!(statue_facing(359.0), "south");
    }

    #[test]
    fn path_reply_lists_next_reach_and_nodes() {
        let path = crate::mobs::path::Path {
            nodes: vec![
                ([1, 64, 2], crate::mobs::path::PathType::Walkable),
                ([1, 65, 2], crate::mobs::path::PathType::Walkable),
            ],
            next: 1,
            target: [1, 65, 2],
            reached: true,
            dist_to_target: 0.0,
        };
        assert_eq!(mob_path_reply(&path), "1 1 2\n1 64 2\n1 65 2\n");
    }

    #[test]
    fn axolotl_playing_dead_is_synced() {
        let mut m = crate::mobs::Mob::new(crate::mobs::Species::Axolotl, [0.5, 64.0, 0.5], 1);
        assert!(
            MobMeta::of(&m)
                .fields(m.species, Some(MobMeta::default()))
                .is_empty()
        );
        m.axolotl_play_dead = 200;
        assert_eq!(
            MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
            vec![(19, play::Meta::Bool(true))]
        );
    }

    #[test]
    fn blaze_charge_is_synced() {
        let mut m = crate::mobs::Mob::new(crate::mobs::Species::Blaze, [0.5, 64.0, 0.5], 1);
        assert!(
            MobMeta::of(&m)
                .fields(m.species, Some(MobMeta::default()))
                .is_empty()
        );
        m.blaze_charged = true;
        assert_eq!(
            MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
            vec![(16, play::Meta::Byte(1))]
        );
    }

    #[test]
    fn breeze_pose_is_synced() {
        let mut m = crate::mobs::Mob::new(crate::mobs::Species::Breeze, [0.5, 64.0, 0.5], 1);
        assert!(
            MobMeta::of(&m)
                .fields(m.species, Some(MobMeta::default()))
                .is_empty()
        );
        m.pose = crate::mobs::POSE_INHALING;
        assert_eq!(
            MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
            vec![(6, play::Meta::Pose(crate::mobs::POSE_INHALING))]
        );
        m.pose = crate::mobs::POSE_SLIDING;
        assert_eq!(
            MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
            vec![(6, play::Meta::Pose(crate::mobs::POSE_SLIDING))]
        );
    }

    #[test]
    fn polar_bear_standing_is_synced() {
        let mut m = crate::mobs::Mob::new(crate::mobs::Species::PolarBear, [0.5, 64.0, 0.5], 1);
        assert!(
            MobMeta::of(&m)
                .fields(m.species, Some(MobMeta::default()))
                .is_empty()
        );
        m.target = Some(7);
        assert_eq!(
            MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
            vec![(18, play::Meta::Bool(true))]
        );
    }

    #[test]
    fn armadillo_state_is_synced() {
        let mut m = crate::mobs::Mob::new(crate::mobs::Species::Armadillo, [0.5, 64.0, 0.5], 1);
        assert!(
            MobMeta::of(&m)
                .fields(m.species, Some(MobMeta::default()))
                .is_empty()
        );
        m.armadillo_state = crate::mobs::ARMADILLO_SCARED;
        assert_eq!(
            MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
            vec![(
                18,
                play::Meta::ArmadilloState(crate::mobs::ARMADILLO_SCARED)
            )]
        );
    }

    #[test]
    fn ocelot_trusting_is_synced() {
        let mut m = crate::mobs::Mob::new(crate::mobs::Species::Ocelot, [0.5, 64.0, 0.5], 1);
        assert!(
            MobMeta::of(&m)
                .fields(m.species, Some(MobMeta::default()))
                .is_empty()
        );
        m.ocelot_trusting = true;
        assert_eq!(
            MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
            vec![(18, play::Meta::Bool(true))]
        );
    }

    #[test]
    fn fox_variant_flags_and_trust_are_synced() {
        let mut m = crate::mobs::Mob::new(crate::mobs::Species::Fox, [0.5, 64.0, 0.5], 1);
        assert!(
            MobMeta::of(&m)
                .fields(m.species, Some(MobMeta::default()))
                .is_empty()
        );
        m.fox_variant = crate::mobs::FOX_SNOW;
        m.fox_flags = crate::mobs::FOX_SLEEPING | crate::mobs::FOX_CROUCHING;
        m.fox_trust(7);
        assert_eq!(
            MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
            vec![
                (18, play::Meta::Int(1)),
                (19, play::Meta::Byte(18)),
                (20, play::Meta::OptUuid(Some(7))),
            ]
        );
    }

    #[test]
    fn goat_screaming_and_horns_are_synced() {
        let mut m = crate::mobs::Mob::new(crate::mobs::Species::Goat, [0.5, 64.0, 0.5], 1);
        assert!(
            MobMeta::of(&m)
                .fields(m.species, Some(MobMeta::default()))
                .is_empty()
        );
        m.goat_screaming = true;
        m.goat_left_horn = false;
        assert_eq!(
            MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
            vec![(18, play::Meta::Bool(true)), (19, play::Meta::Bool(false)),]
        );
    }

    #[test]
    fn panda_genes_and_flags_are_synced() {
        let mut m = crate::mobs::Mob::new(crate::mobs::Species::Panda, [0.5, 64.0, 0.5], 1);
        assert!(
            MobMeta::of(&m)
                .fields(m.species, Some(MobMeta::default()))
                .is_empty()
        );
        m.panda_main_gene = crate::mobs::PANDA_BROWN;
        m.panda_hidden_gene = crate::mobs::PANDA_LAZY;
        m.panda_flags = crate::mobs::PANDA_SITTING | crate::mobs::PANDA_ROLLING;
        assert_eq!(
            MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
            vec![
                (21, play::Meta::Byte(crate::mobs::PANDA_BROWN)),
                (22, play::Meta::Byte(crate::mobs::PANDA_LAZY)),
                (23, play::Meta::Byte(12)),
            ]
        );
    }

    #[test]
    fn frog_variant_and_tongue_are_synced() {
        let mut m = crate::mobs::Mob::new(crate::mobs::Species::Frog, [0.5, 64.0, 0.5], 1);
        assert!(
            MobMeta::of(&m)
                .fields(m.species, Some(MobMeta::default()))
                .is_empty()
        );
        m.frog_variant = crate::mobs::FROG_WARM;
        m.frog_tongue_target = 42;
        assert_eq!(
            MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
            vec![
                (18, play::Meta::FrogVariant(crate::mobs::FROG_WARM)),
                (19, play::Meta::OptInt(Some(42))),
            ]
        );
    }

    /// `VariantUtils.selectVariantToSpawn`: холодный тег биома важнее тёплого.
    #[test]
    fn frog_variant_follows_biome_tags() {
        use crate::mobs::{FROG_COLD, FROG_TEMPERATE, FROG_WARM, frog_variant_for_biome};
        assert_eq!(frog_variant_for_biome(true, true), FROG_COLD);
        assert_eq!(frog_variant_for_biome(false, true), FROG_WARM);
        assert_eq!(frog_variant_for_biome(false, false), FROG_TEMPERATE);
    }

    #[test]
    fn sniffer_state_and_seed_tick_are_synced() {
        let mut m = crate::mobs::Mob::new(crate::mobs::Species::Sniffer, [0.5, 64.0, 0.5], 1);
        assert!(
            MobMeta::of(&m)
                .fields(m.species, Some(MobMeta::default()))
                .is_empty()
        );
        m.sniffer_state = crate::mobs::SNIFFER_DIGGING;
        m.sniffer_seed_tick = 321;
        assert_eq!(
            MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
            vec![
                (18, play::Meta::SnifferState(crate::mobs::SNIFFER_DIGGING)),
                (19, play::Meta::Int(321)),
            ]
        );
    }

    #[test]
    fn strider_suffocating_is_synced() {
        let mut m = crate::mobs::Mob::new(crate::mobs::Species::Strider, [0.5, 64.0, 0.5], 1);
        assert!(
            MobMeta::of(&m)
                .fields(m.species, Some(MobMeta::default()))
                .is_empty()
        );
        m.strider_suffocating = true;
        assert_eq!(
            MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
            vec![(19, play::Meta::Bool(true))]
        );
    }

    #[test]
    fn turtle_egg_flags_are_synced() {
        let mut m = crate::mobs::Mob::new(crate::mobs::Species::Turtle, [0.5, 64.0, 0.5], 1);
        assert!(
            MobMeta::of(&m)
                .fields(m.species, Some(MobMeta::default()))
                .is_empty()
        );
        m.turtle_has_egg = true;
        m.turtle_laying = true;
        assert_eq!(
            MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
            vec![(18, play::Meta::Bool(true)), (19, play::Meta::Bool(true)),]
        );
    }

    #[test]
    fn allay_dancing_and_duplication_are_synced() {
        let mut m = crate::mobs::Mob::new(crate::mobs::Species::Allay, [0.5, 64.0, 0.5], 1);
        assert!(
            MobMeta::of(&m)
                .fields(m.species, Some(MobMeta::default()))
                .is_empty()
        );
        m.allay_dancing = true;
        m.allay_can_duplicate = false;
        assert_eq!(
            MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
            vec![(16, play::Meta::Bool(true)), (17, play::Meta::Bool(false)),]
        );
    }

    #[test]
    fn ageable_age_locked_and_mooshroom_variant_metadata() {
        let mut cow = crate::mobs::Mob::new(crate::mobs::Species::Cow, [0.5, 64.0, 0.5], 1);
        let idle = MobMeta::of(&cow);
        cow.age_locked = true;
        assert_eq!(
            MobMeta::of(&cow).fields(crate::mobs::Species::Cow, Some(idle)),
            vec![(17, play::Meta::Bool(true))]
        );
        let mut moo = crate::mobs::Mob::new(crate::mobs::Species::Mooshroom, [0.5, 64.0, 0.5], 1);
        let idle_moo = MobMeta::of(&moo);
        moo.mooshroom_brown = true;
        let fields = MobMeta::of(&moo).fields(crate::mobs::Species::Mooshroom, Some(idle_moo));
        assert!(fields.contains(&(18, play::Meta::Int(1))));
        assert!(!fields.iter().any(|(i, _)| *i == 17));
    }

    #[test]
    fn sulfur_cube_syncs_size_fuse_and_bucket() {
        let mut m = crate::mobs::Mob::new(crate::mobs::Species::SulfurCube, [0.5, 64.0, 0.5], 1);
        let idle = MobMeta::of(&m);
        let spawn = idle.fields(m.species, Some(MobMeta::default()));
        assert!(spawn.contains(&(18, play::Meta::Int(2))));
        assert!(!spawn.iter().any(|(i, _)| *i == 19 || *i == 20));
        m.sulfur.max_fuse = 120;
        m.sulfur.from_bucket = true;
        assert_eq!(
            MobMeta::of(&m).fields(m.species, Some(idle)),
            vec![(19, play::Meta::Int(120)), (20, play::Meta::Bool(true)),]
        );
    }

    #[test]
    fn tadpole_age_locked_is_synced() {
        let mut m = crate::mobs::Mob::new(crate::mobs::Species::Tadpole, [0.5, 64.0, 0.5], 1);
        assert!(
            MobMeta::of(&m)
                .fields(m.species, Some(MobMeta::default()))
                .is_empty()
        );
        m.age_locked = true;
        assert_eq!(
            MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
            vec![(16, play::Meta::Bool(true))]
        );
    }

    #[test]
    fn camel_dash_and_pose_tick_are_synced() {
        let mut m = crate::mobs::Mob::new(crate::mobs::Species::Camel, [0.5, 64.0, 0.5], 1);
        assert!(
            MobMeta::of(&m)
                .fields(m.species, Some(MobMeta::default()))
                .is_empty()
        );
        m.camel_dash = true;
        m.camel_last_pose_tick = -1;
        assert_eq!(
            MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
            vec![(19, play::Meta::Bool(true)), (20, play::Meta::VarLong(-1)),]
        );
    }

    #[test]
    fn horse_flags_and_variant_are_synced() {
        let mut m = crate::mobs::Mob::new(crate::mobs::Species::Horse, [0.5, 64.0, 0.5], 1);
        m.horse_variant = 0;
        m.horse_markings = 0;
        m.tamed = false;
        m.horse_bred = false;
        m.horse_eating = false;
        m.horse_standing = false;
        assert!(
            MobMeta::of(&m)
                .fields(m.species, Some(MobMeta::default()))
                .is_empty()
        );
        m.tamed = true;
        m.horse_bred = true;
        m.horse_eating = true;
        m.horse_standing = true;
        m.horse_variant = 3;
        m.horse_markings = 2;
        assert_eq!(
            MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
            vec![
                (18, play::Meta::Byte(2 | 8 | 16 | 32)),
                (19, play::Meta::Int(3 | (2 << 8)))
            ]
        );
    }

    #[test]
    fn mule_flags_and_chest_are_synced() {
        let mut m = crate::mobs::Mob::new(crate::mobs::Species::Mule, [0.5, 64.0, 0.5], 1);
        m.tamed = false;
        m.horse_bred = false;
        m.horse_eating = false;
        m.horse_standing = false;
        m.chested = false;
        assert!(
            MobMeta::of(&m)
                .fields(m.species, Some(MobMeta::default()))
                .is_empty()
        );
        m.tamed = true;
        m.chested = true;
        assert_eq!(
            MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
            vec![(18, play::Meta::Byte(2)), (19, play::Meta::Bool(true))]
        );
    }

    #[test]
    fn skeleton_horse_flags_and_trap_nbt_roundtrip() {
        let mut m = crate::mobs::Mob::new(crate::mobs::Species::SkeletonHorse, [0.5, 64.0, 0.5], 1);
        m.tamed = false;
        m.horse_bred = false;
        m.horse_eating = false;
        m.horse_standing = false;
        assert!(
            MobMeta::of(&m)
                .fields(m.species, Some(MobMeta::default()))
                .is_empty()
        );
        m.tamed = true;
        assert_eq!(
            MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
            vec![(18, play::Meta::Byte(2))]
        );
        m.health = 15.0;
        m.horse_health = 15.0;
        m.horse_speed = 0.2;
        m.horse_jump = 0.8;
        m.skeleton_trap = true;
        m.skeleton_trap_time = 123;
        let nbt = mob_to_nbt(&m, &std::collections::HashMap::new(), &[]);
        assert_eq!(nbt.get("SkeletonTrap"), Some(&Tag::Byte(1)));
        assert_eq!(nbt.get("SkeletonTrapTime"), Some(&Tag::Int(123)));
        let back = mob_from_nbt(
            &nbt,
            &std::collections::HashMap::new(),
            &std::collections::HashMap::new(),
        )
        .unwrap();
        assert_eq!(back.species, Species::SkeletonHorse);
        assert!(back.tamed);
        assert!(back.skeleton_trap);
        assert_eq!(back.skeleton_trap_time, 123);
        assert_eq!(back.max_health(), 15.0);
        assert!((back.horse_jump - 0.8).abs() < 1e-9);
    }

    #[test]
    fn llama_strength_variant_and_chest_are_synced() {
        let mut m = crate::mobs::Mob::new(crate::mobs::Species::Llama, [0.5, 64.0, 0.5], 1);
        m.tamed = false;
        m.horse_bred = false;
        m.horse_eating = false;
        m.horse_standing = false;
        m.chested = false;
        m.llama_strength = 0;
        m.llama_variant = 0;
        assert!(
            MobMeta::of(&m)
                .fields(m.species, Some(MobMeta::default()))
                .is_empty()
        );
        m.tamed = true;
        m.chested = true;
        m.llama_strength = 4;
        m.llama_variant = 2;
        assert_eq!(
            MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
            vec![
                (18, play::Meta::Byte(2)),
                (19, play::Meta::Bool(true)),
                (20, play::Meta::Int(4)),
                (21, play::Meta::Int(2)),
            ]
        );
    }

    #[test]
    fn llama_nbt_keeps_strength_variant_and_chest() {
        let mut names = vec!["minecraft:air".to_owned(); 8];
        names[7] = "minecraft:stone".to_owned();
        let mut items = std::collections::HashMap::new();
        items.insert("minecraft:stone".to_owned(), 7_i32);
        let mut m = Mob::new(Species::Llama, [0.5, 64.0, 0.5], 5);
        m.horse_health = 22.5;
        m.health = 22.5;
        m.horse_speed = 0.175;
        m.horse_jump = 0.5;
        m.llama_strength = 4;
        m.llama_variant = 2;
        m.tamed = true;
        m.chested = true;
        m.chest_items[0] = Some(Stack::new(7, 3));
        let nbt = mob_to_nbt(&m, &std::collections::HashMap::new(), &names);
        assert_eq!(nbt.get("Variant"), Some(&Tag::Int(2)));
        assert_eq!(nbt.get("Strength"), Some(&Tag::Int(4)));
        assert_eq!(nbt.get("ChestedHorse"), Some(&Tag::Byte(1)));
        let back = mob_from_nbt(&nbt, &std::collections::HashMap::new(), &items).unwrap();
        assert_eq!(back.species, Species::Llama);
        assert!(back.tamed);
        assert!(back.chested);
        assert_eq!(back.llama_strength, 4);
        assert_eq!(back.llama_variant, 2);
        assert_eq!(back.chest_items[0], Some(Stack::new(7, 3)));
        assert_eq!(back.max_health(), 22.5);
        assert_eq!(back.health, 22.5);

        let mut t = Mob::new(Species::TraderLlama, [0.5, 64.0, 0.5], 6);
        t.trader_despawn_delay = 1234;
        let nbt = mob_to_nbt(&t, &std::collections::HashMap::new(), &[]);
        assert_eq!(nbt.get("DespawnDelay"), Some(&Tag::Int(1234)));
        let back = mob_from_nbt(
            &nbt,
            &std::collections::HashMap::new(),
            &std::collections::HashMap::new(),
        )
        .unwrap();
        assert_eq!(back.species, Species::TraderLlama);
        assert_eq!(back.trader_despawn_delay, 1234);
    }

    #[test]
    fn cat_collar_is_synced_and_saved() {
        let mut m = Mob::new(Species::Cat, [0.5, 64.0, 0.5], 1);
        m.tamed = false;
        assert!(
            MobMeta::of(&m)
                .fields(m.species, Some(MobMeta::default()))
                .is_empty()
        );
        m.cat_collar = 5;
        assert_eq!(
            MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
            vec![(23, play::Meta::Int(5))]
        );
        let nbt = mob_to_nbt(&m, &std::collections::HashMap::new(), &[]);
        assert_eq!(nbt.get("CollarColor"), Some(&Tag::Byte(5)));
        let back = mob_from_nbt(
            &nbt,
            &std::collections::HashMap::new(),
            &std::collections::HashMap::new(),
        )
        .unwrap();
        assert_eq!(back.cat_collar, 5);
    }

    #[test]
    fn cat_lying_and_relaxed_metadata_are_synced() {
        let mut m = Mob::new(Species::Cat, [0.5, 64.0, 0.5], 1);
        assert!(
            MobMeta::of(&m)
                .fields(m.species, Some(MobMeta::default()))
                .is_empty()
        );
        let old = MobMeta::of(&m);
        m.cat_relaxed = true;
        let fields = MobMeta::of(&m).fields(m.species, Some(old));
        assert!(fields.contains(&(22, play::Meta::Bool(true))));
        let old = MobMeta::of(&m);
        m.cat_relaxed = false;
        m.cat_lying = true;
        let fields = MobMeta::of(&m).fields(m.species, Some(old));
        assert!(fields.contains(&(21, play::Meta::Bool(true))));
        assert!(fields.contains(&(22, play::Meta::Bool(false))));
    }

    #[test]
    fn cat_variant_and_sound_metadata_and_nbt() {
        use crate::mobs::{CAT_SOUND_ROYAL, CAT_VARIANT_JELLIE};
        let mut m = Mob::new(Species::Cat, [0.5, 64.0, 0.5], 1);
        assert!(
            MobMeta::of(&m)
                .fields(m.species, Some(MobMeta::default()))
                .is_empty()
        );
        let old = MobMeta::of(&m);
        m.cat_variant = CAT_VARIANT_JELLIE;
        m.cat_sound_variant = CAT_SOUND_ROYAL;
        m.cat_collar = 5;
        let fields = MobMeta::of(&m).fields(m.species, Some(old));
        assert!(fields.contains(&(20, play::Meta::CatVariant(CAT_VARIANT_JELLIE))));
        assert!(fields.contains(&(23, play::Meta::Int(5))));
        assert!(fields.contains(&(24, play::Meta::CatSoundVariant(CAT_SOUND_ROYAL))));
        let nbt = mob_to_nbt(&m, &std::collections::HashMap::new(), &[]);
        assert_eq!(
            nbt.get("variant"),
            Some(&Tag::String("minecraft:jellie".into()))
        );
        assert_eq!(
            nbt.get("sound_variant"),
            Some(&Tag::String("minecraft:royal".into()))
        );
        assert_eq!(nbt.get("CollarColor"), Some(&Tag::Byte(5)));
        let back = mob_from_nbt(
            &nbt,
            &std::collections::HashMap::new(),
            &std::collections::HashMap::new(),
        )
        .unwrap();
        assert_eq!(back.cat_variant, CAT_VARIANT_JELLIE);
        assert_eq!(back.cat_sound_variant, CAT_SOUND_ROYAL);
        assert_eq!(back.cat_collar, 5);
    }

    #[test]
    fn wolf_variant_sound_and_collar_metadata_and_nbt() {
        use crate::mobs::{WOLF_SOUND_PUGLIN, WOLF_VARIANT_STRIPED};
        let mut m = Mob::new(Species::Wolf, [0.5, 64.0, 0.5], 1);
        assert!(
            MobMeta::of(&m)
                .fields(m.species, Some(MobMeta::default()))
                .is_empty()
        );
        let old = MobMeta::of(&m);
        m.tamed = true;
        m.wolf_variant = WOLF_VARIANT_STRIPED;
        m.wolf_sound_variant = WOLF_SOUND_PUGLIN;
        m.wolf_collar = 3;
        let fields = MobMeta::of(&m).fields(m.species, Some(old));
        assert!(fields.contains(&(18, play::Meta::Byte(4))));
        assert!(fields.contains(&(21, play::Meta::Int(3))));
        assert!(fields.contains(&(23, play::Meta::WolfVariant(WOLF_VARIANT_STRIPED))));
        assert!(fields.contains(&(24, play::Meta::WolfSoundVariant(WOLF_SOUND_PUGLIN))));
        let nbt = mob_to_nbt(&m, &std::collections::HashMap::new(), &[]);
        assert_eq!(
            nbt.get("variant"),
            Some(&Tag::String("minecraft:striped".into()))
        );
        assert_eq!(
            nbt.get("sound_variant"),
            Some(&Tag::String("minecraft:puglin".into()))
        );
        assert_eq!(nbt.get("CollarColor"), Some(&Tag::Byte(3)));
        let back = mob_from_nbt(
            &nbt,
            &std::collections::HashMap::new(),
            &std::collections::HashMap::new(),
        )
        .unwrap();
        assert_eq!(back.wolf_variant, WOLF_VARIANT_STRIPED);
        assert_eq!(back.wolf_sound_variant, WOLF_SOUND_PUGLIN);
        assert_eq!(back.wolf_collar, 3);
    }

    #[test]
    fn parrot_variant_metadata_and_nbt() {
        use crate::mobs::PARROT_VARIANT_YELLOW_BLUE;
        let mut m = Mob::new(Species::Parrot, [0.5, 64.0, 0.5], 1);
        assert!(
            MobMeta::of(&m)
                .fields(m.species, Some(MobMeta::default()))
                .is_empty()
        );
        let old = MobMeta::of(&m);
        m.parrot_variant = PARROT_VARIANT_YELLOW_BLUE;
        let fields = MobMeta::of(&m).fields(m.species, Some(old));
        assert!(fields.contains(&(20, play::Meta::Int(3))));
        let nbt = mob_to_nbt(&m, &std::collections::HashMap::new(), &[]);
        assert_eq!(nbt.get("Variant"), Some(&Tag::Int(3)));
        let back = mob_from_nbt(
            &nbt,
            &std::collections::HashMap::new(),
            &std::collections::HashMap::new(),
        )
        .unwrap();
        assert_eq!(back.parrot_variant, PARROT_VARIANT_YELLOW_BLUE);
    }

    #[test]
    fn raider_nbt_keeps_wave_can_join_and_raid_id() {
        let mut m = Mob::new(Species::Pillager, [0.5, 64.0, 0.5], 7);
        m.patrol_leader = true;
        m.patrolling = true;
        m.patrol_target = Some([10, 64, -3]);
        m.raider_wave = 3;
        m.raider_can_join = true;
        m.raider_raid_id = Some(42);
        let nbt = mob_to_nbt(&m, &std::collections::HashMap::new(), &[]);
        assert_eq!(nbt.get("Wave"), Some(&Tag::Int(3)));
        assert_eq!(nbt.get("CanJoinRaid"), Some(&Tag::Byte(1)));
        assert_eq!(nbt.get("RaidId"), Some(&Tag::Int(42)));
        assert_eq!(nbt.get("PatrolLeader"), Some(&Tag::Byte(1)));
        assert_eq!(nbt.get("Patrolling"), Some(&Tag::Byte(1)));
        let back = mob_from_nbt(
            &nbt,
            &std::collections::HashMap::new(),
            &std::collections::HashMap::new(),
        )
        .unwrap();
        assert_eq!(back.raider_wave, 3);
        assert!(back.raider_can_join);
        assert_eq!(back.raider_raid_id, Some(42));
        assert!(back.patrol_leader);
        assert!(back.patrolling);
        assert_eq!(back.patrol_target, Some([10, 64, -3]));

        let fresh = Mob::new(Species::Vindicator, [0.5, 64.0, 0.5], 8);
        let nbt = mob_to_nbt(&fresh, &std::collections::HashMap::new(), &[]);
        assert_eq!(nbt.get("Wave"), Some(&Tag::Int(0)));
        assert_eq!(nbt.get("CanJoinRaid"), Some(&Tag::Byte(0)));
        assert_eq!(nbt.get("RaidId"), None);
    }

    #[test]
    fn spellcaster_metadata_is_index_17_byte() {
        for (species, spell) in [(Species::Evoker, 1u8), (Species::Illusioner, 4u8)] {
            let mut m = Mob::new(species, [0.5, 64.0, 0.5], 1);
            let idle = MobMeta::of(&m);
            m.spell_cast = 20;
            m.evoker_spell = spell;
            let fields = MobMeta::of(&m).fields(species, Some(idle));
            assert!(
                fields.contains(&(17, play::Meta::Byte(spell))),
                "{species:?}: {fields:?}"
            );
            let casting = MobMeta::of(&m);
            m.spell_cast = 0;
            let done = MobMeta::of(&m).fields(species, Some(casting));
            assert!(
                done.contains(&(17, play::Meta::Byte(0))),
                "{species:?}: {done:?}"
            );
        }
        let mut evoker = Mob::new(Species::Evoker, [0.5, 64.0, 0.5], 1);
        evoker.spell_cast = 20;
        evoker.evoker_spell = 0;
        assert_eq!(MobMeta::of(&evoker).spell_casting, 0);
    }

    #[test]
    fn raider_celebrating_metadata_is_index_16_bool() {
        for species in [
            Species::Pillager,
            Species::Vindicator,
            Species::Evoker,
            Species::Illusioner,
            Species::Witch,
            Species::Ravager,
        ] {
            let mut m = Mob::new(species, [0.5, 64.0, 0.5], 1);
            let old = MobMeta::of(&m);
            assert!(
                MobMeta::of(&m)
                    .fields(species, Some(MobMeta::default()))
                    .is_empty()
            );
            m.raider_celebrating = true;
            let fields = MobMeta::of(&m).fields(species, Some(old));
            assert!(
                fields.contains(&(16, play::Meta::Bool(true))),
                "{species:?}: {fields:?}"
            );
        }
        let cat = Mob::new(Species::Cat, [0.5, 64.0, 0.5], 1);
        assert!(
            !MobMeta::of(&cat)
                .fields(Species::Cat, Some(MobMeta::default()))
                .iter()
                .any(|(i, meta)| *i == 16 && matches!(meta, play::Meta::Bool(_)))
        );
    }

    #[test]
    fn farm_animal_variant_and_sound_metadata_and_nbt() {
        use crate::mobs::{
            CHICKEN_SOUND_PICKY, CHICKEN_VARIANT_COLD, COW_SOUND_MOODY, COW_VARIANT_COLD,
            PIG_SOUND_MINI, PIG_VARIANT_WARM,
        };
        // `Cow`: индексы 18/19, сериализаторы 23/24.
        let mut cow = Mob::new(Species::Cow, [0.5, 64.0, 0.5], 1);
        assert!(
            MobMeta::of(&cow)
                .fields(cow.species, Some(MobMeta::default()))
                .is_empty()
        );
        let old = MobMeta::of(&cow);
        cow.cow_variant = COW_VARIANT_COLD;
        cow.cow_sound_variant = COW_SOUND_MOODY;
        let fields = MobMeta::of(&cow).fields(cow.species, Some(old));
        assert!(fields.contains(&(18, play::Meta::CowVariant(COW_VARIANT_COLD))));
        assert!(fields.contains(&(19, play::Meta::CowSoundVariant(COW_SOUND_MOODY))));
        let nbt = mob_to_nbt(&cow, &std::collections::HashMap::new(), &[]);
        assert_eq!(
            nbt.get("variant"),
            Some(&Tag::String("minecraft:cold".into()))
        );
        assert_eq!(
            nbt.get("sound_variant"),
            Some(&Tag::String("minecraft:moody".into()))
        );
        let back = mob_from_nbt(
            &nbt,
            &std::collections::HashMap::new(),
            &std::collections::HashMap::new(),
        )
        .unwrap();
        assert_eq!(back.cow_variant, COW_VARIANT_COLD);
        assert_eq!(back.cow_sound_variant, COW_SOUND_MOODY);

        // `Pig`: индексы 19/20, сериализаторы 28/29.
        let mut pig = Mob::new(Species::Pig, [0.5, 64.0, 0.5], 1);
        assert!(
            MobMeta::of(&pig)
                .fields(pig.species, Some(MobMeta::default()))
                .is_empty()
        );
        let old = MobMeta::of(&pig);
        pig.pig_variant = PIG_VARIANT_WARM;
        pig.pig_sound_variant = PIG_SOUND_MINI;
        let fields = MobMeta::of(&pig).fields(pig.species, Some(old));
        assert!(fields.contains(&(19, play::Meta::PigVariant(PIG_VARIANT_WARM))));
        assert!(fields.contains(&(20, play::Meta::PigSoundVariant(PIG_SOUND_MINI))));
        let nbt = mob_to_nbt(&pig, &std::collections::HashMap::new(), &[]);
        assert_eq!(
            nbt.get("variant"),
            Some(&Tag::String("minecraft:warm".into()))
        );
        assert_eq!(
            nbt.get("sound_variant"),
            Some(&Tag::String("minecraft:mini".into()))
        );
        let back = mob_from_nbt(
            &nbt,
            &std::collections::HashMap::new(),
            &std::collections::HashMap::new(),
        )
        .unwrap();
        assert_eq!(back.pig_variant, PIG_VARIANT_WARM);
        assert_eq!(back.pig_sound_variant, PIG_SOUND_MINI);

        // `Chicken`: индексы 18/19, сериализаторы 30/31.
        let mut chicken = Mob::new(Species::Chicken, [0.5, 64.0, 0.5], 1);
        assert!(
            MobMeta::of(&chicken)
                .fields(chicken.species, Some(MobMeta::default()))
                .is_empty()
        );
        let old = MobMeta::of(&chicken);
        chicken.chicken_variant = CHICKEN_VARIANT_COLD;
        chicken.chicken_sound_variant = CHICKEN_SOUND_PICKY;
        let fields = MobMeta::of(&chicken).fields(chicken.species, Some(old));
        assert!(fields.contains(&(18, play::Meta::ChickenVariant(CHICKEN_VARIANT_COLD))));
        assert!(fields.contains(&(19, play::Meta::ChickenSoundVariant(CHICKEN_SOUND_PICKY))));
        let nbt = mob_to_nbt(&chicken, &std::collections::HashMap::new(), &[]);
        assert_eq!(
            nbt.get("variant"),
            Some(&Tag::String("minecraft:cold".into()))
        );
        assert_eq!(
            nbt.get("sound_variant"),
            Some(&Tag::String("minecraft:picky".into()))
        );
        let eggs = match nbt.get("EggLayTime") {
            Some(Tag::Int(v)) => *v,
            other => panic!("EggLayTime: {other:?}"),
        };
        assert!((6000..12000).contains(&eggs));
        let back = mob_from_nbt(
            &nbt,
            &std::collections::HashMap::new(),
            &std::collections::HashMap::new(),
        )
        .unwrap();
        assert_eq!(back.chicken_variant, CHICKEN_VARIANT_COLD);
        assert_eq!(back.chicken_sound_variant, CHICKEN_SOUND_PICKY);
        assert_eq!(back.egg_time, eggs);
        assert!(!back.chicken_jockey);
        assert!(back.chicken_lays_egg());
    }

    #[test]
    fn zombie_finalize_rolls_match_vanilla() {
        assert!(zombie_spawn_baby(0.049));
        assert!(!zombie_spawn_baby(0.05));
        assert!(zombie_spawn_can_pick_up_loot(0.549, 1.0));
        assert!(!zombie_spawn_can_pick_up_loot(0.55, 1.0));
        assert!(zombie_spawn_can_pick_up_loot(0.824, 1.5));
        assert!(!zombie_spawn_can_pick_up_loot(0.83, 1.5));
        assert!(zombie_spawn_can_break_doors(0.099, 1.0));
        assert!(!zombie_spawn_can_break_doors(0.1, 1.0));
        assert!(chicken_jockey_existing_roll(0.049));
        assert!(!chicken_jockey_existing_roll(0.05));
        assert!(chicken_jockey_new_roll(0.049));
        assert!(!chicken_jockey_new_roll(0.05));
    }

    #[test]
    fn zombie_like_species_and_defaults() {
        for species in [
            Species::Zombie,
            Species::ZombieVillager,
            Species::Husk,
            Species::Drowned,
            Species::ZombifiedPiglin,
        ] {
            assert!(species.is_zombie_like(), "{species:?}");
            assert!(!species.is_ageable(), "{species:?}");
            assert!(!Mob::new(species, [0.5, 64.0, 0.5], 1).can_pick_up_loot);
            let mut m = Mob::new(species, [0.5, 64.0, 0.5], 1);
            m.age = crate::mobs::BABY_AGE;
            assert!(
                (m.speed() - species.speed() * 1.5).abs() < 1e-9,
                "{species:?}"
            );
        }
        for species in [Species::Cow, Species::Chicken, Species::Wolf] {
            assert!(!species.is_zombie_like(), "{species:?}");
            assert!(species.is_ageable(), "{species:?}");
        }
        assert!(Mob::new(Species::Piglin, [0.5, 64.0, 0.5], 1).can_pick_up_loot);
        assert!(Mob::new(Species::PiglinBrute, [0.5, 64.0, 0.5], 1).can_pick_up_loot);
    }

    #[test]
    fn zombie_reaches_chicken_inflated_box() {
        let zombie_size = (0.6, 1.95);
        let chicken_size = (0.6, 0.7);
        assert!(zombie_reaches_chicken(
            [0.0, 64.0, 0.0],
            zombie_size,
            [5.0, 64.0, 0.0],
            chicken_size
        ));
        assert!(!zombie_reaches_chicken(
            [0.0, 64.0, 0.0],
            zombie_size,
            [5.7, 64.0, 0.0],
            chicken_size
        ));
        // Верхняя граница `inflate(5, 3, 5)`: строгое пересечение.
        assert!(zombie_reaches_chicken(
            [0.0, 64.0, 0.0],
            zombie_size,
            [0.0, 64.0 + 1.95 + 3.0 - 0.01, 0.0],
            chicken_size
        ));
        assert!(!zombie_reaches_chicken(
            [0.0, 64.0, 0.0],
            zombie_size,
            [0.0, 64.0 + 1.95 + 3.0, 0.0],
            chicken_size
        ));
        // Нижняя граница: курица должна заходить в зону сверху.
        assert!(zombie_reaches_chicken(
            [0.0, 64.0, 0.0],
            zombie_size,
            [0.0, 64.0 - 3.0, 0.0],
            chicken_size
        ));
        assert!(!zombie_reaches_chicken(
            [0.0, 64.0, 0.0],
            zombie_size,
            [0.0, 64.0 - 3.0 - 0.7, 0.0],
            chicken_size
        ));
    }

    #[test]
    fn chicken_jockey_nbt_xp_and_eggs() {
        let mut chicken = Mob::new(Species::Chicken, [0.5, 64.0, 0.5], 1);
        chicken.egg_time = 1;
        chicken.chicken_jockey = true;
        assert!(!chicken.chicken_lays_egg());
        assert_eq!(chicken.xp(0.0), 10);
        let nbt = mob_to_nbt(&chicken, &std::collections::HashMap::new(), &[]);
        assert_eq!(nbt.get("IsChickenJockey"), Some(&Tag::Byte(1)));
        let back = mob_from_nbt(
            &nbt,
            &std::collections::HashMap::new(),
            &std::collections::HashMap::new(),
        )
        .unwrap();
        assert!(back.chicken_jockey);
        assert_eq!(back.egg_time, 1);
        assert!(!back.chicken_lays_egg());
        assert_eq!(back.xp(0.0), 10);
        let mut plain = Mob::new(Species::Chicken, [0.5, 64.0, 0.5], 2);
        plain.chicken_jockey = false;
        plain.age = crate::mobs::BABY_AGE;
        assert!(!plain.chicken_lays_egg());
        assert!(plain.xp(0.0) < 10);
    }

    #[test]
    fn pet_sounds_follow_variants_and_age() {
        use crate::mobs::{CAT_SOUND_ROYAL, WOLF_SOUND_CLASSIC, WOLF_SOUND_PUGLIN};
        let mut cat = Mob::new(Species::Cat, [0.5, 64.0, 0.5], 1);
        cat.tamed = true;
        cat.love = 1;
        assert_eq!(cat.sound("ambient"), "minecraft:entity.cat.purr");
        assert_eq!(cat.sound("hurt"), "minecraft:entity.cat.hurt");
        cat.cat_sound_variant = CAT_SOUND_ROYAL;
        assert_eq!(cat.sound("hurt"), "minecraft:entity.cat_royal.hurt");
        assert_eq!(cat.sound("eat"), "minecraft:entity.cat_royal.eat");
        cat.age = crate::mobs::BABY_AGE;
        assert_eq!(cat.sound("hurt"), "minecraft:entity.baby_cat.hurt");
        let mut wolf = Mob::new(Species::Wolf, [0.5, 64.0, 0.5], 1);
        assert_eq!(wolf.sound("ambient"), "minecraft:entity.wolf.ambient");
        wolf.wolf_sound_variant = WOLF_SOUND_PUGLIN;
        assert_eq!(
            wolf.sound("ambient"),
            "minecraft:entity.wolf_puglin.ambient"
        );
        assert_eq!(wolf.sound("step"), "minecraft:entity.wolf.step");
        wolf.wolf_sound_variant = WOLF_SOUND_CLASSIC;
        assert_eq!(wolf.sound("hurt"), "minecraft:entity.wolf.hurt");
        wolf.age = crate::mobs::BABY_AGE;
        assert_eq!(wolf.sound("hurt"), "minecraft:entity.baby_wolf.hurt");
    }

    #[test]
    fn horse_nbt_keeps_variant_attributes_and_saddle() {
        let mut m = Mob::new(Species::Horse, [0.5, 64.0, 0.5], 9);
        m.horse_variant = 3;
        m.horse_markings = 2;
        m.horse_temper = 42;
        m.tamed = true;
        m.owner = Some(7);
        m.horse_health = 27.5;
        m.health = 27.5;
        m.horse_speed = 0.2;
        m.horse_jump = 0.8;
        m.horse_saddle = true;
        let names = vec!["minecraft:saddle".to_owned()];
        let nbt = mob_to_nbt(&m, &std::collections::HashMap::new(), &names);
        assert_eq!(nbt.get("Variant"), Some(&Tag::Int(3 | (2 << 8))));
        assert_eq!(nbt.get("Temper"), Some(&Tag::Int(42)));
        assert_eq!(nbt.get("Bred"), Some(&Tag::Byte(0)));
        let Some(Tag::List(attrs)) = nbt.get("attributes") else {
            panic!("нет attributes")
        };
        assert_eq!(attrs.len(), 3);
        let back = mob_from_nbt(
            &nbt,
            &std::collections::HashMap::new(),
            &std::collections::HashMap::new(),
        )
        .unwrap();
        assert_eq!(back.horse_variant, 3);
        assert_eq!(back.horse_markings, 2);
        assert_eq!(back.horse_temper, 42);
        assert!(back.tamed);
        assert_eq!(back.owner, Some(7));
        assert_eq!(back.max_health(), 27.5);
        assert_eq!(back.health, 27.5);
        assert!((back.horse_speed - 0.2).abs() < 1e-9);
        assert!((back.horse_jump - 0.8).abs() < 1e-9);
        assert!(back.horse_saddle);
    }

    #[test]
    fn guardian_beam_target_is_synced() {
        let mut m = crate::mobs::Mob::new(crate::mobs::Species::Guardian, [0.5, 64.0, 0.5], 1);
        assert!(
            MobMeta::of(&m)
                .fields(m.species, Some(MobMeta::default()))
                .is_empty()
        );
        m.guardian_target_id = 42;
        assert_eq!(
            MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
            vec![(17, play::Meta::Int(42))]
        );
    }

    #[test]
    fn donkey_chest_is_synced() {
        let mut m = crate::mobs::Mob::new(crate::mobs::Species::Donkey, [0.5, 64.0, 0.5], 1);
        assert!(
            MobMeta::of(&m)
                .fields(m.species, Some(MobMeta::default()))
                .is_empty()
        );
        m.chested = true;
        assert_eq!(
            MobMeta::of(&m).fields(m.species, Some(MobMeta::default())),
            vec![(19, play::Meta::Bool(true))]
        );
    }

    #[test]
    fn dragon_phase_is_synced_and_defaults_to_hovering() {
        let mut m = crate::mobs::Mob::new(crate::mobs::Species::EnderDragon, [0.5, 80.0, 0.5], 1);
        // Клиент ждёт `HOVERING`, поэтому тот же дефолт не шлётся.
        let hovering = MobMeta::of(&m);
        assert!(
            hovering
                .fields(m.species, Some(MobMeta::default()))
                .is_empty()
        );
        // Старт боя переводит в holding и уходит отдельным полем 16.
        m.dragon_phase = crate::mobs::DRAGON_HOLDING;
        let fields = MobMeta::of(&m).fields(m.species, Some(MobMeta::default()));
        assert_eq!(fields, vec![(16, play::Meta::Int(0))]);
        // Смерть — фаза `DYING` (9).
        m.dragon_phase = crate::mobs::DRAGON_DYING;
        let fields = MobMeta::of(&m).fields(m.species, Some(hovering));
        assert_eq!(fields, vec![(16, play::Meta::Int(9))]);
    }

    #[test]
    fn mace_smash_bonus_matches_vanilla() {
        assert_eq!(PlayPlan::mace_smash_bonus(0.0), 0.0);
        assert_eq!(PlayPlan::mace_smash_bonus(2.0), 8.0);
        assert_eq!(PlayPlan::mace_smash_bonus(3.0), 12.0);
        assert_eq!(PlayPlan::mace_smash_bonus(5.0), 16.0);
        assert_eq!(PlayPlan::mace_smash_bonus(8.0), 22.0);
        assert_eq!(PlayPlan::mace_smash_bonus(10.0), 24.0);
        assert_eq!(PlayPlan::mace_smash_damage(5.0, 0), 16.0);
        assert_eq!(PlayPlan::mace_smash_damage(5.0, 3), 23.5);
    }

    #[test]
    fn ray_hits_entity_box() {
        let eye = [0.0, 64.0, 0.0];
        let dir = crate::arrows::aim(0.0, 0.0, 0.0);
        assert_eq!(dir, [0.0, 0.0, 1.0]);
        // Корова шириной 0.9: луч входит в рамку на 3.0 − 0.45.
        let t = ray_aabb(eye, dir, [0.0, 64.0, 3.0], (0.9, 1.4), 0.0).unwrap();
        assert!((t - 2.55).abs() < 1e-9, "{t}");
        // В стороне от луча — промах.
        assert!(ray_aabb(eye, dir, [3.0, 64.0, 3.0], (0.9, 1.4), 0.0).is_none());
        // Запас `hitbox_margin` расширяет рамку.
        assert!(ray_aabb(eye, dir, [0.52, 64.0, 3.0], (0.9, 1.4), 0.0).is_none());
        assert!(ray_aabb(eye, dir, [0.52, 64.0, 3.0], (0.9, 1.4), 0.125).is_some());
    }

    #[test]
    fn mob_nbt_roundtrip() {
        let mut m = Mob::new(
            Species::Sheep,
            [1.5, 64.0, -3.25],
            0x0123_4567_89ab_cdef_0011_2233_4455_6677,
        );
        (m.yaw, m.pitch, m.health, m.age, m.sheared, m.color) = (90.0, 10.0, 5.0, -100, true, 14);
        let back = mob_from_nbt(
            &mob_to_nbt(&m, &std::collections::HashMap::new(), &[]),
            &std::collections::HashMap::new(),
            &std::collections::HashMap::new(),
        )
        .unwrap();
        assert_eq!(back.species, Species::Sheep);
        assert_eq!(back.uuid, m.uuid);
        assert_eq!(back.pos, m.pos);
        assert_eq!((back.yaw, back.health, back.age), (90.0, 5.0, -100));
        assert!(back.sheared);
        assert_eq!(back.color, 14);
    }

    #[test]
    fn cat_and_parrot_tame_sitting_owner_roundtrip() {
        let owner = 0x1111_2222_3333_4444_5555_6666_7777_8888u128;
        for species in [Species::Cat, Species::Parrot] {
            let mut m = Mob::new(species, [1.5, 64.0, -3.25], 1);
            m.tamed = true;
            m.sitting = true;
            m.owner = Some(owner);
            let back = mob_from_nbt(
                &mob_to_nbt(&m, &std::collections::HashMap::new(), &[]),
                &std::collections::HashMap::new(),
                &std::collections::HashMap::new(),
            )
            .unwrap();
            assert_eq!(back.species, species);
            assert!(back.tamed);
            assert!(back.sitting);
            assert_eq!(back.owner, Some(owner));
        }
    }

    #[test]
    fn zombie_villager_nbt_roundtrip() {
        assert_eq!(
            Species::from_name("minecraft:zombie_villager"),
            Some(Species::ZombieVillager)
        );
        let mut m = Mob::new(Species::ZombieVillager, [0.5, 64.0, 0.5], 77);
        m.villager_kind = "minecraft:desert".into();
        m.villager_profession = "minecraft:librarian".into();
        m.villager_level = 3;
        m.villager_xp = 120;
        m.conversion_time = 4321;
        m.conversion_starter = Some(0x1234_5678_9abc_def0_1122_3344_5566_7788);
        let offers = Tag::Compound(Compound::from([(
            "Recipes".into(),
            Tag::List(vec![Tag::Compound(Compound::from([(
                "uses".into(),
                Tag::Int(2),
            )]))]),
        )]));
        let gossips = Tag::List(vec![Tag::Compound(Compound::from([
            ("Type".into(), Tag::String("major_positive".into())),
            ("Value".into(), Tag::Int(25)),
        ]))]);
        m.villager_offers_nbt = Some(offers.clone());
        m.villager_gossips_nbt = Some(gossips.clone());
        let nbt = mob_to_nbt(&m, &std::collections::HashMap::new(), &[]);
        let back = mob_from_nbt(
            &nbt,
            &std::collections::HashMap::new(),
            &std::collections::HashMap::new(),
        )
        .unwrap();
        assert_eq!(back.species, Species::ZombieVillager);
        assert_eq!(back.villager_kind, "minecraft:desert");
        assert_eq!(back.villager_profession, "minecraft:librarian");
        assert_eq!(back.villager_level, 3);
        assert_eq!(back.villager_xp, 120);
        assert_eq!(back.conversion_time, 4321);
        assert_eq!(back.conversion_starter, m.conversion_starter);
        assert_eq!(back.villager_offers_nbt, Some(offers));
        assert_eq!(back.villager_gossips_nbt, Some(gossips));
    }

    #[test]
    fn zombie_villager_conversion_time_is_vanilla_range() {
        assert!((3600..=6000).contains(&zombie_villager_conversion_time(i32::MIN)));
        assert_eq!(zombie_villager_conversion_time(0), 3600);
        assert_eq!(zombie_villager_conversion_time(1200), 4800);
        assert_eq!(zombie_villager_conversion_time(2400), 6000);
    }

    #[test]
    fn donkey_chest_items_roundtrip_through_nbt() {
        let mut names = vec!["minecraft:air".to_owned(); 8];
        names[7] = "minecraft:stone".to_owned();
        let mut items = std::collections::HashMap::new();
        items.insert("minecraft:stone".to_owned(), 7_i32);
        let mut m = Mob::new(Species::Donkey, [0.5, 64.0, 0.5], 5);
        m.tamed = true;
        m.chested = true;
        m.chest_items[0] = Some(Stack::new(7, 3));
        m.chest_items[14] = Some(Stack::new(7, 1));
        let nbt = mob_to_nbt(&m, &std::collections::HashMap::new(), &names);
        assert_eq!(
            nbt.get("ChestedHorse"),
            Some(&Tag::Byte(1)),
            "без сундука инвентарь не сохраняется"
        );
        let back = mob_from_nbt(&nbt, &std::collections::HashMap::new(), &items).unwrap();
        assert!(back.chested);
        assert_eq!(back.chest_items[0], Some(Stack::new(7, 3)));
        assert_eq!(back.chest_items[14], Some(Stack::new(7, 1)));
        assert_eq!(back.chest_items[1], None);
        // Без сундука `Items` не пишется вовсе.
        m.chested = false;
        let nbt = mob_to_nbt(&m, &std::collections::HashMap::new(), &names);
        assert_eq!(nbt.get("Items"), None);
    }

    #[test]
    fn mule_nbt_keeps_chest_attributes_and_temper() {
        let mut names = vec!["minecraft:air".to_owned(); 8];
        names[7] = "minecraft:stone".to_owned();
        let mut items = std::collections::HashMap::new();
        items.insert("minecraft:stone".to_owned(), 7_i32);
        let mut m = Mob::new(Species::Mule, [0.5, 64.0, 0.5], 5);
        m.horse_health = 22.5;
        m.health = 22.5;
        m.horse_speed = 0.175;
        m.horse_jump = 0.5;
        m.horse_temper = 10;
        m.tamed = true;
        m.chested = true;
        m.chest_items[0] = Some(Stack::new(7, 3));
        let nbt = mob_to_nbt(&m, &std::collections::HashMap::new(), &names);
        assert_eq!(nbt.get("ChestedHorse"), Some(&Tag::Byte(1)));
        assert_eq!(nbt.get("Temper"), Some(&Tag::Int(10)));
        let Some(Tag::List(attrs)) = nbt.get("attributes") else {
            panic!("нет attributes")
        };
        assert_eq!(attrs.len(), 3);
        let back = mob_from_nbt(&nbt, &std::collections::HashMap::new(), &items).unwrap();
        assert_eq!(back.species, Species::Mule);
        assert!(back.tamed);
        assert!(back.chested);
        assert_eq!(back.chest_items[0], Some(Stack::new(7, 3)));
        assert_eq!(back.horse_temper, 10);
        assert_eq!(back.max_health(), 22.5);
        assert_eq!(back.health, 22.5);
        assert!((back.horse_jump - 0.5).abs() < 1e-9);
    }

    #[test]
    fn copper_golem_weather_nbt_roundtrip() {
        let mut m = Mob::new(Species::CopperGolem, [0.5, 64.0, 0.5], 9);
        m.weather_state = crate::mobs::WeatherState::Weathered;
        m.next_weather_age = 123_456;
        let nbt = mob_to_nbt(&m, &std::collections::HashMap::new(), &[]);
        assert_eq!(
            nbt.get("weather_state"),
            Some(&Tag::String("weathered".into()))
        );
        assert_eq!(nbt.get("next_weather_age"), Some(&Tag::Long(123_456)));
        let back = mob_from_nbt(
            &nbt,
            &std::collections::HashMap::new(),
            &std::collections::HashMap::new(),
        )
        .unwrap();
        assert_eq!(back.weather_state, crate::mobs::WeatherState::Weathered);
        assert_eq!(back.next_weather_age, 123_456);
    }

    #[test]
    fn mob_nbt_keeps_active_effects() {
        let mut m = Mob::new(Species::Cow, [0.5, 64.0, 0.5], 7);
        m.add_effect(crate::survival::Effect::plain(2, 1, 120));
        let names = std::collections::HashMap::from([("minecraft:poison".to_owned(), 2)]);
        let nbt = mob_to_nbt(&m, &names, &[]);
        let list = match nbt.get("active_effects") {
            Some(Tag::List(list)) => list,
            _ => panic!("нет active_effects"),
        };
        let Tag::Compound(e) = &list[0] else {
            panic!("элемент не compound")
        };
        assert_eq!(
            e.get("id"),
            Some(&Tag::String("minecraft:poison".to_owned()))
        );
        assert_eq!(e.get("duration"), Some(&Tag::Int(120)));
        let back = mob_from_nbt(&nbt, &names, &std::collections::HashMap::new()).unwrap();
        assert_eq!(back.effects.len(), 1);
        assert_eq!((back.effects[0].id, back.effects[0].amplifier), (2, 1));
        assert_eq!(back.effects[0].duration, 120);
    }

    #[test]
    fn mob_nbt_keeps_can_break_doors() {
        let mut m = Mob::new(Species::Zombie, [0.5, 64.0, 0.5], 9);
        m.can_break_doors = true;
        let nbt = mob_to_nbt(&m, &std::collections::HashMap::new(), &[]);
        let back = mob_from_nbt(
            &nbt,
            &std::collections::HashMap::new(),
            &std::collections::HashMap::new(),
        )
        .unwrap();
        assert!(back.can_break_doors);
    }

    /// `Creeper.readAdditionalSaveData` для `/summon`/`/data merge`:
    /// `powered`, `Fuse`, `ExplosionRadius`, `ignited`; отсутствующие ключи
    /// не сбрасывают поля.
    #[test]
    fn creeper_nbt_applies_powered_fuse_and_ignition() {
        let mut m = Mob::new(Species::Creeper, [0.5, 64.0, 0.5], 3);
        let mut c = Compound::new();
        c.insert("powered".into(), Tag::Byte(1));
        c.insert("Fuse".into(), Tag::Short(80));
        c.insert("ExplosionRadius".into(), Tag::Byte(5));
        c.insert("ignited".into(), Tag::Byte(1));
        PlayPlan::creeper_from_nbt(&mut m, &c);
        assert!(m.powered);
        assert_eq!(m.max_swell, 80);
        assert_eq!(m.explosion_radius, 5);
        assert!(m.ignited);

        let mut merge = Compound::new();
        merge.insert("ignited".into(), Tag::Byte(0));
        PlayPlan::creeper_from_nbt(&mut m, &merge);
        assert!(!m.ignited);
        assert!(m.powered, "absent keys keep the current value");
        assert_eq!(m.max_swell, 80);
    }

    #[test]
    fn mob_nbt_keeps_no_ai() {
        let mut m = Mob::new(Species::Zombie, [0.5, 64.0, 0.5], 9);
        m.no_ai = true;
        let nbt = mob_to_nbt(&m, &std::collections::HashMap::new(), &[]);
        assert_eq!(nbt.get("NoAI"), Some(&Tag::Byte(1)));
        let back = mob_from_nbt(
            &nbt,
            &std::collections::HashMap::new(),
            &std::collections::HashMap::new(),
        )
        .unwrap();
        assert!(back.no_ai);
        // Выключенный флаг в NBT не пишется (`addAdditionalSaveData`).
        let plain = Mob::new(Species::Zombie, [0.5, 64.0, 0.5], 9);
        let nbt = mob_to_nbt(&plain, &std::collections::HashMap::new(), &[]);
        assert!(!nbt.contains_key("NoAI"));
    }

    #[test]
    fn mooshroom_nbt_keeps_variant_and_stew_effect() {
        let mut m = Mob::new(Species::Mooshroom, [0.5, 64.0, 0.5], 7);
        m.mooshroom_brown = true;
        m.mooshroom_stew_effect = Some((3, 160));
        let names = std::collections::HashMap::from([("minecraft:poison".to_owned(), 3)]);
        let nbt = mob_to_nbt(&m, &names, &[]);
        assert_eq!(nbt.get("Type"), Some(&Tag::String("brown".to_owned())));
        // `SuspiciousStewEffects.Entry` в NBT: `id` эффекта, не `effect`.
        let Some(Tag::List(list)) = nbt.get("stew_effects") else {
            panic!("нет stew_effects");
        };
        assert!(matches!(
            list.first(),
            Some(Tag::Compound(e)) if e.contains_key("id") && !e.contains_key("effect")
        ));
        let back = mob_from_nbt(&nbt, &names, &Default::default()).unwrap();
        assert!(back.mooshroom_brown);
        assert_eq!(back.mooshroom_stew_effect, Some((3, 160)));
    }

    #[test]
    fn mob_nbt_keeps_equipment_and_drop_chances() {
        let mut m = Mob::new(Species::Zombie, [0.5, 64.0, 0.5], 9);
        m.set_item(0, Some(Stack::new(2, 1)));
        m.set_item(5, Some(Stack::new(1, 1)));
        m.drop_chances[5] = 2.0;
        m.drop_chances[0] = 0.0;
        let names = [
            "minecraft:air".to_owned(),
            "minecraft:iron_helmet".to_owned(),
            "minecraft:iron_sword".to_owned(),
        ];
        let items = std::collections::HashMap::from([
            ("minecraft:iron_helmet".to_owned(), 1),
            ("minecraft:iron_sword".to_owned(), 2),
        ]);
        let nbt = mob_to_nbt(&m, &std::collections::HashMap::new(), &names);
        let Some(Tag::Compound(eq)) = nbt.get("equipment") else {
            panic!("нет equipment")
        };
        assert!(eq.contains_key("mainhand"));
        assert!(eq.contains_key("head"));
        let Some(Tag::Compound(chances)) = nbt.get("drop_chances") else {
            panic!("нет drop_chances")
        };
        assert_eq!(chances.get("head"), Some(&Tag::Float(2.0)));
        assert_eq!(chances.get("mainhand"), Some(&Tag::Float(0.0)));

        let back = mob_from_nbt(&nbt, &std::collections::HashMap::new(), &items).unwrap();
        assert_eq!(back.item(0).map(|s| s.item), Some(2));
        assert_eq!(back.item(5).map(|s| s.item), Some(1));
        assert_eq!(back.drop_chance(5), 2.0);
        assert_eq!(back.drop_chance(0), 0.0);
        // Незаданные слоты остаются пустыми, шанс — по умолчанию.
        assert_eq!(back.item(4), None);
        assert_eq!(back.drop_chance(4), crate::mobs::DEFAULT_DROP_CHANCE);
    }

    #[test]
    fn mob_nbt_reads_legacy_hand_and_armor_items() {
        let mut root = Compound::new();
        root.insert("id".into(), Tag::String("minecraft:zombie".into()));
        root.insert(
            "Pos".into(),
            Tag::List(vec![Tag::Double(0.0), Tag::Double(64.0), Tag::Double(0.0)]),
        );
        let sword = Tag::Compound(Compound::from([
            ("id".into(), Tag::String("minecraft:iron_sword".into())),
            ("count".into(), Tag::Int(1)),
        ]));
        let helmet = Tag::Compound(Compound::from([
            ("id".into(), Tag::String("minecraft:iron_helmet".into())),
            ("count".into(), Tag::Int(1)),
        ]));
        root.insert(
            "HandItems".into(),
            Tag::List(vec![sword, Tag::Compound(Compound::new())]),
        );
        root.insert(
            "ArmorItems".into(),
            Tag::List(vec![
                Tag::Compound(Compound::new()),
                Tag::Compound(Compound::new()),
                Tag::Compound(Compound::new()),
                helmet,
            ]),
        );
        root.insert(
            "DropChances".into(),
            Tag::List(vec![
                Tag::Float(0.0),
                Tag::Float(0.0),
                Tag::Float(0.0),
                Tag::Float(0.0),
                Tag::Float(0.0),
                Tag::Float(2.0),
            ]),
        );
        let items = std::collections::HashMap::from([
            ("minecraft:iron_helmet".to_owned(), 1),
            ("minecraft:iron_sword".to_owned(), 2),
        ]);
        let back = mob_from_nbt(&root, &std::collections::HashMap::new(), &items).unwrap();
        assert_eq!(back.item(0).map(|s| s.item), Some(2));
        assert_eq!(back.item(5).map(|s| s.item), Some(1));
        assert_eq!(back.drop_chance(5), 2.0);
    }

    #[test]
    fn slime_nbt_roundtrip_keeps_size_and_health() {
        let mut m = Mob::new(
            Species::Slime,
            [1.5, 64.0, -3.25],
            0x0123_4567_89ab_cdef_0011_2233_4455_6677,
        );
        m.set_size(4, true);
        m.was_on_ground = true;
        let back = mob_from_nbt(
            &mob_to_nbt(&m, &std::collections::HashMap::new(), &[]),
            &std::collections::HashMap::new(),
            &std::collections::HashMap::new(),
        )
        .unwrap();
        assert_eq!(back.cube_size, 4);
        assert_eq!(back.max_health(), 16.0);
        assert_eq!(back.health, 16.0);
        assert!(back.was_on_ground);
    }

    #[test]
    fn feeding_speeds_up_baby() {
        assert_eq!(feed_baby(mb::BABY_AGE), mb::BABY_AGE + 2400);
        assert_eq!(feed_baby(-10), -10);
    }

    #[test]
    fn name_tag_text_is_extracted() {
        assert_eq!(tag_name("\"Бурёнка\"").as_deref(), Some("Бурёнка"));
        assert_eq!(
            tag_name(r#"{"text":"Бурёнка","color":"gold"}"#).as_deref(),
            Some("Бурёнка")
        );
        assert_eq!(tag_name("7"), None);
    }

    #[test]
    fn melee_damage_scales_with_charge_and_crit() {
        let near = |a: f32, b: f32| (a - b).abs() < 1e-5;
        // Полный заряд: 6 урона железного меча без бонусов.
        assert!(near(PlayPlan::melee_damage(6.0, 0.0, 1.0, false), 6.0));
        // Пустой заряд: только 0.2 от базы.
        assert!(near(PlayPlan::melee_damage(6.0, 0.0, 0.0, false), 1.2));
        // Крит — до бонуса чар.
        assert!(near(PlayPlan::melee_damage(6.0, 0.0, 1.0, true), 9.0));
        // Острота при полном заряде прибавляется целиком.
        assert!(near(PlayPlan::melee_damage(6.0, 1.5, 1.0, false), 7.5));
        // При неполном — пропорционально заряду (`magicBoost`).
        let half = PlayPlan::melee_damage(6.0, 1.5, 0.5, false);
        assert!(near(half, 6.0 * 0.4 + 0.75));
    }

    #[test]
    fn sweep_damage_uses_ratio_and_charge() {
        let near = |a: f32, b: f32| (a - b).abs() < 1e-5;
        // Без Sweeping Edge: 1 × заряд, как раньше.
        assert!(near(PlayPlan::sweep_damage(6.0, 0.0, 0, 1.0), 1.0));
        assert!(near(PlayPlan::sweep_damage(6.0, 0.0, 0, 0.5), 0.5));
        // Уровень 3: ratio 3/4, железный меч — 1 + 4.5 = 5.5.
        assert!(near(PlayPlan::sweep_damage(6.0, 0.0, 3, 1.0), 5.5));
        // Острота прибавляется до умножения на заряд.
        assert!(near(PlayPlan::sweep_damage(6.0, 1.5, 3, 1.0), 7.0));
        assert!(near(PlayPlan::sweep_damage(6.0, 1.5, 3, 0.5), 3.5));
    }

    #[test]
    fn tropical_variant_nbt_roundtrip() {
        let mut m = Mob::new(Species::TropicalFish, [0.5, 64.0, 0.5], 1);
        m.tropical_variant = mb::tropical_variant(7, 3, 11);
        let nbt = mob_to_nbt(&m, &std::collections::HashMap::new(), &[]);
        assert_eq!(
            nbt.get("Variant"),
            Some(&Tag::Int(mb::tropical_variant(7, 3, 11)))
        );
        let back = mob_from_nbt(
            &nbt,
            &std::collections::HashMap::new(),
            &std::collections::HashMap::new(),
        )
        .unwrap();
        assert_eq!(back.tropical_variant, m.tropical_variant);
    }

    #[test]
    fn sheep_colors_mostly_white() {
        assert_eq!(sheep_color(0.5), 0);
        assert_eq!(sheep_color(0.01), 15);
        assert_eq!(sheep_color(0.181), 6);
    }

    /// `BeeGrowCropGoal` поднимает возраст на 1 и не трогает максимум/не-культуру.
    #[test]
    fn bee_crop_grows_one_age() {
        assert_eq!(bee_crop_next_age("minecraft:wheat", 0), Some(1));
        assert_eq!(bee_crop_next_age("minecraft:wheat", 6), Some(7));
        assert_eq!(bee_crop_next_age("minecraft:wheat", 7), None);
        assert_eq!(bee_crop_next_age("minecraft:stone", 0), None);
    }

    /// Дельта считается от последней разосланной позиции: сумма дельт равна
    /// смещению моба, а не удваивает его. Именно здесь была бы скорость «в 2-3 раза».
    #[test]
    fn move_deltas_sum_to_displacement() {
        let mut sent = play::quantize([0.5, 64.0, 0.5]);
        let mut pos = [0.5, 64.0, 0.5];
        let mut decoded = [0.5, 64.0, 0.5];
        // Шаг 0.44 блока за тик — установившаяся скорость коровы.
        for _ in 0..20 {
            pos[0] += 0.44;
            let q = play::quantize(pos);
            let delta = play::delta(sent, q).expect("короткий шаг помещается в short");
            sent = q;
            for i in 0..3 {
                decoded[i] += f64::from(delta[i]) / 4096.0;
            }
        }
        assert!(
            (decoded[0] - pos[0]).abs() < 1e-3,
            "клиент прошёл {:.4}, моб сместился {:.4}",
            decoded[0],
            pos[0]
        );
    }

    #[test]
    fn copper_golem_golem_state_metadata_and_transport_nbt() {
        let mut m = Mob::new(Species::CopperGolem, [0.5, 64.0, 0.5], 21);
        assert_eq!(m.golem_state, mb::GOLEM_STATE_IDLE);
        let old = MobMeta::of(&m);
        m.golem_state = mb::GOLEM_STATE_GETTING_ITEM;
        let fields = MobMeta::of(&m).fields(Species::CopperGolem, Some(old));
        assert!(
            fields.contains(&(17, play::Meta::GolemState(1))),
            "нет golem_state: {fields:?}"
        );
        // Транспортное состояние — только runtime, в NBT не пишется.
        m.opened_chest_pos = Some([1, 2, 3]);
        m.transport_cooldown = Some(999);
        m.transport_visited = Some((vec![[4, 5, 6]], 6000));
        m.transport_unreachable = Some((vec![[7, 8, 9]], 6000));
        m.transport_target = Some(mb::TransportTarget {
            pos: [1, 2, 3],
            state: 4,
        });
        m.transport_state = mb::TRANSPORT_INTERACTING;
        m.transport_interaction = mb::TRANSPORT_INTERACT_PLACE_ITEM;
        m.transport_ticks = 9;
        m.transport_ops.push(mb::TransportOp::Open {
            uuid: m.uuid,
            pos: [1, 2, 3],
        });
        let nbt = mob_to_nbt(&m, &std::collections::HashMap::new(), &[]);
        assert_eq!(nbt.get("golem_state"), None);
        assert_eq!(nbt.get("opened_chest_pos"), None);
        assert_eq!(nbt.get("transport_cooldown"), None);
        assert_eq!(nbt.get("transport_target"), None);
        let back = mob_from_nbt(
            &nbt,
            &std::collections::HashMap::new(),
            &std::collections::HashMap::new(),
        )
        .unwrap();
        assert_eq!(back.golem_state, mb::GOLEM_STATE_IDLE);
        assert_eq!(back.opened_chest_pos, None);
        assert_eq!(back.transport_visited, None);
        assert_eq!(back.transport_unreachable, None);
        assert_eq!(back.transport_target, None);
        assert_eq!(back.transport_state, mb::TRANSPORT_TRAVELLING);
        assert_eq!(back.transport_interaction, mb::TRANSPORT_INTERACT_NONE);
        assert_eq!(back.transport_ticks, 0);
        assert!(back.transport_ops.is_empty());
        assert!(matches!(back.transport_cooldown, Some(60..=99)));
    }

    #[test]
    fn copper_golem_transport_requirements() {
        let sword = Stack::new(5, 1);
        let stone = Stack::new(6, 1);
        let empty: Vec<Slot> = vec![None; 27];
        let with_sword = vec![None, Some(sword)];
        assert_eq!(
            PlayPlan::transport_interaction_for(None, &empty),
            mb::TRANSPORT_INTERACT_PICKUP_NO_ITEM
        );
        assert_eq!(
            PlayPlan::transport_interaction_for(None, &with_sword),
            mb::TRANSPORT_INTERACT_PICKUP_ITEM
        );
        assert_eq!(
            PlayPlan::transport_interaction_for(Some(stone), &empty),
            mb::TRANSPORT_INTERACT_PLACE_ITEM
        );
        // Совпадение только по id предмета: износ и компоненты не важны.
        let damaged = Stack {
            damage: 7,
            extra: 3,
            ..sword
        };
        assert_eq!(
            PlayPlan::transport_interaction_for(Some(damaged), &with_sword),
            mb::TRANSPORT_INTERACT_PLACE_ITEM
        );
        let other = vec![Some(Stack::new(9, 1))];
        assert_eq!(
            PlayPlan::transport_interaction_for(Some(sword), &other),
            mb::TRANSPORT_INTERACT_PLACE_NO_ITEM
        );
    }

    #[test]
    fn copper_golem_transport_pick_and_put_slots() {
        let mut slots = vec![
            None,
            Some(Stack {
                count: 20,
                ..Stack::new(5, 20)
            }),
            Some(Stack::new(6, 1)),
        ];
        let picked = PlayPlan::transport_pick_first(&mut slots).unwrap();
        assert_eq!((picked.item, picked.count), (5, 16));
        assert_eq!(slots[1].unwrap().count, 4);
        let picked = PlayPlan::transport_pick_first(&mut slots).unwrap();
        assert_eq!((picked.item, picked.count), (5, 4));
        assert_eq!(slots[1], None);
        assert_eq!(slots[2].unwrap().item, 6);

        let mut slots: Vec<Slot> = vec![None; 3];
        let rest = PlayPlan::transport_put_hand_in_slots(&mut slots, Stack::new(5, 10), |_| 64);
        assert_eq!(rest, None);
        assert_eq!(slots[0], Some(Stack::new(5, 10)));
        assert!(slots[1..].iter().all(Option::is_none));

        let mut slots: Vec<Slot> = vec![
            Some(Stack {
                count: 60,
                ..Stack::new(5, 60)
            }),
            None,
        ];
        let rest = PlayPlan::transport_put_hand_in_slots(&mut slots, Stack::new(5, 10), |_| 64);
        assert_eq!(rest, None);
        assert_eq!(slots[0].unwrap().count, 64);
        assert_eq!(slots[1].unwrap().count, 6);

        let mut slots: Vec<Slot> = vec![Some(Stack::new(6, 1)), None];
        let rest = PlayPlan::transport_put_hand_in_slots(&mut slots, Stack::new(5, 10), |item| {
            if item == 6 { 16 } else { 64 }
        });
        assert_eq!(rest, None);
        assert_eq!(slots[0].unwrap().item, 6);
        assert_eq!(slots[1], Some(Stack::new(5, 10)));

        let mut full: Vec<Slot> = vec![Some(Stack {
            count: 64,
            ..Stack::new(5, 64)
        })];
        let rest = PlayPlan::transport_put_hand_in_slots(&mut full, Stack::new(5, 5), |_| 64);
        assert_eq!(rest, Some(Stack::new(5, 5)));
        assert_eq!(full[0].unwrap().count, 64);

        let mut different: Vec<Slot> = vec![Some(Stack {
            damage: 1,
            ..Stack::new(5, 1)
        })];
        let rest = PlayPlan::transport_put_hand_in_slots(&mut different, Stack::new(5, 2), |_| 64);
        assert_eq!(rest, Some(Stack::new(5, 2)));
        assert_eq!(different[0].unwrap().count, 1);
    }

    #[test]
    fn copper_golem_transport_memory_expiry() {
        let memory = Some((vec![[1, 2, 3]], 100u32.wrapping_add(6000)));
        assert_eq!(
            PlayPlan::transport_live_memory(&memory, 100),
            vec![[1, 2, 3]]
        );
        assert_eq!(
            PlayPlan::transport_live_memory(&memory, 6100),
            vec![[1, 2, 3]]
        );
        assert!(PlayPlan::transport_live_memory(&memory, 6101).is_empty());
        assert!(PlayPlan::transport_live_memory(&None, 0).is_empty());
    }

    #[test]
    fn copper_golem_transport_cat_and_raycast() {
        let chest = [4, 64, -3];
        let sitting_on_chest = [([4.5, 65.0, -2.5], 0.6, 0.7)];
        assert!(PlayPlan::transport_cat_blocks(chest, &sitting_on_chest));
        let on_floor = [([4.5, 64.0, -2.5], 0.6, 0.7)];
        assert!(!PlayPlan::transport_cat_blocks(chest, &on_floor));
        let beside = [([5.1, 65.0, -2.5], 0.6, 0.7)];
        assert!(PlayPlan::transport_cat_blocks(chest, &beside));
        // Касание грани строго не пересекает.
        let touching = [([5.2, 65.0, -2.5], 0.4, 0.7)];
        assert!(!PlayPlan::transport_cat_blocks(chest, &touching));

        let dir = [2.0, 0.0, 0.0];
        let cube = ([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]);
        assert!(PlayPlan::transport_ray_box(
            [-1.0, 0.5, 0.5],
            dir,
            cube.0,
            cube.1
        ));
        assert!(PlayPlan::transport_ray_box(
            [0.5, 0.5, 0.5],
            dir,
            cube.0,
            cube.1
        ));
        assert!(!PlayPlan::transport_ray_box(
            [-1.0, 1.5, 0.5],
            dir,
            cube.0,
            cube.1
        ));
        assert!(!PlayPlan::transport_ray_box(
            [2.0, 0.5, 0.5],
            dir,
            cube.0,
            cube.1
        ));
        // Конечная точка ровно на грани блока всё ещё попадает.
        assert!(PlayPlan::transport_ray_box(
            [3.0, 64.5, 0.5],
            [1.0, 0.0, 0.0],
            [4.0, 64.0, 0.0],
            [5.0, 65.0, 1.0]
        ));
    }

    #[test]
    fn copper_golem_transport_geometry() {
        let m = Mob::new(Species::CopperGolem, [10.5, 64.0, -2.5], 3);
        let h = m.size().1;
        assert_eq!(
            PlayPlan::transport_center_pos(&m),
            [10.5, 64.0 + h / 2.0, -2.5]
        );
        assert_eq!(
            PlayPlan::transport_position_to_reach(&m, None),
            [10.5, 64.0 + h / 2.0, -2.5]
        );
        let path = crate::mobs::path::Path {
            nodes: vec![([1, 2, 3], crate::mobs::path::PathType::Walkable)],
            next: 0,
            target: [1, 2, 3],
            reached: false,
            dist_to_target: 0.0,
        };
        assert_eq!(
            PlayPlan::transport_position_to_reach(&m, Some(&path)),
            [1.5, 2.0 + h / 2.0, 3.5]
        );
        assert_eq!(PlayPlan::transport_interaction_range(&m), 0.5);
        let mut done = path.clone();
        done.next = 1;
        let mut with_path = m.clone();
        with_path.nav.path = Some(done);
        assert_eq!(PlayPlan::transport_interaction_range(&with_path), 1.0);

        let bounds = PlayPlan::transport_shape_bounds(&[
            [0.1, 0.0, 0.2, 0.9, 0.7, 0.8],
            [0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        ]);
        assert_eq!(bounds, [0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
        assert_eq!(PlayPlan::transport_shape_bounds(&[]), [0.0; 6]);

        let mut stopped = m.clone();
        stopped.nav.path = Some(path);
        stopped.xxa = 0.4;
        stopped.yya = 0.2;
        stopped.zza = 0.3;
        stopped.vel = [0.5, -0.1, 0.6];
        PlayPlan::transport_stop_in_place(&mut stopped);
        assert!(stopped.nav.path.is_none());
        assert_eq!((stopped.xxa, stopped.yya), (0.0, 0.0));
        assert_eq!((stopped.move_speed, stopped.zza), (0.0, 0.0));
        assert_eq!(stopped.vel, [0.0, -0.1, 0.0]);
    }

    /// `Phantom`: `ID_SIZE` в метаданных 16 (INT), NBT `anchor_pos`/`size`/
    /// `Paper.SpawningEntity`/`Paper.ShouldBurnInDay`, значения по умолчанию
    /// `readAdditionalSaveData` и слияние `/data merge` без сброса полей.
    #[test]
    fn phantom_size_metadata_nbt_and_merge() {
        let mut m = Mob::new(Species::Phantom, [0.5, 64.0, 0.5], 5);
        let old = MobMeta::of(&m);
        m.set_phantom_size(2);
        let fields = MobMeta::of(&m).fields(Species::Phantom, Some(old));
        assert!(
            fields.contains(&(16, play::Meta::Int(2))),
            "нет ID_SIZE: {fields:?}"
        );
        assert!((m.size().0 - 0.9 * 1.3).abs() < 1e-9);
        assert!((m.eye_height() - 0.175 * 1.3).abs() < 1e-9);
        assert!((m.attack_damage() - 8.0).abs() < 1e-6);

        m.phantom_anchor = Some([1, 70, -3]);
        m.phantom_spawning_entity = Some(0x0102_0304_0506_0708_090a_0b0c_0d0e_0f10);
        m.should_burn_in_day = false;
        let empty = std::collections::HashMap::new();
        let nbt = mob_to_nbt(&m, &empty, &[]);
        assert_eq!(
            nbt.get("anchor_pos"),
            Some(&Tag::IntArray(vec![1, 70, -3]))
        );
        assert_eq!(nbt.get("size"), Some(&Tag::Int(2)));
        assert_eq!(nbt.get("Paper.ShouldBurnInDay"), Some(&Tag::Byte(0)));
        match nbt.get("Paper.SpawningEntity") {
            Some(Tag::IntArray(a)) if a.len() == 4 => assert_eq!(
                a.iter().fold(0u128, |acc, &v| acc << 32 | v as u32 as u128),
                m.phantom_spawning_entity.unwrap()
            ),
            other => panic!("Paper.SpawningEntity: {other:?}"),
        }
        let back = mob_from_nbt(&nbt, &empty, &empty).unwrap();
        assert_eq!(back.phantom_size, 2);
        assert_eq!(back.phantom_anchor, Some([1, 70, -3]));
        assert_eq!(back.phantom_spawning_entity, m.phantom_spawning_entity);
        assert!(!back.should_burn_in_day);

        // Значения по умолчанию `Phantom.readAdditionalSaveData`.
        let mut minimal = Compound::new();
        minimal.insert("id".into(), Tag::String("minecraft:phantom".into()));
        minimal.insert(
            "Pos".into(),
            Tag::List(m.pos.iter().map(|v| Tag::Double(*v)).collect()),
        );
        let loaded = mob_from_nbt(&minimal, &empty, &empty).unwrap();
        assert_eq!(loaded.phantom_size, 0);
        assert_eq!(loaded.phantom_anchor, None);
        assert_eq!(loaded.phantom_spawning_entity, None);
        assert!(loaded.should_burn_in_day);
        assert!((loaded.attack_damage() - 6.0).abs() < 1e-6);

        // `/data merge entity`: отсутствующие ключи не сбрасывают поля.
        let mut merge = Compound::new();
        merge.insert("size".into(), Tag::Int(7));
        phantom_merge_nbt(&mut m, &merge);
        assert_eq!(m.phantom_size, 7);
        assert_eq!(m.phantom_anchor, Some([1, 70, -3]));
        assert!(!m.should_burn_in_day);
        // Старый формат `anchor_pos` (long `BlockPos.asLong`) тоже читается.
        let packed = ((1i64 & 0x3ff_ffff) << 38)
            | ((70i64 & 0xfff) << 26)
            | (-3i64 & 0x3ff_ffff);
        let mut legacy = Compound::new();
        legacy.insert("anchor_pos".into(), Tag::Long(packed));
        legacy.insert("Paper.ShouldBurnInDay".into(), Tag::Byte(1));
        phantom_merge_nbt(&mut m, &legacy);
        assert_eq!(m.phantom_anchor, Some([1, 70, -3]));
        assert!(m.should_burn_in_day);
        assert!(m.phantom_spawning_entity.is_some());
    }
}
