//! Запись моба в мире: `MobEntry`, `MobMeta`.

use super::*;

/// `HuskGroupData.triedToSpawnCamelHusk`: тесное место не расходует попытку.
pub(super) fn camel_husk_attempt(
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

pub(in crate::play) type LoadedMob = (MobEntry, Vec<MobEntry>);

pub(super) fn register_queued_mobs(
    known: &mut std::collections::HashSet<u128>,
    queued: &[LoadedMob],
) {
    for (mount, passengers) in queued {
        known.insert(mount.mob.uuid);
        for rider in passengers {
            known.insert(rider.mob.uuid);
        }
    }
}

/// Чанк сущности по `Pos` из NBT (`floor(x) >> 4`, `floor(z) >> 4`).
pub(super) fn structure_entity_chunk(nbt: &Compound) -> Option<(i32, i32)> {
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

/// `Entity.getMaxPassengers`: на верблюдах два места, на счастливом гасте
/// четыре, на прочих мобах одно.
pub(super) fn mob_seats(mount: Species) -> usize {
    mb::ride_seats(mount)
}

pub(super) fn saved_jockeys(
    mount: Species,
    nbt: &Compound,
    decode: impl Fn(&Compound) -> Option<Mob>,
    mut register: impl FnMut(u128) -> bool,
) -> Vec<MobEntry> {
    let Some(list) = nbt.get("Passengers").and_then(Tag::as_list) else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|item| {
            let tag = item.as_compound()?;
            let rider = decode(tag)?;
            register(rider.uuid).then(|| MobEntry::saved(rider, tag))
        })
        .take(mob_seats(mount))
        .collect()
}

pub(super) fn sort_jockeys(mobs: &FastMap<i32, MobEntry>, ids: &mut [i32]) {
    ids.sort_unstable_by_key(|id| (mobs[id].vehicle_seat, *id));
}

/// На ком сидят детёныши пиглинов (`isBabyRidingBaby`, `wantsToStopRiding`).
pub(super) fn check_saddles(mobs: &mut FastMap<i32, MobEntry>) {
    let hurt = |m: &mb::Mob| mb::goals::was_hurt_recently(m);
    let seats: Vec<(i32, Option<mb::goals::Saddle>)> = mobs
        .iter()
        .filter(|(_, e)| e.mob.species == Species::Piglin)
        .filter(|(_, e)| e.vehicle.is_some() && e.mob.is_baby() || e.mob.mood.saddle.is_some())
        .map(|(&id, e)| {
            let on = e.vehicle.and_then(|v| mobs.get(&v)).map(|mount| {
                let m = &mount.mob;
                let piglin = m.species == Species::Piglin;
                mb::goals::Saddle {
                    kin: m.is_baby() && (piglin || m.species == Species::Hoglin),
                    off: !m.is_baby()
                        || !m.alive()
                        || hurt(&e.mob)
                        || hurt(m)
                        || piglin && mount.vehicle.is_none(),
                }
            });
            (id, on)
        })
        .collect();
    for (id, on) in seats {
        if let Some(e) = mobs.get_mut(&id) {
            e.mob.mood.saddle = on;
        }
    }
}

/// Кто из мобов правит скакуном: (всадник, скакун). Поводья уже у всадника.
pub(super) fn take_reins(
    mobs: &mut FastMap<i32, MobEntry>,
    min_y: i32,
    difficulty: u8,
) -> Vec<(i32, i32)> {
    let mut pairs: Vec<(i32, i32)> = mobs
        .iter()
        .filter(|(_, e)| e.vehicle_seat == 0)
        .filter_map(|(&id, e)| Some((id, e.vehicle?, e)))
        .filter(|(_, mount, rider)| {
            mobs.get(mount)
                .is_some_and(|m| m.rider.is_none() && mb::riding::holds_reins(&rider.mob, &m.mob))
        })
        .map(|(id, mount, _)| (id, mount))
        .collect();
    // Башню из мобов ведёт верхний: он забирает поводья последним.
    pairs.sort_unstable_by_key(|p| p.1);
    pairs.dedup_by_key(|p| p.1);
    pairs.retain(|&(rider, mount)| {
        let [Some(rider), Some(mount)] = mobs.get_disjoint_mut([&rider, &mount]) else {
            return false;
        };
        mb::riding::take_reins(&mut rider.mob, &mut mount.mob, min_y, difficulty);
        true
    });
    pairs
}

/// Поводья возвращаются в обратном порядке.
pub(super) fn drop_reins(mobs: &mut FastMap<i32, MobEntry>, pairs: &[(i32, i32)]) {
    for (rider, mount) in pairs.iter().rev() {
        if let [Some(rider), Some(mount)] = mobs.get_disjoint_mut([rider, mount]) {
            mb::riding::drop_reins(&mut rider.mob, &mut mount.mob);
            mount.mob.led = false;
        }
    }
}

/// `Entity.addPassenger`: игрок занимает переднее место перед мобом.
/// Перенумеровываем и после высадки, чтобы единственный пассажир сидел спереди.
pub(super) fn reseat(mobs: &mut FastMap<i32, MobEntry>, vehicle: i32) -> Vec<i32> {
    let mount = &mobs[&vehicle];
    let mut ids: Vec<_> = mount.players().map(|r| r.1).collect();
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

pub(super) fn detach_riders(mobs: &mut FastMap<i32, MobEntry>, vehicle: i32) {
    for rider in mobs.values_mut().filter(|e| e.vehicle == Some(vehicle)) {
        rider.set_vehicle(None);
    }
}

pub(super) const FREQUENT_DROWNED: &str = "minecraft:more_frequent_drowned_spawns";

/// `Drowned.finalizeSpawn` после `Zombie.finalizeSpawn`. Проверка биома
/// отложена до успешного броска; курица у детёныша остаётся его транспортом.
pub(super) fn finalize_drowned(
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

pub(super) fn nautilus_spawn_height(y: i32, sea: i32) -> bool {
    (sea - 25..=sea - 5).contains(&y)
}

pub(super) fn drowned_spawn_roll(
    y: i32,
    sea: i32,
    frequent: bool,
    roll: impl FnOnce(i32) -> i32,
) -> bool {
    if frequent {
        roll(15) == 0
    } else {
        roll(40) == 0 && y < sea - 5
    }
}

/// `home_radius` и `home_pos` любого моба, `still_timeout` гаста.
pub(super) fn read_home(m: &mut Mob, nbt: &Compound) {
    if let Some(radius) = nbt.get("home_radius").and_then(Tag::as_i64) {
        let pos = match nbt.get("home_pos") {
            Some(Tag::IntArray(p)) => <[i32; 3]>::try_from(&p[..]).ok(),
            _ => None,
        };
        m.set_home(radius as i32, pos);
    }
    if let Some(still) = nbt.get("still_timeout").and_then(Tag::as_i64) {
        m.set_still(still as i32);
    }
}

pub(super) fn read_nautilus(m: &mut Mob, nbt: &Compound) {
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
    }
}

/// Группа спавна: вид, вес, минимум и максимум.
pub(super) type SpawnEntry = (Option<Species>, u32, u32, u32);

/// Игрок для тика мобов: ноги, имена предметов в руках (основная и вторая), UUID.
pub(super) type Hands<'a> = ([f64; 3], [Option<&'a str>; 2], u128, bool, f32, f32, bool);

/// Жители до тика мобов: точки и обидчики странствующих торговцев.
pub(super) type VillagerSnapshot = (Vec<VillagerPoint>, Vec<(u128, u128, i64)>);

/// Параметры удара `ChargeAttack` (`dealDamageToTarget`/`dealKnockBack`).
pub(super) struct NautilusHit {
    pub(super) attacker: u128,
    pub(super) victim: u128,
    pub(super) species: Species,
    pub(super) from: [f64; 3],
    pub(super) yaw: f32,
    pub(super) attack: f32,
    pub(super) power: f32,
}

/// Предел детей одного деления. Плагин через `SlimeSplitEvent` не должен
/// заставлять сервер крутить цикл на произвольное число сущностей.
pub(super) const MAX_SLIME_SPLIT: i32 = 128;

/// `Raid.getOminousBannerInstance`: белое знамя с именем
/// `block.minecraft.ominous_banner` (сравнение по компоненту имени).
pub(super) use crate::mobs::ominous_banner_stack;

/// `ConversionType.convertCommon` (`SINGLE`): что новый моб берёт у старого —
/// имя, `persistenceRequired`, `NoAI`, `NoGravity`, скорость и эффекты.
pub(super) fn copy_conversion(old: &Mob, m: &mut Mob) {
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
pub(super) fn spider_jockey(roll: u32) -> bool {
    roll.is_multiple_of(100)
}

/// `Zombie.getSpawnAsBabyOdds`: `nextFloat() < 0.05`.
pub(super) fn zombie_spawn_baby(roll: f32) -> bool {
    roll < 0.05
}

/// `Zombie.finalizeSpawn`: `nextFloat() < 0.55 * specialMultiplier`.
pub(super) fn zombie_spawn_can_pick_up_loot(roll: f32, special: f32) -> bool {
    roll < 0.55 * special
}

/// `Zombie.finalizeSpawn`: `nextFloat() < specialMultiplier * 0.1`.
pub(super) fn zombie_spawn_can_break_doors(roll: f32, special: f32) -> bool {
    roll < special * 0.1
}

/// `Zombie.finalizeSpawn`: шанс 0.05 — занять существующую курицу.
pub(super) fn chicken_jockey_existing_roll(roll: f32) -> bool {
    roll < 0.05
}

/// `Zombie.finalizeSpawn`: шанс 0.05 (если первая проверка не прошла) —
/// создать новую курицу-наездника (`EntitySpawnReason.JOCKEY`).
pub(super) fn chicken_jockey_new_roll(roll: f32) -> bool {
    roll < 0.05
}

/// Пересечение `zombie.getBoundingBox().inflate(5, 3, 5)` с рамкой курицы.
pub(super) fn zombie_reaches_chicken(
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

/// Скорость предмета из `Entity.spawnAtLocation` (конструктор `ItemEntity`).
pub(super) fn popped() -> [f64; 3] {
    let drift = || rand::random::<f64>() * 0.2 - 0.1;
    [drift(), 0.2, drift()]
}

/// `Mob.getEquipmentSlotForItem`: слот для поднятого предмета; без
/// `equippable` это рука, конская броня и сёдла мобу не лезут.
pub(super) fn pickup_slot(equip: Option<&str>) -> Option<usize> {
    // Индексы — позиции `EQUIPMENT_SLOTS`, а не сетевые id: 0 mainhand,
    // 1 offhand, 2 feet, 3 legs, 4 chest, 5 head.
    match equip {
        Some("head") => Some(5),
        Some("chest") => Some(4),
        Some("legs") => Some(3),
        Some("feet") => Some(2),
        Some("offhand") => Some(1),
        Some("mainhand") | None => Some(0),
        Some(_) => None,
    }
}

/// Чем поднятый предмет сравнивается с надетым (`Mob.canReplaceCurrentItem`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Gear {
    /// `#…_preferred_weapons` вида.
    pub preferred: bool,
    pub attack: f32,
    pub armor: f32,
    pub toughness: f32,
    pub enchantments: usize,
    pub damage: i32,
    pub named: bool,
    /// Проклятие несъёмности.
    pub bound: bool,
}

/// `Mob.canReplaceCurrentItem`: в руке — любимое оружие и урон, на теле —
/// броня и её твёрдость, при равенстве `canReplaceEqualItem`.
pub(super) fn pickup_better(slot: usize, new: Gear, old: Option<Gear>) -> bool {
    let Some(old) = old else {
        return true;
    };
    let equal = if new.enchantments != old.enchantments {
        new.enchantments > old.enchantments
    } else if new.damage != old.damage {
        new.damage < old.damage
    } else {
        new.named && !old.named
    };
    match slot {
        0 if new.preferred != old.preferred => new.preferred,
        0 if new.attack != old.attack => new.attack > old.attack,
        0 => equal,
        1 => false,
        _ if old.bound => false,
        _ if new.armor != old.armor => new.armor > old.armor,
        _ if new.toughness != old.toughness => new.toughness > old.toughness,
        _ => equal,
    }
}

/// `Turtle.BABY_ON_LAND_SELECTOR`: детёныш черепахи не в воде.
pub(super) fn turtle_baby_on_land(m: &Mob) -> bool {
    m.species == Species::Turtle && m.is_baby() && !m.in_water
}

/// `Spider.SpiderEffectsGroupData.setRandomEffect`: `nextInt(5)`, 0–1 speed.
pub(super) fn spider_effect(roll: u32) -> &'static str {
    match roll % 5 {
        0 | 1 => "minecraft:speed",
        2 => "minecraft:strength",
        3 => "minecraft:regeneration",
        _ => "minecraft:invisibility",
    }
}

/// `Zombie.hurtServer`: смещение подкрепления — 7..40 блоков со знаком
/// `nextInt(-1, 1)`.
pub(super) fn reinforcement_offset(roll: u32, sign: u32) -> i32 {
    (7 + (roll % 34) as i32) * ((sign % 3) as i32 - 1)
}

/// `reinforcement_caller_charge`/`reinforcement_callee_charge`: −0.05.
pub(super) fn reinforcement_chance_after_spawn(chance: f64) -> f64 {
    (chance - 0.05).max(0.0)
}

/// `Mob.burnUndead`: шлем в слоте головы теряет `wear` прочности.
/// `None` — шлема нет или он не дамагабельный; `Some(broken)` — износ прошёл.
pub(super) fn wear_sun_helmet(m: &mut Mob, wear: i32, max: i32) -> Option<bool> {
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
pub(super) fn bucket_of(species: Species) -> Option<(&'static str, &'static str)> {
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
pub(super) fn zombie_villager_conversion_time(roll: i32) -> i32 {
    3600 + roll.rem_euclid(2401)
}

/// Ванильные цели моба для `MobGoals`: `список номер флаги идёт ключ`
/// (0 — `goalSelector`, 1 — `targetSelector`), снятые пропущены. `?` — цели
/// вида живут не в селекторах, показать нечего.
pub(super) fn mob_goal_lines(m: &mb::Mob) -> String {
    if mb::goals::brained(m.species) {
        return String::new();
    }
    let lists = [&m.goals, &m.targets];
    if lists.iter().all(|l| l.goals.is_empty()) {
        return "?".into();
    }
    let mut out = String::new();
    for (list, selector) in lists.into_iter().enumerate() {
        for (at, g) in selector.goals.iter().enumerate() {
            if !g.removed {
                out.push_str(&format!(
                    "{list} {at} {} {} {}\n",
                    g.goal.flags(),
                    u8::from(g.running),
                    mb::goals::key(&g.goal, m.species),
                ));
            }
        }
    }
    out
}

/// `PathResult`: `next reached count`, затем узлы `x y z` по строке.
pub(super) fn mob_path_reply(path: &crate::mobs::path::Path) -> String {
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
pub(super) fn no_fx_fastpath() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("CHUNKWAKE_NO_FX_FASTPATH").as_deref() == Ok("1"))
}

std::thread_local! {
    /// Метка настройки моба, которого сейчас создаёт плагин (`World.spawn`).
    pub(super) static SPAWN_INIT: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Моб и то, что о нём уже знают клиенты.
#[derive(Clone)]
pub(in crate::play) struct MobEntry {
    pub mob: Mob,
    /// Добыча выпала (`LivingEntity.die` роняет её сразу, а не через 20 тиков).
    pub looted: bool,
    /// Последние `DATA_EFFECT_PARTICLES`/`DATA_EFFECT_AMBIENCE_ID`.
    pub(super) effect_meta: EffectLook,
    /// Разосланные активные эффекты `(id, amplifier, flags)`.
    pub(super) sent_effects: Vec<(i32, u8, u8)>,
    /// Последние разосланные здоровье, «детёныш», шерсть и имя.
    pub(super) sent_basics: Basics,
    /// Последняя разосланная позиция (квантованная) и повороты.
    pub(in crate::play) sent: [i64; 3],
    pub(super) sent_rot: (f32, f32, f32),
    /// `ServerEntity.wasOnGround`: что клиенты знают о земле под мобом.
    pub(super) sent_ground: bool,
    pub(super) moves: u32,
    /// Убит игроком: лут с `killed_by_player` и опыт.
    /// Тип урона добивающего удара (`minecraft:arrow`, `minecraft:trident`, ...).
    pub(in crate::play) killer_damage: Option<&'static str>,
    pub(in crate::play) killer: Option<(Uuid, i32)>,
    /// Убит взрывом заряженного крипера: при дропе `charged_creeper/*`
    /// выдаётся голова вида.
    pub(in crate::play) charged_creeper_kill: bool,
    /// `CreatureSpawnEvent.SpawnReason`, с которой моб появился (`Paper.SpawnReason`).
    pub(in crate::play) spawn_reason: Option<Box<str>>,
    pub(in crate::play) environment: crate::environment::State,
    /// Рамка задевает нить, большой капельник или скалк-сенсор.
    pub(in crate::play) trigger: bool,
    /// Среда на конец прошлого тика: место, счётчик правок мира и снимок.
    /// Стоящего моба не щупают заново, пока вокруг ничего не меняли.
    pub(super) seen: Option<([f64; 3], u64, crate::environment::View)>,
    /// Транспорт моба (лодка): позицию и поворот задаёт он (`rideTick`).
    pub(in crate::play) vehicle: Option<i32>,
    /// Порядок в `Passengers` не зависит от порядка обхода хеш-таблицы.
    pub(in crate::play) vehicle_seat: u8,
    /// Поза плавания, о которой знает клиент.
    pub(super) swims: bool,
    /// `LivingEntity.updateInvisibilityStatus`: на мобе невидимость.
    pub(in crate::play) unseen: bool,
    /// Игрок-наездник на этом мобе (`rideTick`); для верблюда это переднее место.
    pub(in crate::play) rider: Option<(Uuid, i32)>,
    /// Остальные игроки за передним: один на верблюде, трое на счастливом
    /// гасте. У прочих мобов пусто.
    pub(in crate::play) rear_riders: Vec<(Uuid, i32)>,
    pub(in crate::play) fall: f64,
    /// Пройденный путь: когда звучит следующий шаг.
    pub(super) stride: mb::steps::Stride,
    /// Клиентам разослан флаг «агрессивен» (зомби с поднятыми руками).
    pub(super) aggressive: bool,
    /// Разосланные поля вида: набухание крипера, лазание паука, лук скелета.
    pub(super) meta: MobMeta,
    /// scoreboard-теги (`Tags`).
    pub(in crate::play) tags: Vec<String>,
    /// PersistentDataContainer (`BukkitValues`).
    pub(in crate::play) pdc: Option<chunkwake_world::nbt::Compound>,
    /// Имя с оформлением, свечение и прочие поля `Entity`; пусто — по умолчанию.
    pub(in crate::play) shared: Option<Box<shared::Shared>>,
}

/// Синхронизируемые поля вида (`SynchedEntityData`), которые меняет тик.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct MobMeta {
    /// `MushroomCow.DATA_TYPE`: 1 — brown.
    pub(super) mooshroom_brown: bool,
    pub(super) swell_dir: i32,
    /// `Bat.DATA_ID_FLAGS` (16), бит 1 — висит.
    pub(super) bat_resting: bool,
    pub(super) powered: bool,
    pub(super) ignited: bool,
    pub(super) climbing: bool,
    pub(super) using_item: bool,
    pub(super) cube_size: i32,
    /// `CopperGolem` `DATA_WEATHER_STATE` (id состояния окисления).
    pub(super) weather: i32,
    /// `CopperGolem` `DATA_COPPER_GOLEM_STATE` (задача, пока всегда IDLE).
    pub(super) golem: i32,
    /// `Pufferfish.PUFF_STATE`.
    pub(super) puff: i32,
    /// `TropicalFish.DATA_ID_TYPE_VARIANT`.
    pub(super) tropical: i32,
    /// Кролик, аксолотль, лосось: номер варианта.
    pub(super) breed: u8,
    /// `EnderDragon.DATA_PHASE` (индекс 16).
    pub(super) dragon_phase: u8,
    /// `Axolotl.DATA_PLAYING_DEAD` (индекс 19).
    pub(super) axolotl_dead: bool,
    /// `AbstractChestedHorse.DATA_ID_CHEST` (индекс 19).
    pub(super) donkey_chested: bool,
    /// `Blaze.DATA_FLAGS_ID` (индекс 16, бит 1 — заряд).
    pub(super) blaze_charged: bool,
    /// `Guardian.DATA_ID_ATTACK_TARGET` (индекс 17).
    pub(super) guardian_target: i32,
    /// `TamableAnimal.DATA_FLAGS_ID`: 1 — сидит, 4 — приручён.
    pub(super) tame_flags: u8,
    /// `TamableAnimal.DATA_OWNERUUID_ID`.
    pub(super) owner: Option<u128>,
    /// `Enderman.DATA_CARRY_STATE`.
    pub(super) carried_block: Option<i32>,
    /// `Enderman.DATA_CREEPY` и `DATA_STARED_AT`: рот открыт и крик от взгляда.
    pub(super) enderman_mood: (bool, bool),
    /// `Ghast.DATA_IS_CHARGING`.
    pub(super) ghast_charging: bool,
    /// `HappyGhast.IS_LEASH_HOLDER` и `STAYS_STILL`.
    pub(super) ghast_holds: bool,
    pub(super) ghast_still: bool,
    /// `Phantom.DATA_SIZE` (`ID_SIZE`, индекс 16).
    pub(super) phantom_size: i32,
    /// `Shulker.DATA_ATTACH_FACE_ID`/`DATA_PEEK_ID`/`DATA_COLOR_ID`.
    pub(super) shulker_attach: u8,
    pub(super) shulker_peek: u8,
    pub(super) shulker_color: u8,
    /// `Creaking.CAN_MOVE`/`IS_ACTIVE`.
    pub(super) creaking_can_move: bool,
    pub(super) creaking_active: bool,
    pub(super) glow_dark: i32,
    pub(super) creaking_home: Option<[i32; 3]>,
    /// `Bogged.DATA_SHEARED`.
    pub(super) sheared: bool,
    /// `SnowGolem.DATA_PUMPKIN_ID` (16, BYTE, бит 16).
    pub(super) snow_pumpkin: bool,
    /// `IronGolem.DATA_FLAGS_ID` (16, BYTE, бит 1 — создан игроком).
    pub(super) iron_golem_created: bool,
    /// `Raider.IS_CELEBRATING` (16, BOOLEAN).
    pub(super) raider_celebrating: bool,
    /// `SpellcasterIllager.DATA_SPELL_CASTING_ID` (17, BYTE): id заклинания.
    pub(super) spell_casting: u8,
    /// `Witch.DATA_USING_ITEM` (17 после флага Raider — пьёт зелье).
    pub(super) witch_using_item: bool,
    /// `Skeleton.DATA_STRAY_CONVERSION_ID` (16): идёт превращение в зимогора.
    pub(super) stray_converting: bool,
    /// `Zombie.DATA_DROWNED_CONVERSION_ID` (18): идёт превращение в утопленника.
    pub(super) drowned_converting: bool,
    /// `Zombie.DATA_FROSTBITE_CONVERSION_ID` (19): замерзает в рыхлом снегу.
    pub(super) frostbite_converting: bool,
    /// `ZombieVillager.DATA_CONVERTING_ID` (20): идёт излечение.
    pub(super) villager_converting: bool,
    /// `Entity.DATA_POSE` (Breeze).
    pub(super) pose: u8,
    /// `PolarBear.DATA_STANDING_ID`: встаёт на задние лапы с целью.
    pub(super) polar_bear_standing: bool,
    /// `Armadillo.ARMADILLO_STATE`.
    pub(super) armadillo_state: u8,
    /// `Ocelot.DATA_TRUSTING`.
    pub(super) ocelot_trusting: bool,
    /// `Fox.DATA_TYPE_ID`/`DATA_FLAGS_ID`/`DATA_TRUSTED_ID_0/1`.
    pub(super) fox_variant: u8,
    pub(super) fox_flags: u8,
    /// `Bee.DATA_FLAGS_ID`: кувырок 2, ужалила 4, в пыльце 8.
    pub(super) bee_flags: u8,
    /// `NeutralMob.isAngry`: у злых пчёл и волков своя текстура.
    pub(super) angry: bool,
    pub(super) fox_trusted: [Option<u128>; 2],
    /// `Goat.DATA_IS_SCREAMING_GOAT`/`DATA_HAS_LEFT_HORN`/`DATA_HAS_RIGHT_HORN`.
    pub(super) goat_screaming: bool,
    pub(super) goat_left_horn: bool,
    pub(super) goat_right_horn: bool,
    /// `Panda`: счётчики, гены и флаги.
    pub(super) bear_standing: bool,
    pub(super) panda_unhappy: i32,
    pub(super) panda_sneeze: i32,
    pub(super) panda_eat: i32,
    pub(super) panda_main_gene: u8,
    pub(super) panda_hidden_gene: u8,
    pub(super) panda_flags: u8,
    /// `Frog`: вариант и цель языка.
    pub(super) frog_variant: u8,
    pub(super) frog_tongue_target: i32,
    /// `Sniffer`: состояние и тик дропа семени.
    pub(super) sniffer_state: u8,
    pub(super) sniffer_seed_tick: i32,
    /// `Strider`: ускорение и удушье.
    pub(super) strider_boost: i32,
    pub(super) strider_suffocating: bool,
    /// `Turtle.HAS_EGG`/`LAYING_EGG`.
    pub(super) turtle_has_egg: bool,
    pub(super) turtle_laying: bool,
    /// `Allay.DATA_DANCING`/`DATA_CAN_DUPLICATE`.
    pub(super) allay_dancing: bool,
    pub(super) allay_can_duplicate: bool,
    /// `Tadpole.AGE_LOCKED`.
    pub(super) age_locked: bool,
    /// `Camel.DASH`/`LAST_POSE_CHANGE_TICK`.
    pub(super) camel_dash: bool,
    pub(super) camel_last_pose_tick: i64,
    /// `AbstractHorse.DATA_ID_FLAGS` (18) и `Horse.DATA_ID_TYPE_VARIANT` (19).
    pub(super) horse_flags: u8,
    pub(super) horse_variant: i32,
    /// `Llama.DATA_STRENGTH_ID` (20) и `DATA_VARIANT_ID` (21).
    pub(super) llama_strength: u8,
    pub(super) llama_variant: u8,
    /// `Cat.DATA_VARIANT_ID` (20), `IS_LYING` (21), `RELAX_STATE_ONE` (22),
    /// `DATA_COLLAR_COLOR` (23), `DATA_SOUND_VARIANT_ID` (24).
    pub(super) cat_variant: u8,
    pub(super) cat_sound_variant: u8,
    pub(super) cat_collar: u8,
    pub(super) cat_lying: bool,
    pub(super) cat_relaxed: bool,
    /// `Wolf.DATA_COLLAR_COLOR` (21), `DATA_VARIANT_ID` (23),
    /// `DATA_SOUND_VARIANT_ID` (24).
    pub(super) wolf_collar: u8,
    pub(super) wolf_begging: bool,
    pub(super) vex_charging: bool,
    pub(super) wolf_variant: u8,
    pub(super) nautilus_warm: bool,
    pub(super) nautilus_dash: bool,
    pub(super) wolf_sound_variant: u8,
    /// `Parrot.DATA_VARIANT_ID` (20, INT).
    pub(super) parrot_variant: u8,
    /// `Cow.DATA_VARIANT_ID`/`DATA_SOUND_VARIANT_ID` (18/19).
    pub(super) cow_variant: u8,
    pub(super) cow_sound_variant: u8,
    /// `Pig.DATA_VARIANT_ID`/`DATA_SOUND_VARIANT_ID` (19/20).
    pub(super) pig_variant: u8,
    pub(super) pig_sound_variant: u8,
    /// `Warden.CLIENT_ANGER_LEVEL` (16, INT).
    pub(super) warden_anger: i32,
    /// `Chicken.DATA_VARIANT_ID`/`DATA_SOUND_VARIANT_ID` (18/19).
    pub(super) chicken_variant: u8,
    pub(super) chicken_sound_variant: u8,
    /// `SulfurCube.MAX_FUSE` (19): длина фитиля, `-1` — не взведён.
    pub(super) sulfur_fuse: i32,
    /// `SulfurCube.FROM_BUCKET` (20).
    pub(super) sulfur_bucket: bool,
    /// `Bucketable.fromBucket` рыбы, головастика и аксолотля.
    pub(super) bucket: bool,
    /// `EndCrystal`: луч (8) и подставка (9).
    pub(super) crystal_beam: Option<[i32; 3]>,
    pub(super) crystal_bottom: bool,
    pub(super) piglin_dancing: bool,
    pub(super) crossbow_charging: bool,
    pub(super) wither_invul: i32,
    /// `DATA_TARGET_A..C`: номера сущностей.
    pub(super) wither_targets: [i32; 3],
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
            breed: 0,
            dragon_phase: crate::mobs::DRAGON_HOVERING,
            bat_resting: false,
            axolotl_dead: false,
            donkey_chested: false,
            blaze_charged: false,
            guardian_target: 0,
            tame_flags: 0,
            owner: None,
            carried_block: None,
            enderman_mood: (false, false),
            ghast_charging: false,
            ghast_holds: false,
            ghast_still: false,
            phantom_size: 0,
            shulker_attach: 0,
            shulker_peek: 0,
            shulker_color: 16,
            creaking_can_move: true,
            creaking_active: false,
            glow_dark: 0,
            creaking_home: None,
            sheared: false,
            snow_pumpkin: true,
            iron_golem_created: false,
            raider_celebrating: false,
            spell_casting: 0,
            witch_using_item: false,
            stray_converting: false,
            drowned_converting: false,
            frostbite_converting: false,
            villager_converting: false,
            pose: 0,
            polar_bear_standing: false,
            armadillo_state: crate::mobs::ARMADILLO_IDLE,
            ocelot_trusting: false,
            fox_variant: crate::mobs::FOX_RED,
            fox_flags: 0,
            bee_flags: 0,
            angry: false,
            fox_trusted: [None, None],
            goat_screaming: false,
            goat_left_horn: true,
            goat_right_horn: true,
            bear_standing: false,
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
            wolf_begging: false,
            vex_charging: false,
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
            bucket: false,
            crystal_beam: None,
            crystal_bottom: true,
            piglin_dancing: false,
            crossbow_charging: false,
            wither_invul: 0,
            wither_targets: [0; 3],
        }
    }
}

#[chunkwake_units::own_unit]
impl MobMeta {
    /// `DATA_ANGER_END_TIME`: клиент лишь сравнивает его со временем мира, а
    /// срок злого моба ваниль двигает каждый тик — шлём «навсегда» и «никогда».
    fn anger_end(&self) -> i64 {
        if self.angry { i64::MAX } else { -1 }
    }

    pub(super) fn of(m: &Mob) -> Self {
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
            breed: match m.species {
                Species::Rabbit => m.rabbit_variant,
                Species::Axolotl => m.axolotl_variant,
                Species::Salmon => m.salmon_size,
                _ => 0,
            },
            dragon_phase: m.dragon_phase,
            bat_resting: m.bat_resting,
            axolotl_dead: m.axolotl_play_dead > 0,
            donkey_chested: m.chested,
            blaze_charged: m.blaze_charged,
            guardian_target: m.guardian_target_id,
            tame_flags: u8::from(m.sitting) | (u8::from(m.tamed) << 2),
            owner: m.owner,
            carried_block: m.carried_block,
            enderman_mood: (m.target.is_some(), m.enderman_stared),
            ghast_charging: m.ghast_charging,
            ghast_holds: m.is_quad_leash_holder(),
            ghast_still: m.stays_still(),
            phantom_size: m.phantom_size,
            shulker_attach: m.shulker_attach,
            shulker_peek: m.shulker_peek,
            shulker_color: m.shulker_color,
            creaking_can_move: !m.creaking_observed,
            creaking_active: m.target.is_some(),
            glow_dark: m.glow_dark,
            creaking_home: m.creaking_home,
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
            frostbite_converting: m.freezing_conversion >= 0,
            villager_converting: m.conversion_time > 0,
            pose: m.pose,
            polar_bear_standing: m.target.is_some(),
            armadillo_state: m.armadillo_state,
            ocelot_trusting: m.ocelot_trusting,
            fox_variant: m.fox_variant,
            fox_flags: m.fox_flags,
            bee_flags: u8::from(m.bee.rolling) << 1
                | u8::from(m.has_stung) << 2
                | u8::from(m.has_nectar) << 3,
            angry: m.anger_time > 0,
            fox_trusted: m.fox_trusted,
            goat_screaming: m.goat_screaming,
            goat_left_horn: m.goat_left_horn,
            goat_right_horn: m.goat_right_horn,
            bear_standing: m.bear_standing,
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
                | (u8::from(m.horse_standing || m.horse_rearing > 0) * 32)
                | (u8::from(m.horse_mouth > 0) * 64),
            horse_variant: i32::from(m.horse_variant) | (i32::from(m.horse_markings) << 8),
            llama_strength: m.llama_strength,
            llama_variant: m.llama_variant,
            cat_variant: m.cat_variant,
            cat_sound_variant: m.cat_sound_variant,
            cat_collar: m.cat_collar,
            cat_lying: m.cat_lying,
            cat_relaxed: m.cat_relaxed,
            wolf_collar: m.wolf_collar,
            wolf_begging: m.wolf_begging,
            vex_charging: m.vex_charging,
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
            bucket: m.from_bucket,
            crystal_beam: m.crystal_beam,
            crystal_bottom: !m.crystal_no_bottom,
            piglin_dancing: m.piglin_dancing,
            crossbow_charging: m.crossbow_charging,
            wither_invul: m.wither_invul,
            wither_targets: m.wither_target_ids,
        }
    }

    /// Поля, отличные от `old` (`None` — все значимые для вида).
    pub(super) fn fields(self, species: Species, old: Option<Self>) -> Vec<(u8, play::Meta)> {
        use play::Meta;
        let mut out = Vec::new();
        let changed = |f: fn(&Self) -> bool| old.is_none_or(|o| f(&o) != f(&self));
        // `DATA_LIVING_ENTITY_FLAGS`: бит 1 — тянет лук или арбалет, замахнулся
        // трезубцем. У кристалла Края поле 8 своё.
        if species != Species::EndCrystal
            && old.map_or(self.using_item, |m| m.using_item != self.using_item)
        {
            out.push((8, Meta::Byte(u8::from(self.using_item))));
        }
        // `Pillager.IS_CHARGING_CROSSBOW`: 17 после флага Raider.
        if species == Species::Pillager
            && old.map_or(self.crossbow_charging, |m| {
                m.crossbow_charging != self.crossbow_charging
            })
        {
            out.push((17, Meta::Bool(self.crossbow_charging)));
        }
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
            // и `DATA_FROSTBITE_CONVERSION_ID` (19).
            Species::Zombie | Species::Husk | Species::Drowned | Species::Frostbite => {
                if old.is_none_or(|m| m.drowned_converting != self.drowned_converting) {
                    out.push((18, Meta::Bool(self.drowned_converting)));
                }
                if old.is_none_or(|m| m.frostbite_converting != self.frostbite_converting) {
                    out.push((19, Meta::Bool(self.frostbite_converting)));
                }
            }
            // `ZombieVillager.DATA_CONVERTING_ID` (20): после полей `Zombie`
            // 16–19. Профессию (21) добавляет `villager_data_fields`.
            Species::ZombieVillager
                if old.is_none_or(|m| m.villager_converting != self.villager_converting) =>
            {
                out.push((20, Meta::Bool(self.villager_converting)));
            }
            // `Skeleton.DATA_STRAY_CONVERSION_ID` (16) и
            // `LivingEntity.DATA_LIVING_ENTITY_FLAGS`: 1 — тянет предмет.
            Species::Skeleton => {
                if old.is_none_or(|m| m.stray_converting != self.stray_converting) {
                    out.push((16, Meta::Bool(self.stray_converting)));
                }
            }
            Species::EndCrystal => {
                if old.map_or(self.crystal_beam.is_some(), |m| {
                    m.crystal_beam != self.crystal_beam
                }) {
                    out.push((8, Meta::OptBlockPos(self.crystal_beam)));
                }
                if old.map_or(!self.crystal_bottom, |m| {
                    m.crystal_bottom != self.crystal_bottom
                }) {
                    out.push((9, Meta::Bool(self.crystal_bottom)));
                }
            }
            // `Piglin.DATA_IS_CHARGING_CROSSBOW` (18) и `DATA_IS_DANCING` (19).
            Species::Piglin => {
                if old.map_or(self.crossbow_charging, |m| {
                    m.crossbow_charging != self.crossbow_charging
                }) {
                    out.push((18, Meta::Bool(self.crossbow_charging)));
                }
                if old.map_or(self.piglin_dancing, |m| {
                    m.piglin_dancing != self.piglin_dancing
                }) {
                    out.push((19, Meta::Bool(self.piglin_dancing)));
                }
            }
            // `WitherBoss`: цели голов — 16..18, `DATA_ID_INV` — 19.
            Species::Wither => {
                let (heads, charge) =
                    old.map_or(([0; 3], 0), |m| (m.wither_targets, m.wither_invul));
                for (i, (&now, was)) in self.wither_targets.iter().zip(heads).enumerate() {
                    if now != was {
                        out.push((16 + i as u8, Meta::Int(now)));
                    }
                }
                if self.wither_invul != charge {
                    out.push((19, Meta::Int(self.wither_invul)));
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
            Species::Cod if old.is_none_or(|m| m.bucket != self.bucket) => {
                out.push((16, Meta::Bool(self.bucket)));
            }
            // `Pufferfish.PUFF_STATE`: 17 после `AbstractFish.FROM_BUCKET` (16) —
            // рыбы не `AgeableMob`.
            Species::Pufferfish if old.is_none_or(|m| m.puff != self.puff) => {
                out.push((17, Meta::Int(self.puff)));
            }
            // `TropicalFish.DATA_ID_TYPE_VARIANT`: тоже 17.
            Species::TropicalFish if old.is_none_or(|m| m.tropical != self.tropical) => {
                out.push((17, Meta::Int(self.tropical)));
            }
            // `EnderDragon.DATA_PHASE`: 16 после полей `Mob`.
            Species::EnderDragon if old.is_none_or(|m| m.dragon_phase != self.dragon_phase) => {
                out.push((16, Meta::Int(i32::from(self.dragon_phase))));
            }
            // `Salmon.DATA_TYPE`: тоже 17.
            Species::Salmon if old.is_none_or(|m| m.breed != self.breed) => {
                out.push((17, Meta::Int(self.breed.into())));
            }
            // `Rabbit.DATA_TYPE_ID`: 18 после `AgeableMob` (16–17).
            Species::Rabbit if old.is_none_or(|m| m.breed != self.breed) => {
                out.push((18, Meta::Int(self.breed.into())));
            }
            // `Axolotl`: `DATA_VARIANT` (18) и `DATA_PLAYING_DEAD` (19).
            Species::Axolotl => {
                if old.is_none_or(|m| m.breed != self.breed) {
                    out.push((18, Meta::Int(self.breed.into())));
                }
                if old.is_none_or(|m| m.axolotl_dead != self.axolotl_dead) {
                    out.push((19, Meta::Bool(self.axolotl_dead)));
                }
                // `Axolotl.FROM_BUCKET`.
                if old.is_none_or(|m| m.bucket != self.bucket) {
                    out.push((20, Meta::Bool(self.bucket)));
                }
            }
            // `Blaze.DATA_FLAGS_ID`: 16, байт 1 — `isCharged`.
            Species::Blaze if old.is_none_or(|m| m.blaze_charged != self.blaze_charged) => {
                out.push((16, Meta::Byte(u8::from(self.blaze_charged))));
            }
            // `Vex.DATA_FLAGS_ID`: 16, бит 1 — рывок.
            Species::Vex if changed(|m| m.vex_charging) => {
                out.push((16, Meta::Byte(u8::from(self.vex_charging))));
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
                if old.is_none_or(|m| m.owner != self.owner) {
                    out.push((19, Meta::OptUuid(self.owner)));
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
                if old.is_none_or(|m| m.owner != self.owner) {
                    out.push((19, Meta::OptUuid(self.owner)));
                }
                if changed(|m| m.wolf_begging) {
                    out.push((20, Meta::Bool(self.wolf_begging)));
                }
                if old.is_none_or(|m| m.wolf_collar != self.wolf_collar) {
                    out.push((21, Meta::Int(i32::from(self.wolf_collar))));
                }
                if changed(|m| m.angry) {
                    out.push((22, Meta::VarLong(self.anger_end())));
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
                if old.is_none_or(|m| m.owner != self.owner) {
                    out.push((19, Meta::OptUuid(self.owner)));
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
                if old.is_none_or(|m| m.owner != self.owner) {
                    out.push((19, Meta::OptUuid(self.owner)));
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
            // `Pig`: 18 — boost time (INT), вариант — 19 (PIG_VARIANT/28),
            // звуковой вариант — 20 (PIG_SOUND_VARIANT/29).
            Species::Pig => {
                if old.map_or(0, |m| m.strider_boost) != self.strider_boost {
                    out.push((18, Meta::Int(self.strider_boost)));
                }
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
            // `DATA_STARED_AT` (18) идёт до 17: клиент кричит на смену 17.
            Species::Enderman => {
                if old.is_none_or(|m| m.carried_block != self.carried_block) {
                    out.push((16, Meta::OptBlockState(self.carried_block)));
                }
                let (creepy, stared) = self.enderman_mood;
                let was = old.map(|m| m.enderman_mood);
                if was.is_none_or(|w| w.1 != stared) {
                    out.push((18, Meta::Bool(stared)));
                }
                if was.is_none_or(|w| w.0 != creepy) {
                    out.push((17, Meta::Bool(creepy)));
                }
            }
            Species::Bat if old.is_none_or(|m| m.bat_resting != self.bat_resting) => {
                out.push((16, Meta::Byte(u8::from(self.bat_resting))));
            }
            // `Ghast.DATA_IS_CHARGING`: 16 после полей `Mob`.
            Species::Ghast if old.is_none_or(|m| m.ghast_charging != self.ghast_charging) => {
                out.push((16, Meta::Bool(self.ghast_charging)));
            }
            // `HappyGhast`: 18 и 19 после полей `AgeableMob`.
            Species::HappyGhast => {
                if changed(|m| m.ghast_holds) {
                    out.push((18, Meta::Bool(self.ghast_holds)));
                }
                if changed(|m| m.ghast_still) {
                    out.push((19, Meta::Bool(self.ghast_still)));
                }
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
            Species::Bee => {
                if old.is_none_or(|m| m.bee_flags != self.bee_flags) {
                    out.push((18, Meta::Byte(self.bee_flags)));
                }
                if changed(|m| m.angry) {
                    out.push((19, Meta::VarLong(self.anger_end())));
                }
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
            // `PolarBear.DATA_STANDING_ID`.
            Species::PolarBear if old.is_none_or(|m| m.bear_standing != self.bear_standing) => {
                out.push((18, Meta::Bool(self.bear_standing)));
            }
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
            // `Frog`: вариант (18, FROG_VARIANT/27) и цель языка
            // (19, OPTIONAL_UNSIGNED_INT/19: 0 — нет, иначе id+1).
            Species::Frog => {
                if old.is_none_or(|m| m.pose != self.pose) {
                    out.push((6, Meta::Pose(self.pose)));
                }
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
                if old.and_then(|m| m.creaking_home) != self.creaking_home {
                    out.push((19, Meta::OptBlockPos(self.creaking_home)));
                }
            }
            Species::GlowSquid if old.map_or(0, |m| m.glow_dark) != self.glow_dark => {
                out.push((18, Meta::Int(self.glow_dark)));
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

#[chunkwake_units::own_unit]
impl MobEntry {
    pub(in crate::play) fn set_vehicle(&mut self, vehicle: Option<i32>) {
        self.vehicle = vehicle;
        self.vehicle_seat = 0;
        self.mob.passenger = vehicle.is_some();
    }

    /// Игроки верхом, от переднего к заднему.
    pub(in crate::play) fn players(&self) -> impl Iterator<Item = (Uuid, i32)> + '_ {
        self.rider.iter().chain(&self.rear_riders).copied()
    }

    pub(super) fn seat_player(&mut self, rider: (Uuid, i32)) {
        if self.rider.is_none() {
            self.rider = Some(rider);
        } else {
            self.rear_riders.push(rider);
        }
    }

    /// Слез игрок: задние пересаживаются вперёд. `false` — он тут не сидел.
    pub(super) fn unseat_player(&mut self, uuid: Uuid) -> bool {
        if self.rider.is_some_and(|r| r.0 == uuid) {
            self.rider = (!self.rear_riders.is_empty()).then(|| self.rear_riders.remove(0));
            return true;
        }
        let before = self.rear_riders.len();
        self.rear_riders.retain(|r| r.0 != uuid);
        self.rear_riders.len() != before
    }

    pub(super) fn player_seat(&self, mobs: &FastMap<i32, MobEntry>, id: i32) -> Option<usize> {
        let species = self.mob.species;
        let seat = self.players().count();
        let capacity = mob_seats(species);
        if seat >= capacity {
            return None;
        }
        if species.is_nautilus() || matches!(species, Species::CamelHusk | Species::HappyGhast) {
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

    pub(super) fn saved(mob: Mob, c: &Compound) -> Self {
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
        entry.spawn_reason = c
            .get("Paper.SpawnReason")
            .and_then(Tag::as_str)
            .map(Into::into);
        entry.set_shared(shared::Shared::from_nbt(c));
        let num = |key: &str| c.get(key).and_then(entities::tag_num);
        let env = &mut entry.environment;
        env.burning = num("Fire").map_or(0, |v| v.max(0.0) as u32);
        env.frozen = num("TicksFrozen").map_or(0, |v| v.max(0.0) as u32);
        if let Some(air) = num("Air") {
            env.air = air as i32;
        }
        entry.mob.on_fire = env.burning > 0;
        entry.fall = num("fall_distance").map_or(0.0, |v| v.max(0.0));
        // Умиравший при сохранении доигрывает смерть; лут уже выпал.
        if entry.mob.health <= 0.0 {
            entry.mob.death_time = num("DeathTime").map_or(1, |v| (v as u16).max(1));
            entry.looted = true;
        }
        entry
    }

    /// Общие поля и то, что из них читает сам моб.
    pub(in crate::play) fn set_shared(&mut self, mut shared: shared::Shared) {
        // Гаст и шалкер невесомы сами по себе: это не флаг `NoGravity`.
        if Mob::new(self.mob.species, [0.0; 3], 0).no_gravity {
            shared.no_gravity = false;
        } else {
            self.mob.no_gravity = shared.no_gravity;
        }
        self.mob.silent = shared.silent;
        self.mob.immune = shared.invulnerable;
        self.shared = (shared != shared::Shared::default()).then(|| Box::new(shared));
    }

    /// Здоровье для пакета; помнит, что его уже разослали.
    pub(super) fn note_health(&mut self) -> Option<f32> {
        self.sent_basics.health = self.mob.synced_health();
        self.sent_basics.health
    }

    pub(super) fn health_packet(&mut self, ids: i32, id: i32) -> Vec<u8> {
        play::mob_data(ids, id, self.note_health(), None, None, None)
    }

    /// `SynchedEntityData.packDirty`: только то, что сменилось.
    pub(super) fn basics_packet(&mut self, ids: i32, id: i32) -> Option<Vec<u8>> {
        let now = Basics::of(&self.mob);
        let old = std::mem::replace(&mut self.sent_basics, now.clone());
        if old == now || now.health.is_none() {
            return None;
        }
        let name = (now.name.as_ref())
            .filter(|_| old.name != now.name)
            .map(|n| serde_json::json!({ "text": n }));
        Some(play::mob_data(
            ids,
            id,
            now.health.filter(|_| old.health != now.health),
            now.baby.filter(|_| old.baby != now.baby),
            now.wool.filter(|_| old.wool != now.wool),
            name.as_ref(),
        ))
    }

    pub(in crate::play) fn shared_bits(&self) -> u8 {
        self.shared.as_ref().map_or(0, |s| s.bits())
            | u8::from(self.mob.swims) << 4
            | u8::from(self.unseen) << 5
    }

    /// `setPersistent(false)`: моб не пишется в сохранение.
    pub(super) fn transient(&self) -> bool {
        self.shared.as_ref().is_some_and(|s| s.transient)
    }

    pub(super) fn new(mob: Mob) -> Self {
        let sent_effects = mob
            .effects
            .iter()
            .map(|fx| (fx.id, fx.amplifier, fx.flags()))
            .collect();
        let max_air = mob.species.max_air();
        Self {
            meta: MobMeta::of(&mob),
            sent: play::quantize(mob.pos),
            sent_rot: (mob.yaw, mob.pitch, mob.head_yaw),
            sent_ground: false,
            sent_basics: Basics::of(&mob),
            mob,
            moves: 0,
            looted: false,
            killer: None,
            killer_damage: None,
            charged_creeper_kill: false,
            spawn_reason: None,
            environment: crate::environment::State {
                air: max_air,
                max_air,
                ..Default::default()
            },
            seen: None,
            trigger: false,
            vehicle: None,
            vehicle_seat: 0,
            swims: false,
            unseen: false,
            rider: None,
            rear_riders: Vec::new(),
            fall: 0.0,
            stride: mb::steps::Stride::default(),
            aggressive: false,
            effect_meta: (Vec::new(), false),
            sent_effects,
            tags: Vec::new(),
            pdc: None,
            shared: None,
        }
    }

    /// `Entity.positionRider` для моба: позиция и поворот из лодки.
    /// `true` — клиентам нужен новый `teleport_entity`.
    pub(in crate::play) fn ride_to(&mut self, pos: [f64; 3], yaw: f32) -> bool {
        self.mob.pos = pos;
        self.mob.vel = [0.0; 3];
        self.mob.on_ground = false;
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

/// Экипировка сущности для триггеров: слот, имя предмета, прочность.
pub(in crate::play) type MobEquipment = Vec<(&'static str, String, i32)>;

pub(super) fn mob_chunk(pos: [f64; 3]) -> (i32, i32) {
    ((pos[0].floor() as i32) >> 4, (pos[2].floor() as i32) >> 4)
}
/// Поля, которые есть почти у каждого моба (`mob_data`).
#[derive(Clone, Default, PartialEq)]
pub(super) struct Basics {
    pub health: Option<f32>,
    /// Флаг 16 — у `AgeableMob` и зомби; у крипера и паука там свои поля.
    pub baby: Option<bool>,
    pub wool: Option<u8>,
    pub name: Option<String>,
}

#[own_unit]
impl Basics {
    pub(super) fn of(m: &Mob) -> Self {
        let ageable = m.species.is_ageable() || m.species.is_zombie_like();
        Self {
            health: m.synced_health(),
            baby: ageable.then_some(m.is_baby()),
            wool: (m.species == Species::Sheep).then_some(m.color | u8::from(m.sheared) << 4),
            name: m.custom_name.clone(),
        }
    }
}
