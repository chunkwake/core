//! Бой с драконом Края и кристаллы.

use super::*;

/// `EnderDragonFight.DRAGON_SPAWN_Y` над началом Края: сюда же бьют лучи.
const SKY: [i32; 3] = [0, 128, 0];
/// Игроки этого радиуса вокруг [`SKY`] участвуют в бою.
const FIGHT_RANGE: f64 = 192.0;
/// `ARENA_SIZE_CHUNKS`.
pub(super) const ARENA: i32 = 8;
/// `MAX_TICKS_BEFORE_DRAGON_RESPAWN`.
const DRAGON_LOST: i32 = 1200;
/// `setPlayBossMusic(true)` и `setCreateWorldFog(true)`.
const BAR_FLAGS: u8 = 2 | 4;

/// `DragonRespawnStage`; `END` — это конец возрождения, отдельно не хранится.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stage {
    Start,
    Preparing,
    Pillars,
    Dragon,
}

/// Стадии и их имена в NBT.
const STAGES: [(Stage, &str); 4] = [
    (Stage::Start, "start"),
    (Stage::Preparing, "preparing_to_summon_pillars"),
    (Stage::Pillars, "summoning_pillars"),
    (Stage::Dragon, "summoning_dragon"),
];

#[own_unit]
impl Stage {
    pub(super) fn name(self) -> &'static str {
        STAGES[self as usize].1
    }

    pub(super) fn parse(name: &str) -> Option<Self> {
        STAGES.iter().find(|s| s.1 == name).map(|s| s.0)
    }
}

/// `EnderDragonFight`: бой у выходного портала Края.
#[derive(Debug)]
pub(super) struct DragonFight {
    /// `needsStateScanning`: мир ещё не осмотрен.
    pub(super) scan: bool,
    /// `dragonKilled`.
    pub(super) killed: bool,
    /// `hasPreviouslyKilledDragon`: драконье яйцо только за первое убийство.
    pub(super) has_previously_killed: bool,
    pub(super) stage: Option<Stage>,
    pub(super) stage_time: i32,
    /// `dragonUUID`: чужой дракон из `/summon` боя не касается.
    pub(super) dragon: Option<u128>,
    pub(super) portal: Option<[i32; 3]>,
    /// Номера ещё не открытых шлюзов; берутся с конца.
    pub(super) gateways: Vec<i32>,
    pub(super) respawn_crystals: Vec<u128>,
    /// `aliveCrystals`: целые кристаллы на шипах.
    pub(super) alive: i32,
    /// Состояние есть что писать: Край уже видел бой.
    pub(super) known: bool,
    pub(super) unseen: i32,
    pub(super) crystal_scan: i32,
    pub(super) player_scan: i32,
    pub(super) players: FastSet<Uuid>,
    pub(super) bar: Uuid,
    pub(super) bar_players: FastSet<Uuid>,
    pub(super) bar_progress: f32,
    pub(super) bar_name: Option<String>,
}

impl Default for DragonFight {
    fn default() -> Self {
        Self {
            scan: true,
            killed: false,
            has_previously_killed: false,
            stage: None,
            stage_time: 0,
            dragon: None,
            portal: None,
            gateways: Vec::new(),
            respawn_crystals: Vec::new(),
            alive: 0,
            known: false,
            unseen: 0,
            crystal_scan: 0,
            player_scan: 20,
            players: FastSet::default(),
            bar: Uuid::from_u128(rand::random()),
            bar_players: FastSet::default(),
            bar_progress: 1.0,
            bar_name: None,
        }
    }
}

/// `EnderDragonFight.CODEC`.
pub(super) fn dragon_fight_nbt(f: &DragonFight) -> Compound {
    let uuid = |v: u128| Tag::IntArray((0..4).map(|i| (v >> (96 - 32 * i)) as i32).collect());
    let mut c = Compound::from([
        ("needs_state_scanning".into(), Tag::Byte(f.scan.into())),
        ("dragon_killed".into(), Tag::Byte(f.killed.into())),
        (
            "previously_killed".into(),
            Tag::Byte(f.has_previously_killed.into()),
        ),
        ("respawn_time".into(), Tag::Int(f.stage_time)),
        (
            "gateways".into(),
            Tag::List(f.gateways.iter().map(|&g| Tag::Int(g)).collect()),
        ),
    ]);
    if let Some(stage) = f.stage {
        c.insert("respawn_stage".into(), Tag::String(stage.name().into()));
    }
    if let Some(dragon) = f.dragon {
        c.insert("dragon_uuid".into(), uuid(dragon));
    }
    if let Some(at) = f.portal {
        c.insert("exit_portal_location".into(), Tag::IntArray(at.to_vec()));
    }
    if !f.respawn_crystals.is_empty() {
        let list = f.respawn_crystals.iter().map(|&u| uuid(u)).collect();
        c.insert("respawn_crystals".into(), Tag::List(list));
    }
    c
}

pub(super) fn parse_dragon_fight(c: &Compound) -> DragonFight {
    let flag = |key: &str, or: bool| c.get(key).and_then(Tag::as_i64).map_or(or, |v| v != 0);
    let uuid = |t: &Tag| {
        let v = t.as_int_array().filter(|v| v.len() == 4)?;
        Some(v.iter().fold(0, |all, &n| all << 32 | u128::from(n as u32)))
    };
    let list = |key: &str| match c.get(key) {
        Some(Tag::List(l)) => l.as_slice(),
        _ => &[],
    };
    let mut gateways: Vec<i32> = list("gateways")
        .iter()
        .filter_map(|t| t.as_i64().map(|v| v as i32))
        .collect();
    // Список чисел NBT может лежать и массивом.
    if let Some(v) = c.get("gateways").and_then(Tag::as_int_array) {
        gateways = v.to_vec();
    }
    DragonFight {
        scan: flag("needs_state_scanning", true),
        killed: flag("dragon_killed", false),
        has_previously_killed: flag("previously_killed", false),
        stage: match c.get("respawn_stage") {
            Some(Tag::String(s)) => Stage::parse(s),
            _ => None,
        },
        stage_time: c.get("respawn_time").and_then(Tag::as_i64).unwrap_or(0) as i32,
        dragon: c.get("dragon_uuid").and_then(uuid),
        portal: c
            .get("exit_portal_location")
            .and_then(Tag::as_int_array)
            .and_then(|v| <[i32; 3]>::try_from(v).ok()),
        gateways,
        respawn_crystals: list("respawn_crystals").iter().filter_map(uuid).collect(),
        known: true,
        ..DragonFight::default()
    }
}

/// Место шлюза номер `n`: кольцо радиуса 96 на высоте 75.
pub(super) fn gateway_place(n: i32) -> [i32; 3] {
    let a = 2.0 * (-std::f64::consts::PI + std::f64::consts::PI / 20.0 * f64::from(n));
    let at = |v: f64| (96.0 * v).floor() as i32;
    [at(a.cos()), 75, at(a.sin())]
}

/// Кристаллы на десяти шипах Края (`EndSpikeFeature`): центр шипа +0.5,
/// высота шипа +1.
pub(super) fn end_crystal_positions(seed: i64) -> Vec<[f64; 3]> {
    chunkwake_worldgen::feature::end::spikes_for_seed(seed)
        .into_iter()
        .map(|spike| {
            [
                f64::from(spike.center_x) + 0.5,
                f64::from(spike.height + 1),
                f64::from(spike.center_z) + 0.5,
            ]
        })
        .collect()
}

#[own_unit]
impl PlayPlan {
    /// Кристалл из `/summon` или от плагина: возрождение он не начинает.
    pub(crate) fn summon_end_crystal(&self, pos: [f64; 3]) -> Option<i32> {
        self.spawn_mob_with(
            crate::mobs::Species::EndCrystal,
            pos,
            0.0,
            false,
            Some("COMMAND"),
            |m| {
                m.no_gravity = true;
                m.no_ai = true;
                m.persistent = true;
            },
        )
    }

    /// `EndCrystalItem.useOn`: кристалл на обсидиан/бедрок. Когда в Крае
    /// вокруг центра стоят четыре кристалла, начинается возрождение дракона.
    pub(super) fn spawn_end_crystal(&self, pos: [i32; 3]) -> Option<i32> {
        let id = self.spawn_mob_with(
            crate::mobs::Species::EndCrystal,
            [
                f64::from(pos[0]) + 0.5,
                f64::from(pos[1]),
                f64::from(pos[2]) + 0.5,
            ],
            0.0,
            false,
            Some("TRIGGERED"),
            |m| {
                m.no_gravity = true;
                m.no_ai = true;
                m.persistent = true;
                m.crystal_no_bottom = true;
            },
        )?;
        self.try_respawn_dragon();
        Some(id)
    }

    /// `EndCrystal.hurtServer`: разбитый кристалл исчезает сразу и взрывается
    /// силой 6, если его разбил не взрыв. Дракона, которого он лечил, это
    /// ранит на 10 (`EnderDragon.onCrystalDestroyed`).
    pub(super) fn burst_crystals(&self) {
        let broken: Vec<_> = self
            .sim()
            .mobs
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, e)| {
                e.mob.species == crate::mobs::Species::EndCrystal && e.mob.death_time > 0
            })
            .map(|(&id, e)| {
                let by = e.mob.last_hurt_by.map(|h| h.0);
                (id, e.mob.uuid, e.mob.pos, e.mob.last_damage_kind, by)
            })
            .collect();
        for (id, uuid, pos, kind, by) in broken {
            let vandal = self.crystal_vandal(pos, by);
            self.remove_entity(id);
            // `EnderDragonFight.onCrystalDestroyed`: кристалл возрождения
            // срывает его, остальные злят дракона боя.
            let fight = (self.active_dim() == Dimension::End).then(|| {
                let f = self.dragon_fight.lock().unwrap();
                let breaks = f.stage.is_some() && f.respawn_crystals.contains(&uuid);
                (breaks, f.dragon)
            });
            if let Some((true, _)) = fight {
                self.abort_respawn();
            } else if let Some((_, dragon)) = fight {
                self.count_crystals();
                let mut mobs = self.sim().mobs.lock().unwrap();
                let dragon = mobs
                    .values_mut()
                    .find(|d| Some(d.mob.uuid) == dragon && d.mob.alive());
                if let Some(d) = dragon {
                    // `EnderDragon.onCrystalDestroyed`: больно только от того
                    // кристалла, который его лечил.
                    if d.mob.dragon_crystal == Some(id) {
                        d.mob.dragon_head_hit = true;
                        let _ = crate::mobs::hurt(
                            &mut d.mob,
                            10.0,
                            crate::mobs::Source::at(pos, None).kind("minecraft:explosion"),
                            0.0,
                        );
                    }
                    // `DragonHoldingPatternPhase.onCrystalDestroyed`.
                    if let Some(mind) = &mut d.mob.dragon {
                        mind.provoked = vandal;
                    }
                }
            }
            // `EndCrystal.kill` (`/kill`) убирает кристалл без взрыва.
            if kind.contains("explosion") || kind == "minecraft:generic_kill" {
                continue;
            }
            let token =
                self.blast_token(|| entity_events::mob_token(id, crate::mobs::Species::EndCrystal));
            if let Some((power, fire)) = self.prime_explosion(&token, 6.0, false) {
                entity_events::as_exploder(token, fire, || {
                    // `damageSources().explosion(кристалл, обидчик)`.
                    let kind = by.map(|_| Cause::Typed("minecraft:player_explosion"));
                    let who = by.map(|by| (by, false));
                    self.explode_full(
                        pos, power, false, fire, None, None, who, true, kind, None, None,
                    );
                });
            }
        }
    }

    /// `EnderDragonFight.tryRespawn`: дракон убит, и у портала стоят четыре
    /// кристалла — по одному в трёх блоках с каждой стороны.
    pub(super) fn try_respawn_dragon(&self) {
        if self.active_dim() != Dimension::End || !self.may_respawn_dragon() {
            return;
        }
        let known = self.dragon_fight.lock().unwrap().portal;
        let [x, y, z] = match known.or_else(|| self.find_exit_portal()) {
            Some(at) => {
                self.dragon_fight.lock().unwrap().portal = Some(at);
                at
            }
            None => self.spawn_exit_portal(true),
        };
        let all = self.end_crystals();
        let mut chosen = Vec::new();
        for (dx, dz) in [(0, -3), (3, 0), (0, 3), (-3, 0)] {
            let cell = [x + dx, y + 1, z + dz];
            let before = chosen.len();
            chosen.extend(all.iter().filter(|c| in_cell(c.2, cell)).map(|c| c.1));
            if chosen.len() == before {
                return;
            }
        }
        self.respawn_dragon(chosen);
    }

    pub(super) fn may_respawn_dragon(&self) -> bool {
        let fight = self.dragon_fight.lock().unwrap();
        fight.killed && fight.stage.is_none()
    }

    /// `EnderDragonFight.respawnDragon`: портал гаснет, стадии пошли.
    pub(super) fn respawn_dragon(&self, crystals: Vec<u128>) -> bool {
        if !self.may_respawn_dragon() {
            return false;
        }
        let bedrock = ["minecraft:bedrock", "minecraft:end_portal"];
        let stone = self.survival.block_defaults.get("minecraft:end_stone");
        // Каждая находка гаснет целиком, поэтому повтор конечен.
        for _ in 0..16 {
            let (Some([x, y, z]), Some(&stone)) = (self.find_exit_portal(), stone) else {
                break;
            };
            let mut list = Vec::new();
            for dy in -1..=3 {
                for dx in -3..=3 {
                    for dz in -3..=3 {
                        let at = [x + dx, y + dy, z + dz];
                        let hit = |s| bedrock.contains(&self.state_name(s));
                        if self.block(at).is_some_and(hit) {
                            list.push((at, stone));
                        }
                    }
                }
            }
            self.place_blocks(&list);
        }
        {
            let mut fight = self.dragon_fight.lock().unwrap();
            fight.stage = Some(Stage::Start);
            fight.stage_time = 0;
            fight.respawn_crystals = crystals;
        }
        self.spawn_exit_portal(false);
        true
    }

    /// `EnderDragonFight.abortRespawnSequence`.
    pub(super) fn abort_respawn(&self) {
        {
            let mut fight = self.dragon_fight.lock().unwrap();
            fight.stage = None;
            fight.stage_time = 0;
        }
        self.reset_spike_crystals();
        self.spawn_exit_portal(true);
    }

    /// Кристаллы Края: id, UUID и место.
    pub(super) fn end_crystals(&self) -> Vec<(i32, u128, [f64; 3])> {
        let mobs = self.sim().mobs.lock().unwrap();
        mobs.iter()
            .filter(|(_, e)| e.mob.species == crate::mobs::Species::EndCrystal && e.mob.alive())
            .map(|(&id, e)| (id, e.mob.uuid, e.mob.pos))
            .collect()
    }

    /// Кристаллы над шипами (`EndSpike.getTopBoundingBox`).
    pub(super) fn spike_crystals(&self) -> Vec<(i32, u128, [f64; 3])> {
        let spikes = chunkwake_worldgen::feature::end::spikes_for_seed(self.seed);
        let mut all = self.end_crystals();
        all.retain(|(_, _, p)| {
            spikes.iter().any(|s| {
                let r = f64::from(s.radius) + 1.0;
                (p[0] - f64::from(s.center_x)).abs() < r && (p[2] - f64::from(s.center_z)).abs() < r
            })
        });
        all
    }

    /// `EnderDragonFight.updateCrystalCount`.
    fn count_crystals(&self) {
        let alive = self.spike_crystals().len() as i32;
        let mut fight = self.dragon_fight.lock().unwrap();
        fight.alive = alive;
        fight.crystal_scan = 0;
    }

    /// `EnderDragonFight.resetSpikeCrystals`.
    pub(super) fn reset_spike_crystals(&self) {
        let ids: Vec<i32> = self.spike_crystals().iter().map(|c| c.0).collect();
        let mut mobs = self.sim().mobs.lock().unwrap();
        for id in ids {
            if let Some(e) = mobs.get_mut(&id) {
                e.mob.immune = false;
                e.mob.crystal_beam = None;
            }
        }
    }

    fn aim_crystals(&self, crystals: &[i32], at: Option<[i32; 3]>) {
        let mut mobs = self.sim().mobs.lock().unwrap();
        for id in crystals {
            if let Some(e) = mobs.get_mut(id) {
                e.mob.crystal_beam = at;
            }
        }
    }

    /// `findExitPortal`: колонна бедрока в центре кольца; ответ — уровень кольца.
    pub(super) fn find_exit_portal(&self) -> Option<[i32; 3]> {
        let top = self.motion_blocking_top(0, 0)?;
        let bedrock = |p| {
            self.block(p)
                .is_some_and(|s| self.state_name(s) == "minecraft:bedrock")
        };
        (self.min_y() + 1..=top).rev().find_map(|y| {
            let ring = [[0, 0], [3, 0], [-3, 0], [0, 3], [0, -3], [2, 2], [-2, -2]];
            ring.iter()
                .all(|[x, z]| bedrock([*x, y, *z]))
                .then_some([0, y, 0])
        })
    }

    /// `EnderDragonFight.spawnExitPortal`: место запоминается один раз.
    pub(super) fn spawn_exit_portal(&self, active: bool) -> [i32; 3] {
        let known = self.dragon_fight.lock().unwrap().portal;
        let at = known.unwrap_or_else(|| self.exit_portal_pos());
        self.dragon_fight.lock().unwrap().portal = Some(at);
        self.end_podium(at, active);
        at
    }

    /// `EnderDragonFight.spawnNewGateway`: следующий шлюз по списку.
    pub(super) fn spawn_next_gateway(&self) -> bool {
        self.seed_gateways();
        let next = self.dragon_fight.lock().unwrap().gateways.pop();
        if let Some(n) = next {
            self.spawn_gateway(gateway_place(n));
        }
        next.is_some()
    }

    pub(super) fn spawn_gateway(&self, at: [i32; 3]) {
        self.load_chunk(at[0] >> 4, at[2] >> 4, true);
        self.block_level_event(3000, at);
        let name = "minecraft:end_gateway_delayed";
        commands::place_cmd::grow_feature(self, name, at, rand::random(), true);
    }

    /// `EnderDragonFight.init`: порядок шлюзов от сида. Пустой список после
    /// двадцатого шлюза ваниль при следующем старте наполняет снова.
    fn seed_gateways(&self) {
        let mut fight = self.dragon_fight.lock().unwrap();
        if !fight.known {
            fight.known = true;
            fight.gateways = chunkwake_worldgen::feature::end::gateway_order(self.seed);
        }
    }

    fn dragon_fight_path(world_dir: &std::path::Path) -> std::path::PathBuf {
        world_dir.join("dimensions/minecraft/the_end/data/minecraft/ender_dragon_fight.dat")
    }

    /// Состояние боя пишется вместе с миром, как любой ванильный `SavedData`.
    pub fn save_dragon_fight(&self, data_version: i32) -> Result<(), String> {
        let Some(dir) = self.world_dir.as_deref() else {
            return Ok(());
        };
        let data = {
            let fight = self.dragon_fight.lock().unwrap();
            if !fight.known {
                return Ok(());
            }
            dragon_fight_nbt(&fight)
        };
        let path = Self::dragon_fight_path(dir);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        let root = Compound::from([
            ("data".into(), Tag::Compound(data)),
            ("DataVersion".into(), Tag::Int(data_version)),
        ]);
        chunkwake_world::nbt::write_gzip_file(&path, &root).map_err(|e| e.to_string())
    }

    /// Прочитать состояние боя при старте сервера. Миры прежних версий ядра
    /// хранили только «убит»: их бой осматривается заново.
    pub(super) fn load_dragon_fight(&self, world_dir: &std::path::Path) {
        let read = |path: &std::path::Path| match chunkwake_world::nbt::read_gzip_file(path) {
            Ok(root) => root,
            Err(error) => {
                tracing::warn!("dragon fight {}: {error}", path.display());
                None
            }
        };
        let root = read(&Self::dragon_fight_path(world_dir));
        let mut fight = match root.as_ref().and_then(|r| r.get("data")) {
            Some(Tag::Compound(data)) => parse_dragon_fight(data),
            _ => {
                let old = world_dir.join("data").join("chunkwake_dragon_fight.dat");
                let Some(root) = read(&old) else {
                    return;
                };
                let flag = |key: &str| root.get(key).and_then(Tag::as_i64).unwrap_or(0) != 0;
                DragonFight {
                    scan: !flag("killed"),
                    killed: flag("killed"),
                    has_previously_killed: flag("has_previously_killed"),
                    known: true,
                    ..DragonFight::default()
                }
            }
        };
        if fight.gateways.is_empty() {
            fight.gateways = chunkwake_worldgen::feature::end::gateway_order(self.seed);
        }
        *self.dragon_fight.lock().unwrap() = fight;
    }

    /// `EnderDragonFight.createNewDragon`.
    fn create_dragon(&self) -> bool {
        let at = SKY.map(f64::from);
        let yaw = rand::random::<f32>() * 360.0;
        let kind = crate::mobs::Species::EnderDragon;
        let Some(id) = self.spawn_mob(kind, at, yaw, false, Some("TRIGGERED")) else {
            return false;
        };
        let uuid = self.sim().mobs.lock().unwrap().get_mut(&id).map(|e| {
            e.mob.dragon_phase = crate::mobs::DRAGON_HOLDING;
            e.mob.uuid
        });
        self.dragon_fight.lock().unwrap().dragon = uuid;
        uuid.is_some()
    }

    fn live_dragons(&self) -> Vec<(i32, u128)> {
        let mobs = self.sim().mobs.lock().unwrap();
        mobs.iter()
            .filter(|(_, e)| e.mob.species == crate::mobs::Species::EnderDragon)
            .map(|(&id, e)| (id, e.mob.uuid))
            .collect()
    }

    /// `EnderDragonFight.findOrCreateDragon`.
    fn find_or_create_dragon(&self) {
        match self.live_dragons().first() {
            Some(&(_, uuid)) => self.dragon_fight.lock().unwrap().dragon = Some(uuid),
            None => {
                self.create_dragon();
            }
        }
    }

    /// `EnderDragonFight.scanState`: первый осмотр мира. Кристаллы на шипах в
    /// ванили ставит генерация, у нас — этот же осмотр.
    fn scan_fight(&self) {
        let portal = self.find_exit_portal();
        let active = portal.is_some_and(|[x, y, z]| {
            self.block([x + 1, y, z])
                .is_some_and(|s| self.state_name(s) == "minecraft:end_portal")
        });
        {
            let mut fight = self.dragon_fight.lock().unwrap();
            fight.has_previously_killed = active;
            fight.portal = fight.portal.or(portal);
        }
        if !active && portal.is_none() {
            self.spawn_exit_portal(false);
        }
        let dragon = self.live_dragons().first().copied();
        if let Some((id, _)) = dragon.filter(|_| !active) {
            // Дракон без портала — не из этого боя.
            self.remove_entity(id);
        }
        {
            let mut fight = self.dragon_fight.lock().unwrap();
            fight.dragon = dragon.filter(|_| active).map(|d| d.1);
            fight.killed = active && dragon.is_none();
            fight.scan = false;
        }
        if self.spike_crystals().is_empty() {
            for pos in end_crystal_positions(self.seed) {
                self.spike_crystal(pos, None);
            }
        }
    }

    /// Кристалл на шипе; с лучом — неуязвимый, пока идёт возрождение.
    fn spike_crystal(&self, pos: [f64; 3], beam: Option<[i32; 3]>) {
        let kind = crate::mobs::Species::EndCrystal;
        let yaw = rand::random::<f32>() * 360.0;
        self.spawn_mob_with(kind, pos, yaw, false, Some("STRUCTURE"), |m| {
            m.no_gravity = true;
            m.no_ai = true;
            m.persistent = true;
            m.crystal_beam = beam;
            m.immune = beam.is_some();
        });
    }

    /// Чанки арены: `true` — все в памяти, иначе недостающие встают в очередь.
    fn arena_ready(&self) -> bool {
        let side = -ARENA..=ARENA;
        let missing: Vec<(i32, i32)> = {
            let world = self.dim_state().edited.read().unwrap();
            side.clone()
                .flat_map(|x| side.clone().map(move |z| (x, z)))
                .filter(|c| !world.contains_key(c))
                .collect()
        };
        if missing.is_empty() {
            return true;
        }
        // Не больше восьми за тик: свежий Край ещё и генерируется.
        for &(x, z) in missing.iter().take(8) {
            self.load_chunk(x, z, true);
        }
        false
    }

    /// Держит ли бой этот чанк в памяти (`TicketType.DRAGON`).
    pub(super) fn fight_holds(&self, dim: Dimension) -> bool {
        dim == Dimension::End && !self.dragon_fight.lock().unwrap().players.is_empty()
    }

    /// `EnderDragonFight.tick`.
    pub(super) fn tick_dragon_fight(&self) {
        if self.active_dim() != Dimension::End {
            return;
        }
        self.light_crystals();
        self.scan_fight_players();
        self.tick_fight_bar();
        if self.dragon_fight.lock().unwrap().players.is_empty() || !self.arena_ready() {
            return;
        }
        self.seed_gateways();
        if self.dragon_fight.lock().unwrap().scan {
            self.scan_fight();
        }
        self.tick_respawn();
        let (find, count) = {
            let mut f = self.dragon_fight.lock().unwrap();
            if f.killed {
                return;
            }
            f.unseen += 1;
            f.crystal_scan += 1;
            let find = f.dragon.is_none() || f.unseen >= DRAGON_LOST;
            if find {
                f.unseen = 0;
            }
            (find, f.crystal_scan >= 100)
        };
        if find {
            self.find_or_create_dragon();
        }
        if count {
            self.count_crystals();
        }
    }

    /// `EndCrystal.tick`: в Крае под кристаллом всегда горит огонь.
    fn light_crystals(&self) {
        for (_, _, pos) in self.end_crystals() {
            let at = pos.map(|v| v.floor() as i32);
            if self.chunk_ticking(at[0] >> 4, at[2] >> 4)
                && self.with_world(|w| w.block(at)) == Some(AIR)
                && let Some(fire) = self.fire_state(at, 0)
            {
                self.set_block(at, fire);
            }
        }
    }

    /// `EnderDragonFight.updatePlayers`: раз в 20 тиков.
    fn scan_fight_players(&self) {
        {
            let mut fight = self.dragon_fight.lock().unwrap();
            fight.player_scan += 1;
            if fight.player_scan < 20 {
                return;
            }
            fight.player_scan = 0;
        }
        let sky = SKY.map(f64::from);
        let near = {
            let live = self.live.lock().unwrap();
            live.iter()
                .filter(|(_, l)| l.dimension == Dimension::End && l.health > 0.0)
                .filter(|(_, l)| crate::mobs::dist2(l.pos, sky) <= FIGHT_RANGE * FIGHT_RANGE)
                .map(|(&uuid, _)| uuid)
                .collect()
        };
        self.dragon_fight.lock().unwrap().players = near;
    }

    /// `dragonEvent`: здоровье и имя дракона боя у игроков поблизости.
    fn tick_fight_bar(&self) {
        let dragon = self.dragon_fight.lock().unwrap().dragon;
        let seen = {
            let mobs = self.sim().mobs.lock().unwrap();
            mobs.values()
                .find(|e| Some(e.mob.uuid) == dragon)
                .map(|e| (e.mob.health / e.mob.max_health(), e.mob.custom_name.clone()))
        };
        let online: FastSet<Uuid> = self.live.lock().unwrap().keys().copied().collect();
        let mut out: Vec<(Uuid, Vec<u8>)> = Vec::new();
        {
            let mut guard = self.dragon_fight.lock().unwrap();
            let f = &mut *guard;
            let (packet, bar) = (self.ids.boss_event, f.bar);
            f.bar_players.retain(|u| online.contains(u));
            let (mut moved, mut renamed) = (false, false);
            if let Some((progress, name)) = seen {
                f.unseen = 0;
                let progress = progress.clamp(0.0, 1.0);
                moved = progress != f.bar_progress;
                f.bar_progress = progress;
                if name.is_some() && name != f.bar_name {
                    f.bar_name = name;
                    renamed = true;
                }
            }
            let wanted: FastSet<Uuid> = if f.killed {
                FastSet::default()
            } else {
                f.players
                    .iter()
                    .copied()
                    .filter(|u| online.contains(u))
                    .collect()
            };
            let name = wither::bar_name(f.bar_name.as_deref(), "entity.minecraft.ender_dragon");
            for &player in f.bar_players.difference(&wanted) {
                out.push((player, play::boss_event_remove(packet, bar)));
            }
            for &player in &wanted {
                if !f.bar_players.contains(&player) {
                    let add =
                        play::boss_event_add(packet, bar, &name, f.bar_progress, 0, 0, BAR_FLAGS);
                    out.push((player, add));
                    continue;
                }
                if moved {
                    out.push((
                        player,
                        play::boss_event_progress(packet, bar, f.bar_progress),
                    ));
                }
                if renamed {
                    out.push((player, play::boss_event_name(packet, bar, &name)));
                }
            }
            f.bar_players = wanted;
        }
        for (player, bytes) in out {
            self.send_to(player, bytes);
        }
    }

    /// Стадия возрождения и её тик (`DragonRespawnStage.tick`).
    fn tick_respawn(&self) {
        let (stage, time, wanted) = {
            let mut f = self.dragon_fight.lock().unwrap();
            let Some(stage) = f.stage else {
                return;
            };
            let wanted = f.respawn_crystals.clone();
            let time = f.stage_time;
            f.stage_time += 1;
            (stage, time, wanted)
        };
        let crystals: Vec<(i32, [f64; 3])> = self
            .end_crystals()
            .into_iter()
            .filter(|c| wanted.contains(&c.1))
            .map(|c| (c.0, c.2))
            .collect();
        if crystals.is_empty() {
            self.abort_respawn();
            return;
        }
        let ids: Vec<i32> = crystals.iter().map(|c| c.0).collect();
        let roar = || self.block_level_event(3001, SKY);
        match stage {
            Stage::Start => {
                self.aim_crystals(&ids, Some(SKY));
                self.set_respawn_stage(Some(Stage::Preparing));
            }
            Stage::Preparing if time >= 100 => self.set_respawn_stage(Some(Stage::Pillars)),
            Stage::Preparing => {
                if matches!(time, 0 | 50..=52 | 95..) {
                    roar();
                }
            }
            Stage::Pillars => {
                let spikes = chunkwake_worldgen::feature::end::spikes_for_seed(self.seed);
                match (spikes.get((time / 40) as usize), time % 40) {
                    (Some(s), 0) => {
                        self.aim_crystals(&ids, Some([s.center_x, s.height + 1, s.center_z]));
                    }
                    (Some(s), 39) => self.raise_spike(s),
                    (None, 0) => self.set_respawn_stage(Some(Stage::Dragon)),
                    _ => {}
                }
            }
            Stage::Dragon if time >= 100 => {
                self.set_respawn_stage(None);
                self.reset_spike_crystals();
                for (id, pos) in crystals {
                    self.aim_crystals(&[id], None);
                    self.remove_entity(id);
                    self.explode_full(
                        pos, 6.0, false, false, None, None, None, false, None, None, None,
                    );
                }
            }
            Stage::Dragon => match time {
                0 => self.aim_crystals(&ids, Some(SKY)),
                1..5 | 80.. => roar(),
                _ => {}
            },
        }
    }

    /// `EnderDragonFight.setRespawnStage`; `None` — `END`: дракон прилетел.
    pub(super) fn set_respawn_stage(&self, stage: Option<Stage>) {
        {
            let mut f = self.dragon_fight.lock().unwrap();
            f.stage_time = 0;
            f.stage = stage;
            if stage.is_some() {
                return;
            }
            f.killed = false;
        }
        if self.create_dragon() {
            let kind = crate::mobs::Species::EnderDragon;
            self.trigger_summoned_entity(SKY.map(f64::from), kind, FIGHT_RANGE);
        }
    }

    /// Конец луча `SUMMONING_PILLARS`: старый шип исчезает, новый встаёт
    /// с неуязвимым кристаллом.
    fn raise_spike(&self, s: &chunkwake_worldgen::feature::end::Spike) {
        let old = {
            let near = |c: &(i32, u128, [f64; 3])| {
                (c.2[0] - f64::from(s.center_x)).abs() < f64::from(s.radius) + 1.0
                    && (c.2[2] - f64::from(s.center_z)).abs() < f64::from(s.radius) + 1.0
            };
            self.spike_crystals().into_iter().filter(near)
        };
        let mut list = Vec::new();
        for y in s.height - 10..=s.height + 10 {
            for x in s.center_x - 10..=s.center_x + 10 {
                for z in s.center_z - 10..=s.center_z + 10 {
                    if self.block([x, y, z]).is_some_and(|b| b != AIR) {
                        list.push(([x, y, z], AIR));
                    }
                }
            }
        }
        self.place_blocks(&list);
        let top = [
            f64::from(s.center_x) + 0.5,
            f64::from(s.height),
            f64::from(s.center_z) + 0.5,
        ];
        self.explode(top, 5.0, false);
        // Взрыв снёс бы и прежний кристалл этого шипа.
        for (id, _, _) in old {
            self.remove_entity(id);
        }
        commands::place_cmd::raise_spike(self, s);
        self.spike_crystal([top[0], top[1] + 1.0, top[2]], Some(SKY));
    }
}

/// Кристалл 2×2×2 задевает блок `cell` (`getEntitiesOfClass(AABB)`).
fn in_cell(p: [f64; 3], cell: [i32; 3]) -> bool {
    let c = cell.map(f64::from);
    p[0] + 1.0 > c[0]
        && p[0] - 1.0 < c[0] + 1.0
        && p[2] + 1.0 > c[2]
        && p[2] - 1.0 < c[2] + 1.0
        && p[1] + 2.0 > c[1]
        && p[1] < c[1] + 1.0
}
