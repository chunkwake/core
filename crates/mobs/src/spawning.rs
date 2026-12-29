//! Появление и исчезновение.

use super::*;

/// Лимит категории (`NaturalSpawner.SpawnState.canSpawnForCategoryGlobal`):
/// `лимит × чанки / 289`.
pub fn mob_cap(limit: u32, spawnable_chunks: usize) -> usize {
    limit as usize * spawnable_chunks / MOB_CAP_CHUNKS as usize
}

/// Чанков для лимита (`DistanceManager.getNaturalSpawnChunkCount`): счётчик
/// `naturalSpawnChunkCounter` — `FixedPlayerDistanceChunkTracker` радиуса 8,
/// то есть квадрат 17×17 вокруг чанка каждого игрока, без повторов. От
/// дальности симуляции не зависит: один игрок всегда даёт 289 чанков и полный
/// лимит, хотя спавн идёт только в чанках симуляции.
pub fn spawn_cap_chunks(players: &[(i32, i32)]) -> usize {
    // Один игрок — обычный случай, и ответ у него всегда один.
    if let [_] = players {
        return 17 * 17;
    }
    let mut chunks = rustc_hash::FxHashSet::default();
    for &(cx, cz) in players {
        for dx in -8..=8 {
            for dz in -8..=8 {
                chunks.insert((cx + dx, cz + dz));
            }
        }
    }
    chunks.len()
}

/// `PatrollingMonster.canBeLeader`: ведьма и разоритель капитанами не бывают.
pub fn can_be_patrol_leader(s: Species) -> bool {
    s.is_raider() && !matches!(s, Species::Witch | Species::Ravager)
}

/// Зловещее знамя: имя `block.minecraft.ominous_banner` в `item_name`
/// (у старых миров — в `custom_name`).
pub fn ominous_banner_stack(stack: &crate::Stack) -> bool {
    let extra = chunkwake_protocol::components::get(stack.extra);
    [&extra.item_name, &extra.custom_name]
        .into_iter()
        .flatten()
        .any(|name| name.contains("block.minecraft.ominous_banner"))
}

/// `CreakingHeartBlockEntity.updateCreakingState`: без брёвен и без защитника
/// сердце `uprooted`; иначе по времени суток `awake`/`dormant`
/// (`CreakingHeartState.AWAKE` в `blocks.json` — именно `awake`).
pub fn creaking_heart_state(logs: bool, protected: bool, awake: bool) -> &'static str {
    if !logs && !protected {
        "uprooted"
    } else if awake {
        "awake"
    } else {
        "dormant"
    }
}

/// Что `Mob.checkDespawn` знает о мобе снаружи его полей.
#[derive(Clone, Copy, Debug, Default)]
pub struct DespawnCtx {
    /// `Entity.isPassenger`: едет на ком-то или в чём-то.
    pub passenger: bool,
    /// `Raider.getCurrentRaid() != null`: числится в идущем рейде.
    pub in_raid: bool,
}

/// `Mob.requiresCustomPersistence` с переопределениями видов: наездник,
/// моб на поводке, разбойник рейда, эндермен с блоком. Ведро
/// (`Bucketable.fromBucket`) ставит `persistenceRequired`, поэтому
/// отдельной проверки ему не нужно.
pub fn requires_custom_persistence(m: &Mob, ctx: DespawnCtx) -> bool {
    ctx.passenger
        || (m.species.is_nautilus() && m.tamed)
        || m.leash.is_some()
        || (ctx.in_raid && m.species.is_raider())
        || (m.species == Species::Enderman && m.carried_block.is_some())
        // `AbstractFish`/`Axolotl`/`SulfurCube.requiresCustomPersistence`.
        || m.from_bucket
        || (m.species == Species::SulfurCube && (m.sulfur.from_bucket || m.body_armor.is_some()))
}

/// `Mob.removeWhenFarAway(d2)` с переопределениями видов.
pub fn remove_when_far_away(m: &Mob, ctx: DespawnCtx) -> bool {
    match m.species {
        // `AbstractFish`/`Axolotl`: `!fromBucket() && !hasCustomName()`.
        Species::Cod
        | Species::Salmon
        | Species::TropicalFish
        | Species::Pufferfish
        | Species::Axolotl => !m.from_bucket && m.custom_name.is_none(),
        // `Cat`: бродячая кошка уходит, проживши 2400 тиков.
        Species::Cat => !m.tamed && m.tick_count > 2400,
        // `ZombieVillager`: не во время лечения и не торговавший.
        Species::ZombieVillager => m.conversion_time <= 0 && m.villager_xp == 0,
        // Переопределяют `true` поверх `Animal`.
        Species::ZombieHorse | Species::Hoglin => true,
        // `AbstractNautilus`, `CamelHusk`: тоже `true`.
        Species::Nautilus | Species::ZombieNautilus | Species::CamelHusk => true,
        // `Ocelot`: доверяющий, названный или на поводке остаётся.
        Species::Ocelot => !m.ocelot_trusting && m.tick_count > 2400 && m.custom_name.is_none(),
        // `Allay` и `Warden`: никогда.
        Species::Allay | Species::Warden => false,
        // `Animal` и `AbstractGolem`: никогда (курица-жокей не ставится).
        s if s.stays_far() => false,
        // `Raider`: в рейде держится; `PatrollingMonster`: патрульный
        // уходит только дальше 128 блоков (`!patrolling || d2 > 16384`,
        // дальняя проверка идёт отдельно в `check_despawn`).
        s if s.is_raider() => !ctx.in_raid && !m.patrolling,
        _ => true,
    }
}

/// `EntityType.isAllowedInPeaceful`: `notInPeaceful` стоит у всех монстров,
/// кроме зомби-лошади, шалкера, пиглина, дракона и пары новых видов.
pub fn allowed_in_peaceful(species: Species) -> bool {
    !species.is_monster()
        || matches!(
            species,
            Species::ZombieHorse
                | Species::Shulker
                | Species::Piglin
                | Species::EnderDragon
                | Species::SulfurCube
        )
}

/// `Mob.checkDespawn`. `nearest` — квадрат расстояния до ближайшего игрока
/// (`None` — игроков нет, тогда ничего не делаем), `r` — `nextInt(800)`
/// как доля [0, 1). `true` — убрать моба.
///
/// Как в ванили, имя само по себе моба не держит: держит
/// `persistenceRequired`, который ставит бирка (`NameTagItem`), а у рыб и
/// аксолотлей — `removeWhenFarAway`.
pub fn check_despawn(
    m: &mut Mob,
    ctx: DespawnCtx,
    nearest: Option<f64>,
    peaceful: bool,
    r: f64,
) -> bool {
    match m.species {
        // `EnderDragon.checkDespawn` пуст; кристалл Края и манекен — не `Mob`.
        Species::EnderDragon | Species::EndCrystal | Species::Mannequin => return false,
        // `WitherBoss.checkDespawn`: только мирная сложность.
        Species::Wither => {
            if peaceful {
                return true;
            }
            m.no_action = 0;
            return false;
        }
        _ => {}
    }
    if peaceful && !allowed_in_peaceful(m.species) {
        return true;
    }
    // Остающийся навсегда моб без игрока рядом тоже бездельничает.
    let stays = m.persistent || requires_custom_persistence(m, ctx);
    let Some(d2) = nearest else {
        return false;
    };
    let despawn = m.species.category().despawn_distance();
    let far_patrol = m.patrolling && m.species.is_raider() && !ctx.in_raid && d2 > 16384.0;
    if !stays && d2 > despawn * despawn && (far_patrol || remove_when_far_away(m, ctx)) {
        return true;
    }
    let keep = NO_DESPAWN_DISTANCE * NO_DESPAWN_DISTANCE;
    if !stays
        && m.no_action > IDLE_DESPAWN_TICKS
        && r < 1.0 / 800.0
        && d2 > keep
        && remove_when_far_away(m, ctx)
    {
        return true;
    }
    if d2 < keep {
        m.no_action = 0;
    }
    false
}

// --- Естественный спавн ----------------------------------------------------

/// Строка `spawns_by_category` биома: вид (`None` — его пока нет в сервере),
/// вес и размер группы.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpawnEntry {
    pub species: Option<Species>,
    pub weight: u32,
    pub min: u32,
    pub max: u32,
}

/// `StructureSpawnOverride`: список мобов структуры и рамка, по которой он
/// действует (`piece` — по куску, `full` — по всему старту).
#[derive(Clone, Debug)]
pub struct StructureSpawn {
    pub full_box: bool,
    pub entries: Vec<SpawnEntry>,
}

/// Первая структура в точке, у которой есть `spawn_overrides` этой категории
/// (`ChunkGenerator.getMobsAt` перебирает структуры старта).
pub fn structure_spawn_for<'a>(
    piece_names: &std::collections::HashSet<String>,
    full_names: &std::collections::HashSet<String>,
    spawns: &'a std::collections::HashMap<
        String,
        std::collections::HashMap<String, StructureSpawn>,
    >,
    cat: Category,
) -> Option<&'a StructureSpawn> {
    piece_names.iter().chain(full_names).find_map(|name| {
        let spawn = spawns
            .get(name)
            .and_then(|by_category| by_category.get(cat.key()))?;
        let inside = if spawn.full_box {
            full_names.contains(name)
        } else {
            piece_names.contains(name)
        };
        inside.then_some(spawn)
    })
}

/// Взвешенный выбор (`WeightedList.getRandom`). Неизвестный вид остаётся в
/// весах: его доля просто не спавнится, а доля зомби остаётся ванильной.
pub fn pick_entry(entries: &[SpawnEntry], r: f64) -> Option<SpawnEntry> {
    let total: u32 = entries.iter().map(|e| e.weight).sum();
    if total == 0 {
        return None;
    }
    let mut pick = ((r * f64::from(total)).floor() as u32).min(total - 1);
    for e in entries {
        if pick < e.weight {
            return Some(*e);
        }
        pick -= e.weight;
    }
    None
}

/// Максимум мобов за один заход в чанк (`Mob.getMaxSpawnClusterSize`).
pub const MAX_CLUSTER: u32 = 4;

/// `PotentialCalculator`: накопленный заряд мобов за цикл спавна.
#[derive(Clone, Debug, Default)]
pub struct SpawnPotential {
    pub(super) charges: Vec<([i32; 3], f64)>,
}

#[chunkwake_units::own_unit]
impl SpawnPotential {
    /// `PotentialCalculator.getPotentialEnergyChange` (заряд моба — множитель).
    pub fn energy(&self, pos: [i32; 3], charge: f64) -> f64 {
        if charge == 0.0 {
            return 0.0;
        }
        let mut sum = 0.0;
        for &(other, value) in &self.charges {
            let d = dist_sqr(other, pos);
            if d == 0.0 {
                return f64::INFINITY;
            }
            sum += value / d.sqrt();
        }
        sum * charge
    }

    pub fn add(&mut self, pos: [i32; 3], charge: f64) {
        if charge != 0.0 {
            self.charges.push((pos, charge));
        }
    }
}

pub(super) fn dist_sqr(a: [i32; 3], b: [i32; 3]) -> f64 {
    let dx = f64::from(a[0] - b[0]);
    let dy = f64::from(a[1] - b[1]);
    let dz = f64::from(a[2] - b[2]);
    dx * dx + dy * dy + dz * dz
}

/// `ChunkMap.playerIsCloseEnoughForSpawning`: центр чанка и строго меньше
/// 128² по XZ. Игроки без `collects` (наблюдатели, мёртвые) не попадают.
pub fn players_near_chunk(players: &[[f64; 3]], (cx, cz): (i32, i32)) -> Vec<usize> {
    let (x, z) = (f64::from(cx * 16 + 8), f64::from(cz * 16 + 8));
    players
        .iter()
        .enumerate()
        .filter(|(_, p)| (p[0] - x).powi(2) + (p[2] - z).powi(2) < 16384.0)
        .map(|(i, _)| i)
        .collect()
}

/// `LocalMobCapCalculator.MobCounts.canSpawn`: хотя бы у одного nearby-игрока
/// счётчик категории меньше `MobCategory.maxInstancesPerChunk`.
pub fn local_cap_allows(counts: &[u32], max: u32) -> bool {
    counts.iter().any(|&c| c < max)
}

/// `NaturalSpawner.spawnCategoryForPosition`: три группы от точки `start`,
/// в каждой до `ceil(4·r)` шагов со сдвигом `nextInt(6) − nextInt(6)` по X и Z;
/// вид выбирается на первом подходящем шаге, и тогда число шагов становится
/// размером группы. Всего не больше [`MAX_CLUSTER`].
///
/// `nearest(pos)` — квадрат расстояния до ближайшего игрока от центра клетки
/// (`None` — игроков нет), `fits(вид, pos, d2)` — все проверки места: дальность
/// от игроков и точки спавна, опора, свободное место, свет. Возвращает, кого
/// и где поставить.
pub fn spawn_packs(
    start: [i32; 3],
    entries: &[SpawnEntry],
    override_at: &mut dyn FnMut([i32; 3]) -> Option<Vec<SpawnEntry>>,
    nearest: &mut dyn FnMut([i32; 3]) -> Option<f64>,
    fits: &mut dyn FnMut(Species, [i32; 3], f64) -> bool,
    rand: &mut dyn FnMut() -> f64,
) -> Vec<(Species, [i32; 3], bool)> {
    let mut out = Vec::new();
    let next_int = |rand: &mut dyn FnMut() -> f64, n: u32| {
        ((rand() * f64::from(n)).floor() as i32).min(n as i32 - 1)
    };
    for _ in 0..3 {
        let (mut x, mut z) = (start[0], start[2]);
        // Первый моб группы — взрослый (`AgeableMobGroupData.groupSize == 0`).
        let mut first = true;
        let mut chosen: Option<SpawnEntry> = None;
        let mut steps = (rand() * 4.0).ceil() as u32;
        let mut q = 0;
        while q < steps {
            q += 1;
            x += next_int(rand, 6) - next_int(rand, 6);
            z += next_int(rand, 6) - next_int(rand, 6);
            let pos = [x, start[1], z];
            let Some(d2) = nearest(pos) else {
                continue;
            };
            // `isRightDistanceToPlayerAndSpawnPoint`.
            if d2 <= MIN_SPAWN_DISTANCE * MIN_SPAWN_DISTANCE {
                continue;
            }
            let entry = match chosen {
                Some(e) => e,
                None => {
                    // `ChunkGenerator.getMobsAt` считается в этой точке:
                    // структура может начаться уже внутри пакета.
                    let overridden = override_at(pos);
                    let list = overridden.as_deref().unwrap_or(entries);
                    let Some(e) = pick_entry(list, rand()) else {
                        break;
                    };
                    chosen = Some(e);
                    steps = e.min + next_int(rand, 1 + e.max.saturating_sub(e.min)).max(0) as u32;
                    e
                }
            };
            // Вид, которого в сервере нет: группа пропадает целиком.
            let Some(species) = entry.species else {
                break;
            };
            // `isValidSpawnPostitionForType`: исчезающие не дальше 128 блоков.
            let despawn = species.category().despawn_distance();
            if species.category().despawns() && d2 > despawn * despawn {
                continue;
            }
            if !fits(species, pos, d2) {
                continue;
            }
            out.push((species, pos, first));
            first = false;
            if out.len() as u32 >= MAX_CLUSTER {
                return out;
            }
        }
    }
    out
}

/// Пусто ли место под рамку моба `w × h` с ногами в `feet` (`Level.noCollision`
/// для `EntityType.getSpawnAABB`). `shape` — коробки блока в долях клетки.
pub fn box_free<'r>(
    feet: [f64; 3],
    w: f64,
    h: f64,
    shape: &dyn Fn([i32; 3]) -> &'r [[f64; 6]],
) -> bool {
    let half = w / 2.0;
    let lo = [feet[0] - half, feet[1], feet[2] - half];
    let hi = [feet[0] + half, feet[1] + h, feet[2] + half];
    let cell = |v: f64| v.floor() as i32;
    for x in cell(lo[0])..=cell(hi[0] - EPS) {
        for y in cell(lo[1]) - 1..=cell(hi[1] - EPS) {
            for z in cell(lo[2])..=cell(hi[2] - EPS) {
                for b in shape([x, y, z]) {
                    if b[3] + f64::from(x) > lo[0] + EPS
                        && b[0] + f64::from(x) < hi[0] - EPS
                        && b[4] + f64::from(y) > lo[1] + EPS
                        && b[1] + f64::from(y) < hi[1] - EPS
                        && b[5] + f64::from(z) > lo[2] + EPS
                        && b[2] + f64::from(z) < hi[2] - EPS
                    {
                        return false;
                    }
                }
            }
        }
    }
    true
}

/// Верхняя грань блока прочна целиком (`isFaceSturdy(UP)`): есть коробка,
/// закрывающая всю клетку по X и Z и доходящая до верха.
pub fn sturdy_top(boxes: &[[f64; 6]]) -> bool {
    boxes.iter().any(|b| {
        b[0] <= EPS && b[2] <= EPS && b[3] >= 1.0 - EPS && b[5] >= 1.0 - EPS && b[4] >= 1.0 - EPS
    })
}

/// Полный куб коллизии (`isCollisionShapeFullBlock`).
pub fn full_block(boxes: &[[f64; 6]]) -> bool {
    boxes.iter().any(|b| {
        b[0] <= EPS
            && b[1] <= EPS
            && b[2] <= EPS
            && b[3] >= 1.0 - EPS
            && b[4] >= 1.0 - EPS
            && b[5] >= 1.0 - EPS
    })
}

/// Блоки, на которых не спавнится никто из наших мобов (`isValidSpawn` =
/// `never` или только для особых видов: лёд — белые медведи, листва —
/// оцелоты и попугаи, магма — огнестойкие).
pub fn spawn_floor_forbidden(name: &str) -> bool {
    let n = name.strip_prefix("minecraft:").unwrap_or(name);
    matches!(
        n,
        "bedrock"
            | "barrier"
            | "magma_block"
            | "ice"
            | "frosted_ice"
            | "brittle_ice"
            | "beacon"
            | "glowstone"
            | "sea_lantern"
            | "shroomlight"
            | "honey_block"
            | "scaffolding"
    ) || n.ends_with("glass")
        || n.ends_with("copper_grate")
        || n.ends_with("froglight")
        || n.ends_with("leaves")
}

/// `BlockState.isValidSpawn` для вида: обычный блок — прочный верх, лёд —
/// белые медведи, листва — оцелоты и попугаи, магма — огнестойкие.
pub fn spawn_floor_ok(species: Species, name: &str, boxes: &[[f64; 6]]) -> bool {
    let n = name.strip_prefix("minecraft:").unwrap_or(name);
    match n {
        "soul_sand" | "mud" | "carved_pumpkin" | "jack_o_lantern" | "redstone_lamp" => true,
        "ice" | "frosted_ice" | "brittle_ice" => species == Species::PolarBear,
        "magma_block" => species.info().fire_immune,
        _ if n.ends_with("leaves") => matches!(species, Species::Ocelot | Species::Parrot),
        _ => sturdy_top(boxes) && !spawn_floor_forbidden(name),
    }
}

/// `SpawnPlacementTypes.NO_RESTRICTIONS` у животных: опора не проверяется.
pub fn spawns_anywhere(species: Species) -> bool {
    matches!(
        species,
        Species::Fox | Species::Panda | Species::TraderLlama
    )
}

/// Правила вида спрашивают темноту (`checkMonsterSpawnRules`).
pub fn spawns_in_dark(species: Species) -> bool {
    species.category() == Category::Monster
        && !matches!(
            species,
            Species::Slime
                | Species::MagmaCube
                | Species::SulfurCube
                | Species::Blaze
                | Species::Breeze
                | Species::Zoglin
                | Species::Endermite
                | Species::Silverfish
                | Species::Ghast
                | Species::Piglin
                | Species::Hoglin
                | Species::ZombifiedPiglin
        )
}

/// `EntityType.isBlockDangerous` с учётом огнестойкости и `immuneTo` вида,
/// плюс `#prevent_mob_spawning_inside`.
pub fn spawn_cell_bad(species: Species, name: &str) -> bool {
    let n = name.strip_prefix("minecraft:").unwrap_or(name);
    let immune = match species {
        Species::Fox => n == "sweet_berry_bush",
        Species::PolarBear | Species::SnowGolem | Species::Stray => n == "powder_snow",
        Species::Wither | Species::WitherSkeleton => n == "wither_rose",
        _ => false,
    } || species.info().fire_immune
        && (n.ends_with("fire") || matches!(n, "lava" | "magma_block"));
    !immune && spawn_cell_forbidden(name)
}

/// Опасные для обычного моба блоки в месте спавна (`EntityType.isBlockDangerous`)
/// и запрещающие спавн внутри (`#prevents_mob_spawning_inside` — рельсы).
pub fn spawn_cell_forbidden(name: &str) -> bool {
    let n = name.strip_prefix("minecraft:").unwrap_or(name);
    matches!(
        n,
        "fire"
            | "soul_fire"
            | "lava"
            | "magma_block"
            | "sweet_berry_bush"
            | "wither_rose"
            | "powder_snow"
            | "cactus"
    ) || n.ends_with("campfire")
        || n.ends_with("rail")
}
