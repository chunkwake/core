//! Состояние моба.

use super::*;

/// `AgeableMob.getAgeScale`/`AbstractHorse.BABY_SCALE`.
pub(super) fn baby_scale(species: Species) -> f64 {
    match species {
        Species::Armadillo => 0.6,
        Species::HappyGhast => f64::from(0.2375f32),
        Species::Horse | Species::ZombieHorse | Species::SkeletonHorse => 0.7,
        _ => 0.5,
    }
}

/// `NautilusAi.ATTACK_TARGET_COOLDOWN`/`CHARGE_COOLDOWN_TICKS`/`ANGRY_AT`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NautilusCharge {
    pub start: [f64; 3],
    pub velocity: [f64; 3],
    pub end_tick: i64,
}

/// Снимок живой сущности для `ChargeAttack` и выбора цели наутилуса.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NautilusTarget {
    pub uuid: u128,
    pub pos: [f64; 3],
    pub width: f64,
    pub height: f64,
    pub eye_height: f64,
    /// Настоящая вода в ногах (`Entity.isInWater`), не флаг плавания игрока.
    pub water: bool,
    /// Вид входит в `#minecraft:nautilus_hostiles`.
    pub hostile: bool,
    /// `EntityTypes.GHAST`: `Mob.canAttack` их не выбирает.
    pub ghast: bool,
    pub player: bool,
    pub game_mode: u8,
    pub tamed: bool,
    pub owner: Option<u128>,
    /// Прямой транспорт цели: свои пассажиры не получают удар.
    pub vehicle: Option<u128>,
}

/// Биты `Mob::vetoed`: `SlimeSwimEvent`, `SlimeTargetLivingEntityEvent`,
/// `SlimeWanderEvent` отменены.
pub const VETO_SWIM: u8 = 1;
pub const VETO_ATTACK: u8 = 2;
pub const VETO_WANDER: u8 = 4;

#[derive(Clone, Debug, PartialEq)]
pub struct Mob {
    pub species: Species,
    pub uuid: u128,
    pub pos: [f64; 3],
    pub vel: [f64; 3],
    pub yaw: f32,
    pub head_yaw: f32,
    pub pitch: f32,
    pub health: f32,
    pub on_ground: bool,
    /// Колонка блока опоры после последнего хода (`mainSupportingBlockPos`).
    pub column: Option<[i32; 2]>,
    /// Остаток неуязвимости и последний прошедший урон.
    pub invulnerable: u8,
    pub last_damage: f32,
    /// `LivingEntity.invulnerableDuration`.
    pub invulnerable_duration: u8,
    /// `LivingEntity.absorptionAmount`.
    pub absorption: f32,
    /// Размер вместо видового: «оболочка» для тела жителя.
    pub body_size: Option<(f32, f32)>,
    /// `Entity.noPhysics`: блоки не держат.
    pub no_physics: bool,
    /// `Bucketable.fromBucket` рыб, аксолотля и головастика.
    pub from_bucket: bool,
    /// `EndCrystal`: заданная плагином или NBT цель луча и скрытая подставка.
    pub crystal_beam: Option<[i32; 3]>,
    pub crystal_no_bottom: bool,
    /// `Piglin.DATA_IS_DANCING` и `DATA_IS_CHARGING_CROSSBOW`.
    pub piglin_dancing: bool,
    pub crossbow_charging: bool,
    /// `WitherBoss.invulnerableTicks`.
    pub wither_invul: i32,
    /// `WitherBoss.destroyBlocksTick`: через сколько тиков после удара визер
    /// сломает блоки вокруг себя.
    pub wither_break: i32,
    /// Неуязвимость после ритуала кончилась: пора взорваться.
    pub wither_burst: bool,
    /// Номера сущностей, на которые смотрят головы (`DATA_TARGET_A..C`).
    pub wither_target_ids: [i32; 3],
    /// Цели и скука голов визера.
    pub wither_heads: Option<Box<WitherHeads>>,
    /// `EnderDragon.inWall`: дракон задел то, чего не может сломать.
    pub dragon_in_wall: bool,
    /// `EnderDragon.nearestCrystal`: id кристалла, который его лечит.
    pub dragon_crystal: Option<i32>,
    /// > 0 — умирает (тики анимации).
    pub death_time: u16,
    /// Возраст: < 0 — детёныш; > 0 — пауза после размножения.
    pub age: i32,
    /// Режим любви (`inLove`), тики.
    pub love: i32,
    pub sheared: bool,
    /// Цвет шерсти (`DyeColor` id).
    pub color: u8,
    /// `goalSelector` и `targetSelector`.
    pub goals: Selector,
    pub targets: Selector,
    /// `tickCount`.
    pub tick_count: u32,
    /// `LookControl`.
    pub look_ctl: LookControl,
    /// `Mob.isAggressive` (зомби поднимает руки).
    pub aggressive: bool,
    /// `lastHurtByMob` и его `tickCount` (держится 100 тиков).
    pub last_hurt_by: Option<(u128, u32)>,
    /// Кого ударил последним; хоглин решает по нему, не пора ли отступать.
    pub struck: Option<u128>,
    /// `lastDamageSource`: `tickCount` удара и входит ли он в `panic_causes`.
    /// `damage_type` последнего урона (сообщение о смерти питомца).
    pub last_damage_kind: &'static str,
    pub last_damage_source: Option<(u32, bool)>,
    /// События тика для сервера ([`Out`]). Сбрасываются в начале тика.
    pub out: Vec<Out>,
    /// `Chicken.isChickenJockey`: сидит на курице, не несёт яйца, опыт 10.
    pub chicken_jockey: bool,
    /// Курица: тиков до яйца.
    pub egg_time: i32,
    /// Правки атрибутов и модификаторы снаряжения; пусто — всё как у вида.
    pub attrs: Option<Box<chunkwake_mechanics::attributes::MobAttrs>>,
    /// Пользовательское имя (JSON) от плагинов.
    pub custom_name: Option<String>,
    /// Цель монстра — UUID игрока (`Mob.getTarget`).
    pub target: Option<u128>,
    /// Удар этого тика: кого бить. Забирает и сбрасывает сервер.
    pub strike: Option<u128>,
    /// Слизень: все игроки, которых он коснулся за тик (`playerTouch`).
    pub touch_strikes: Vec<u128>,
    /// Тики без дела (`noActionTime`) — для исчезновения.
    pub no_action: u32,
    /// Не исчезает (`persistenceRequired`): с яйца, из команды, от плагина.
    pub persistent: bool,
    /// `Zombie.canBreakDoors`: ломает деревянные двери (`BreakDoorGoal`).
    pub can_break_doors: bool,
    /// `Mob.canPickUpLoot`: зомби подбирает и надевает снаряжение.
    pub can_pick_up_loot: bool,
    /// `Dolphin.MOISTNESS_LEVEL`.
    pub moistness: i32,
    /// Пауза между проверками подбора предметов.
    /// `Mob.isNoAi`: без целей, навигации и управления движением, но с
    /// физикой, гравитацией и получением урона.
    pub no_ai: bool,
    /// `MobGoals`/`Mob.setAware` плагинов: [`REST_GOALS`], [`REST_TARGETS`].
    pub resting: u8,
    /// Тик сервера, в который моба создал плагин: до следующего он не тикает.
    pub born_tick: u64,
    /// Задача потока плагинов, создавшая моба (`PluginHooks::job`): пока она
    /// идёт, моб не тикает, даже если тик не дождался её конца.
    ///
    pub born_job: u64,
    /// `Entity.isSilent`: звуков не издаёт.
    pub silent: bool,
    /// `Entity.isInvulnerable`: ранят только пустота и `/kill`.
    pub immune: bool,
    /// На мобе едет игрок: ИИ не управляет движением.
    pub ridden: bool,
    /// Поводок (`Leashable`): держатель-сущность или узел на заборе.
    pub leash: Option<chunkwake_mechanics::leash::Leash>,
    /// `Llama.caravanHead`: id сущности впереди (караван `LlamaFollowCaravanGoal`).
    pub caravan_head: Option<i32>,
    /// `Llama.caravanTail`: id сущности сзади.
    pub caravan_tail: Option<i32>,
    /// `Entity.horizontalCollision` прошлого хода: условие `DoorInteractGoal`.
    pub horizontal_collision: bool,
    /// `TameableAnimal.isTame` (`Tame` в NBT); владелец - UUID игрока.
    pub tamed: bool,
    pub owner: Option<u128>,
    /// `FollowOwnerGoal.tryTeleportToOwner`: владелец, к которому надо прыгнуть.
    pub wolf_teleport_to: Option<u128>,
    /// Навигация по пути (`GroundPathNavigation`).
    pub nav: Navigation,
    /// `MoveControl`.
    pub move_ctl: MoveControl,
    /// `LivingEntity.speed` (ставит `MoveControl`) и ход вперёд `zza`.
    pub move_speed: f64,
    pub zza: f64,
    /// Вертикальный ход `yya` (`FlyingMoveControl`).
    pub yya: f64,
    /// `JumpControl.jump` этого тика и `noJumpDelay`.
    pub jump: bool,
    pub no_jump_delay: u8,
    /// `Entity.needsSync`: толчок или удар клиенты видят сразу, не дожидаясь
    /// срока отправки.
    pub needs_sync: bool,
    /// Ход вбок `xxa` (`MoveControl.strafe`).
    pub xxa: f64,
    /// Паук лезет по стене (`Spider.isClimbing`, бит 1 `DATA_FLAGS_ID`).
    pub climbing: bool,
    /// Горит (`isOnFire`): ставит сервер.
    pub on_fire: bool,
    /// `active_effects`: зелья и эффекты на мобе.
    pub effects: Vec<chunkwake_mechanics::survival::Effect>,
    /// `ZombieVillager`: данные жителя и обращение золотым яблоком.
    pub villager_kind: String,
    pub villager_profession: String,
    pub villager_level: i32,
    pub villager_xp: i32,
    /// Сырые `Offers`/`Gossips` для переноса в обращённого жителя.
    pub villager_offers_nbt: Option<Tag>,
    /// Своё у `Mannequin`; у остальных видов пусто.
    pub mannequin: Option<Box<Mannequin>>,
    pub villager_gossips_nbt: Option<Tag>,
    /// `villagerConversionTime`, `conversionStarter`.
    pub conversion_time: i32,
    pub conversion_starter: Option<u128>,
    /// `EntityEquipment`: mainhand, offhand, feet, legs, chest, head.
    pub equipment: [Option<Stack>; 6],
    /// `EquipmentSlot.BODY` (`DataComponents.BODY_ARMOR`): волчья броня.
    pub body_armor: Option<Stack>,
    /// `Wolf.isInSittingPose` (`DATA_FLAGS_ID`, бит 0x01).
    pub sitting: bool,
    /// `AbstractChestedHorse.hasChest` (`DATA_ID_CHEST`): осёл с сундуком.
    pub chested: bool,
    /// `AbstractHorse.inventory`: 15 слотов сундука осла (5×3).
    pub chest_items: [Option<Stack>; 15],
    /// `Entity.isNoGravity` (`NoGravity`): кристаллы/визер/дракон не падают.
    pub no_gravity: bool,
    /// `CopperGolem.getWeatherState` (`weather_state`): стадия окисления.
    pub weather_state: WeatherState,
    /// `CopperGolem.nextWeatheringTick` (`next_weather_age`): -1 - не задан,
    /// -2 - воск (не окисляется), иначе тик следующей стадии.
    pub next_weather_age: i64,
    /// Счётчик тиков жизни (для `next_weather_age`, в NBT не пишется).
    pub ticks: u64,
    /// `CopperGolem`: на этом тике голем стал статуей (удаляется из мира).
    pub statue: bool,
    /// `CopperGolem.lastLightningBoltUUID`: не откатывать окисление дважды
    /// одной и той же молнией (id сущности молнии).
    pub golem_last_lightning: Option<i32>,
    /// `CopperGolem.DATA_COPPER_GOLEM_STATE` (`CopperGolemState`, 0..4).
    pub golem_state: u8,
    /// `CopperGolem.openedChestPos`: открытый големом сундук.
    pub opened_chest_pos: Option<[i32; 3]>,
    /// `TRANSPORT_ITEMS_COOLDOWN_TICKS`: `None` — памяти нет.
    pub transport_cooldown: Option<i32>,
    /// `VISITED_BLOCK_POSITIONS` (`6000` тиков жизни памяти): позиции и тик,
    /// до которого память жива.
    pub transport_visited: Option<(Vec<[i32; 3]>, u32)>,
    /// `UNREACHABLE_TRANSPORT_BLOCK_POSITIONS`.
    pub transport_unreachable: Option<(Vec<[i32; 3]>, u32)>,
    /// Текущая цель `TransportItemsBetweenContainers`.
    pub transport_target: Option<TransportTarget>,
    /// `TransportItemState` (`TRANSPORT_*`).
    pub transport_state: u8,
    /// `ContainerInteractionState` (`TRANSPORT_INTERACT_*`).
    pub transport_interaction: u8,
    /// `ticksSinceReachingTarget`.
    pub transport_ticks: i32,
    /// Операции транспорта, ждущие применения вне `with_world`.
    pub transport_ops: Vec<TransportOp>,
    /// `Mob.ambientSoundTime`: таймер случайного ambient-звука.
    pub ambient: i32,
    /// `BlazeAttackGoal`: шаг залпа, задержка, потеря цели и флаг заряда.
    pub blaze_step: u8,
    pub blaze_time: i32,
    pub blaze_last_seen: i32,
    pub blaze_charged: bool,
    /// `Enderman.targetChangeTime`: тик новой цели (0 — цели нет) и она сама.
    pub enderman_target_since: (u32, Option<u128>),
    /// `Enderman`: после урона нужно телепортироваться.
    pub enderman_teleport: bool,
    /// Сколько раз пытаться (`repeatedlyTryToTeleport` для снаряда — 64).
    pub enderman_teleport_attempts: u8,
    /// `teleportTowards`: направление от цели к мобу; `None` — случайное место.
    pub enderman_toward: Option<[f64; 3]>,
    /// `EndermanLookForPlayerGoal.teleportTime`.
    pub enderman_chase: i32,
    /// Кто сейчас смотрит в глаза (`isBeingStaredBy`); обновляется до целей.
    pub enderman_watched: Vec<u128>,
    /// Игрок, чей взгляд плагин простил (`EndermanAttackPlayerEvent`), пока он
    /// не отвернётся.
    pub enderman_spared: Option<u128>,
    /// `DATA_STARED_AT`.
    pub enderman_stared: bool,
    /// Цель взять или поставить блок сработала: мир меняет вызывающий код.
    pub enderman_hands: bool,
    /// `Enderman.DATA_CARRY_STATE`: ID состояния несомого блока.
    pub carried_block: Option<i32>,
    /// `Ghast.GhastShootFireballGoal.chargeTime`: −40 после выстрела,
    /// 0..20 — заряд.
    pub ghast_charge: i32,
    /// `Ghast.DATA_IS_CHARGING`: `chargeTime > 10`.
    pub ghast_charging: bool,
    /// `Shulker.DATA_ATTACH_FACE_ID`: 3D data value стороны крепления.
    pub shulker_attach: u8,
    /// `Shulker.DATA_PEEK_ID`: 0..100, клиент плавно открывает крышку.
    pub shulker_peek: u8,
    /// `Shulker.currentPeekAmount`: сглаженное значение 0..1 для рамки.
    pub shulker_peek_amount: f32,
    /// `Shulker.DATA_COLOR_ID`: 0..15 или 16 (без цвета).
    pub shulker_color: u8,
    /// `ShulkerShootBulletGoal`: оставшиеся тики до залпа.
    pub shulker_attack_time: i32,
    /// `ShulkerPeekGoal.peekTime`: сколько ещё держать крышку.
    pub shulker_peek_time: i32,
    /// `Shulker.teleportSomewhere` отложен до тика с миром.
    pub shulker_teleport: bool,
    /// `Shulker.hitByShulkerBullet`: снаряд шалкера попал в открытого —
    /// телепорт и, возможно, копия на прежнем месте.
    pub shulker_hit: bool,
    /// Пульсы этого тика, отменённые `EntityEffectTickEvent`:
    /// 1 — регенерация, 2 — яд, 4 — иссушение.
    pub effect_veto: u8,
    /// `Bat.isResting`: висит вниз головой.
    pub bat_resting: bool,
    /// `Bat.targetPosition`.
    pub bat_target: Option<[i32; 3]>,
    /// Удар по спящей летучей мыши: проснётся на тике (там спросят плагины).
    pub bat_disturbed: bool,
    /// Игрок, только что взглядом разозливший эндермена
    /// (`EndermanAttackPlayerEvent` спрашивается после тика).
    pub enderman_stare: Option<u128>,
    /// Причина отложенного телепорта эндермена
    /// (`EndermanEscapeEvent.Reason`, пусто — без события).
    pub enderman_escape: &'static str,
    /// `Phantom.ID_SIZE` (`DATA_SIZE`): размер 0..64, рамка ×(1 + 0.15·size),
    /// урон `6 + size`.
    pub phantom_size: i32,
    /// `Phantom.anchorPoint`: точка кружения (`None` — ещё не выбрана).
    pub phantom_anchor: Option<[i32; 3]>,
    /// `Phantom.moveTargetPoint`: цель `PhantomMoveControl`.
    pub phantom_move_target: [f64; 3],
    /// `Phantom.AttackPhase`: 0 — CIRCLE, 1 — SWOOP.
    pub phantom_phase: u8,
    /// `PhantomMoveControl.speed`.
    pub phantom_speed: f32,
    /// `Phantom.spawningEntity` (Paper): кто призвал фантома.
    pub phantom_spawning_entity: Option<u128>,
    /// `Phantom.shouldBurnInDay` (Paper): горит ли на солнце.
    pub should_burn_in_day: bool,
    /// `Endermite.life`: тики жизни (2400 — исчезнуть).
    pub endermite_life: i32,
    /// `Hoglin`/`AbstractPiglin.timeInOverworld`: тики вне Ада до превращения.
    pub hoglin_overworld_time: i32,
    /// `IsImmuneToZombification`: хоглин или пиглин не превращается вне Ада.
    pub immune_to_zombification: bool,
    /// `IronGolem.DATA_FLAGS_ID` (16, бит 0) — создан игроком.
    pub player_created: bool,
    /// `SnowGolem.DATA_PUMPKIN_ID`: тыква на голове (по умолчанию есть).
    pub has_pumpkin: bool,
    /// `PiglinAi`: оставшиеся тики любования золотом (`ADMIRING_ITEM`);
    /// по истечении — бартер (`Out::PiglinBarter`).
    pub piglin_admiring: i32,
    /// `ADMIRING_DISABLED`: после удара игроком любование недоступно.
    pub piglin_admiring_disabled: i32,
    /// Страхи, праздник и голос пиглина и хоглина.
    pub mood: crate::goals::Mood,
    /// `Piglin.cannotHunt` (NBT `CannotHunt`).
    pub piglin_cannot_hunt: bool,
    /// `PiglinAi.HUNTED_RECENTLY`: тики до следующей охоты на хоглина.
    pub piglin_hunted_recently: u32,
    /// `Hoglin.cannotBeHunted` (NBT `CannotBeHunted`).
    pub hoglin_cannot_be_hunted: bool,
    /// `Vindicator.isJohnny` (имя `Johnny` или NBT `Johnny`): бьёт всех живых.
    pub vindicator_johnny: bool,
    /// `SilverfishWakeUpFriendsGoal`: задержка перед поиском заражённых блоков.
    pub silverfish_wake: i32,
    /// Пора разбудить сородичей (обрабатывает слой мира).
    pub silverfish_wake_ready: bool,
    /// `ConversionTracker` зомби и кадавра: `InWaterTime` (−1 — не в воде) и
    /// `DrownedConversionTime` (−1 — не превращается); у скелета — те же
    /// счётчики под именами `FreezingTime`/`StrayConversionTime`.
    pub husk_water_time: i32,
    pub husk_conversion_time: i32,
    /// `Attributes.SPAWN_REINFORCEMENTS_CHANCE` зомби (0..0.1 на спавне).
    pub reinforcement_chance: f64,
    /// `random_spawn_bonus` к `follow_range` (доля базы) и к
    /// `knockback_resistance` (у зомби, сложение).
    pub follow_bonus: f64,
    pub knock_bonus: f64,
    /// `Mob.isLeftHanded`: 5 % мобов.
    pub left_handed: bool,
    /// `Rabbit.Variant.id`: 0..=5 и 99 (кролик-убийца).
    pub rabbit_variant: u8,
    /// `Axolotl.Variant.id`: 0..=4, синий (4) — редкий.
    pub axolotl_variant: u8,
    /// `Salmon.Variant.id`: малый, средний, крупный.
    pub salmon_size: u8,
    /// `isEyeInFluid(WATER)` и `isInPowderSnow` этого тика (беда для трекера).
    pub eye_in_water: bool,
    pub in_powder_snow: bool,
    /// То же к началу тика: `ConversionTracker` скелета идёт до `baseTick`.
    pub was_in_powder_snow: bool,
    /// Второй `ConversionTracker` зомби: `FreezingTime` и
    /// `FrostbiteConversionTime` (−1 — превращение не идёт).
    pub freezing_time: i32,
    pub freezing_conversion: i32,
    /// `isWearingFreezeImmuneWearables` на прошлом тике.
    pub warm_clothes: bool,
    /// `getMainHandItem().is(getRangedWeaponType())` обмороженного.
    pub throws: bool,
    /// `Drowned.isSearchingForLand`.
    pub seeks_land: bool,
    /// `Drowned.wantsToSwim` этого тика.
    pub dives: bool,
    /// Цель выше или ищет берег: утопленника тянет вверх.
    pub rises: bool,
    /// `Entity.isSwimming`: утопленник плывёт лёжа.
    pub swims: bool,
    /// `Creaking`: на моба смотрит игрок — замер и неуязвимость.
    pub creaking_observed: bool,
    /// `Hoglin`: ближайший блок `#minecraft:hoglin_repellents`.
    pub flee_from: Option<[f64; 3]>,
    /// `Creaking`: блок `creaking_heart`, к которому привязан крикун.
    pub creaking_home: Option<[i32; 3]>,
    /// `Creaking`: тики «разрушения» после поломки сердца (100 → исчез).
    pub creaking_tearing: i32,
    /// `Creaking.invulnerabilityAnimationRemainingTicks`: до этого `tick_count`
    /// крикун с сердцем отмахивается от прошлого удара.
    pub creaking_shrug: u32,
    /// `GlowSquid.DATA_DARK_TICKS_REMAINING`: раненый спрут не светится.
    pub glow_dark: i32,
    /// `Entity.Pose` для метаданных (Breeze: INHALING/LONG_JUMPING/SHOOTING/SLIDING).
    pub pose: u8,
    /// `Rabbit.jumpDelayTicks`: пауза между прыжками кролика.
    pub rabbit_jump_delay: i32,
    /// `Armadillo`: состояние шара, тики в нём и таймер сброса scute.
    pub armadillo_state: u8,
    pub armadillo_state_time: i32,
    pub armadillo_scute_time: i32,
    /// `ArmadilloAi.ArmadilloBallUp.nextPeekTimer`: тики до события 64.
    pub armadillo_next_peek: i32,
    /// `ArmadilloBallUp.dangerWasAround`: сброс таймера при смене угрозы.
    pub armadillo_danger_was_around: bool,
    /// `Ocelot.DATA_TRUSTING`: доверяет игроку после кормления.
    pub ocelot_trusting: bool,
    /// `Fox.DATA_TYPE_ID`: 0 — рыжая, 1 — снежная.
    pub fox_variant: u8,
    /// `Fox.DATA_FLAGS_ID`.
    pub fox_flags: u8,
    /// `Fox.DATA_TRUSTED_ID_0/1`: игроки, которых лиса не боится.
    pub fox_trusted: [Option<u128>; 2],
    /// `Goat.DATA_IS_SCREAMING_GOAT`/`DATA_HAS_LEFT_HORN`/`DATA_HAS_RIGHT_HORN`.
    pub goat_screaming: bool,
    pub goat_left_horn: bool,
    pub goat_right_horn: bool,
    /// `Panda`: гены, флаги и счётчики.
    pub panda_main_gene: u8,
    pub panda_hidden_gene: u8,
    pub panda_flags: u8,
    pub panda_unhappy: i32,
    pub panda_sneeze: i32,
    pub panda_eat: i32,
    /// `isScared`: тревожная панда в грозу.
    pub panda_scared: bool,
    /// `rollCounter` и `rollDelta`.
    pub panda_roll: i32,
    pub panda_roll_push: [f64; 2],
    /// `gotBamboo` и `didBite`: повод остыть.
    pub panda_got_bamboo: bool,
    pub panda_did_bite: bool,
    /// `unhappyCooldown` и на кого панда посмотрит, загрустив.
    pub panda_breed_wait: u32,
    pub panda_gaze: Option<u128>,
    /// `Frog.DATA_VARIANT_ID` и `DATA_TONGUE_TARGET_ID` (-1 — нет цели).
    pub frog_variant: u8,
    pub frog_tongue_target: i32,
    /// `Frog`: `MemoryModuleType.IS_PREGNANT` после размножения.
    pub frog_pregnant: bool,
    /// `Sniffer.DATA_STATE`/`DATA_DROP_SEED_AT_TICK`.
    pub sniffer_state: u8,
    pub sniffer_seed_tick: i32,
    /// `MemoryModuleType.SNIFFER_EXPLORED_POSITIONS`: до 20 последних точек.
    pub sniffer_explored: Vec<[i32; 3]>,
    /// `Strider.DATA_BOOST_TIME`/`DATA_SUFFOCATING`.
    pub strider_boost: i32,
    pub strider_suffocating: bool,
    /// `ItemBasedSteering`: локальный отсчёт бума и признак активного бума.
    pub strider_boost_time: i32,
    pub strider_boosting: bool,
    /// Наездник держит свою удочку: свинья — с морковью, страйдер — с грибом
    /// (`ItemSteerable`, `getControllingPassenger`).
    pub steer_held: bool,
    /// `Turtle.HAS_EGG`/`LAYING_EGG`, дом и счётчик кладки.
    pub turtle_has_egg: bool,
    pub turtle_laying: bool,
    pub turtle_home: Option<[i32; 3]>,
    /// `Turtle.goingHome` и `travelPos`.
    pub turtle_going_home: bool,
    pub turtle_travel: Option<[i32; 3]>,
    /// `AbstractSchoolingFish.leader` и `schoolSize`.
    pub school_leader: Option<i32>,
    pub school_size: i32,
    /// `Dolphin`: `gotFish`, место сокровища и запас воздуха.
    pub got_fish: bool,
    pub treasure: Option<[i32; 3]>,
    pub air: i32,
    /// `RandomStrollGoal.trigger`: прогулка без ожидания.
    pub stroll_now: bool,
    /// `Guardian.isMoving`.
    pub guardian_moving: bool,
    /// `Turtle.layEggCounter` до следующего яйца.
    pub turtle_egg_counter: i32,
    /// `Allay.DATA_DANCING`/`DATA_CAN_DUPLICATE` и кулдаун дублирования.
    pub allay_dancing: bool,
    pub allay_can_duplicate: bool,
    pub allay_duplication_cooldown: i64,
    /// `Allay` `LIKED_PLAYER`: игрок, давший предмет; цель доставки.
    pub allay_liked: Option<u128>,
    /// `Allay.VibrationUser`: блок нот, услышанный в радиусе
    /// `MAX_NOTEBLOCK_DISTANCE`; цель доставки на 30 секунд.
    pub allay_note_block: Option<[i32; 3]>,
    pub allay_note_block_until: u32,
    /// `AllayAi.GoAndGiveItemsToTarget`: 3 секунды до следующего подбора.
    pub allay_throw_cooldown: i32,
    /// `AgeableMob`/`Tadpole`: `AgeLocked` — золотой одуванчик остановил рост.
    pub age_locked: bool,
    /// `AgeableMob.forcedAgeTimer`: сколько тиков ещё искрит после еды.
    pub fed_timer: i32,
    /// `AgeableMob.ageLockParticleTimer`: анимация и кулдаун одуванчика (40 тиков).
    pub age_lock_particle_timer: i32,
    /// `Camel.DASH`/`LAST_POSE_CHANGE_TICK`.
    pub camel_dash: bool,
    pub camel_last_pose_tick: i64,
    /// Игровое время мира на последнем тике моба.
    pub level_now: i64,
    /// Седок держит «вперёд» (`Player.zza`).
    pub rider_forward: bool,
    /// Конец паники мобов с «мозгом» (`AnimalPanic`, 100–120 тиков).
    pub panic_end: u32,
    /// `Camel` DASH: сколько тиков ещё горит флаг и кулдаун до следующего.
    pub camel_dash_ticks: i32,
    pub camel_dash_cooldown: i32,
    /// `Horse`: `Temper`/`Bred`/`EatingHaystack`, флаги и `Variant`.
    pub horse_temper: i32,
    /// `RunAroundLikeCrazyGoal`: порог приручения 0..max-1, выбранный при
    /// первом заходе верхом; -1 — ещё не выбирался.
    pub horse_tame_threshold: i32,
    /// Счётчик проверок приручения (раз в два тика).
    pub horse_tame_check: i32,
    pub horse_bred: bool,
    pub horse_eating: bool,
    pub horse_standing: bool,
    /// `standCounter`/`mouthCounter`: тики на дыбах и с открытым ртом.
    pub horse_rearing: u8,
    pub horse_mouth: u8,
    pub horse_variant: u8,
    pub horse_markings: u8,
    /// `Horse.randomizeAttributes`: база `max_health`/`movement_speed`/`jump_strength`.
    pub horse_health: f32,
    pub horse_speed: f64,
    pub horse_jump: f64,
    /// `AbstractHorse`: седло (`EquipmentSlot.SADDLE`) и броня (`BODY`).
    pub horse_saddle: bool,
    /// `Cat`: вариант (`cat_variant`), звуковой вариант и ошейник.
    pub cat_variant: u8,
    pub cat_sound_variant: u8,
    pub cat_collar: u8,
    /// `Cat.IS_LYING`/`RELAX_STATE_ONE` (21/22) и `CatRelaxOnOwnerGoal`.
    pub cat_lying: bool,
    pub cat_relaxed: bool,
    /// `Wolf.DATA_INTERESTED_ID`: просит еду (`BegGoal`).
    pub wolf_begging: bool,
    /// На мобе эффект невидимости (`minecraft:invisibility`).
    pub hidden: bool,
    /// `Raider.hasActiveRaid`.
    pub raider_raid_active: bool,
    pub cat_relax_ticks: i32,
    pub cat_relax_target: Option<[i32; 3]>,
    pub cat_relax_owner_pos: Option<[f64; 3]>,
    /// Владелец проспал `FULL_SLEEP_TICKS` — на остановке `CatRelax` подарок.
    pub cat_relax_owner_slept: bool,
    /// `CatSitOnBlockGoal` и `CatLieOnBlockGoal`: цель и пауза до поиска.
    pub cat_sit_target: Option<[i32; 3]>,
    pub cat_sit_next: u32,
    pub cat_lie_target: Option<[i32; 3]>,
    pub cat_lie_next: u32,
    /// `Wolf`: вариант (`wolf_variant`), звуковой вариант и ошейник.
    pub wolf_variant: u8,
    /// `ZombieNautilusVariant`: temperate (0) / warm (1).
    pub nautilus_warm: bool,
    pub nautilus_dash_cooldown: u8,
    pub nautilus_input: u8,
    /// `minecraft:angry_at`: UUID обидчика и оставшийся TTL памяти (400).
    pub nautilus_angry_at: Option<u128>,
    pub nautilus_anger_ttl: u32,
    /// `minecraft:attack_target_cooldown`: 2400..=3600, затем уменьшение.
    pub nautilus_hunt_cooldown: Option<i32>,
    /// `minecraft:charge_cooldown_ticks`: 80 после боевого рывка.
    pub nautilus_charge_cooldown: Option<i32>,
    pub nautilus_charge: Option<NautilusCharge>,
    /// Состояние гаста, обычного и счастливого.
    pub ghast: Option<Box<ghast::State>>,
    /// `Mob.homePosition` и `homeRadius`: дальше моб не бродит.
    pub home: Option<([i32; 3], i32)>,
    /// Активность FIGHT выбрана на предыдущем шаге Brain.
    pub nautilus_fight: bool,
    pub wolf_sound_variant: u8,
    pub wolf_collar: u8,
    /// `Parrot.Variant` (0..=4).
    pub parrot_variant: u8,
    /// `Cow`/`Pig`/`Chicken`: биомный вариант и звуковой вариант.
    pub cow_variant: u8,
    pub cow_sound_variant: u8,
    pub pig_variant: u8,
    pub pig_sound_variant: u8,
    pub chicken_variant: u8,
    pub chicken_sound_variant: u8,
    /// `crouchAmount` в пятых долях: полностью присела на [`goals::FOX_CROUCHED`].
    pub fox_crouch: u8,
    /// Зомби пора искать черепашьи яйца и что сервер нашёл (`RemoveBlockGoal`).
    pub egg_ask: bool,
    pub egg_spot: Option<[i32; 3]>,
    /// `Fox.ticksSinceEaten`: еда в пасти съедается на 560/600 тиках.
    pub fox_ticks_since_eaten: i32,
    /// `Rabbit.moreCarrotTicks`: пауза перед следующим набегом на грядки.
    pub more_carrot_ticks: i32,
    /// `MushroomCow.Variant.BROWN`.
    pub mooshroom_brown: bool,
    /// `MushroomCow.stewEffects`: `(id эффекта, тики)`.
    pub mooshroom_stew_effect: Option<(i32, i32)>,
    /// `MushroomCow.lastLightningBoltUUID`: не переключать дважды одну молнию.
    pub mooshroom_last_lightning: Option<i32>,
    /// `SkeletonHorse.SkeletonTrap`/`SkeletonTrapTime`.
    pub skeleton_trap: bool,
    pub skeleton_trap_time: i32,
    /// `Llama.DATA_STRENGTH_ID`/`DATA_VARIANT_ID` и `TraderLlama.DespawnDelay`.
    pub llama_strength: u8,
    pub llama_variant: u8,
    pub trader_despawn_delay: i32,
    /// `Guardian.GuardianAttackGoal`: тики луча и синхронизированная цель.
    pub guardian_attack_time: i32,
    pub guardian_beam: bool,
    pub guardian_target_id: i32,
    pub guardian_last_target: Option<u128>,
    /// Оставшиеся тики злости (`NeutralMob.isAngry`).
    pub anger_time: u32,
    /// `anger_end_time`: тик мира, когда злость пройдёт; -1 — не злится.
    pub anger_end: i64,
    /// `angry_at`: на кого зол.
    pub angry_at: Option<u128>,
    /// `Axolotl`: оставшиеся тики притворной смерти (`PLAY_DEAD_TICKS`).
    pub axolotl_play_dead: u16,
    /// `Axolotl`: запас воздуха до высыхания (`getAirSupply`, максимум 6000).
    pub axolotl_air: i32,
    /// `Entity.isInWater` на прошлом тике (нужен урону аксолотля).
    pub in_water: bool,
    /// `Bee`: есть нектар, счётчик выращенных культур и цель-цветок.
    pub has_nectar: bool,
    pub crops_grown: u8,
    pub flower_target: Option<[i32; 3]>,
    /// `Bee`: улей, куда возвращаться, и точка входа в текущем тике.
    pub hive_pos: Option<[i32; 3]>,
    pub enter_hive: Option<[i32; 3]>,
    /// `Bee.stayOutOfHiveCountdown`: тики после отменённого входа.
    pub hive_wait: u16,
    /// `TropicalFish`: упакованный вариант (`Pattern | base << 16 | pattern << 24`).
    pub tropical_variant: i32,
    /// `Dolphin`: предмет в пасти и цель подбора.
    pub carried_item: Option<chunkwake_protocol::inventory::Stack>,
    pub item_target: Option<[f64; 3]>,
    pub item_target_id: Option<i32>,
    pub play_ticks: u32,
    pub has_stung: bool,
    pub time_since_sting: u32,
    /// `Pufferfish`: стадия раздувания 0..2 и счётчики `inflate/deflate`.
    pub puff_state: u8,
    pub inflate: u32,
    pub deflate: u32,
    /// `Warden`: задержка до следующего sonic boom (`SONIC_BOOM_COOLDOWN`).
    pub sonic_cooldown: u32,
    /// `Warden`: оставшиеся тики зарядки sonic boom (34 до выстрела).
    pub sonic_charge: u32,
    /// `Warden`: цель, по которой заряжен sonic boom.
    pub sonic_target: Option<u128>,
    /// `Warden.AngerManagement`: подозреваемые (UUID) и их злость (0..150).
    pub warden_anger: Vec<(u128, u16)>,
    /// Прибавка к скорости от отбрасываний, ещё не показанная плагинам.
    pub knock: Option<[f64; 3]>,
    /// Урон, о котором ещё не знают плагины.
    pub wounds: Vec<Wound>,
    /// Удары, после которых сработают чары (`doPostAttackEffects`): чей и рукой ли.
    pub strikes: Vec<(u128, bool)>,
    /// Удар, принятый целиком: клиенты о нём ещё не знают (`broadcastDamageEvent`).
    pub impact: Option<Source>,
    /// Удар, который добил: его видят условия добычи.
    pub killing: Option<Source>,
    /// `Mob.lootTable` (`DeathLootTable`): своя таблица вместо видовой.
    pub loot_table: Option<std::sync::Arc<str>>,
    /// `Warden.AngerManagement.highestAnger`.
    pub warden_highest_anger: u16,
    /// Синхронизируемый `Warden.CLIENT_ANGER_LEVEL` (16, INT).
    pub warden_client_anger: i32,
    /// `VIBRATION_COOLDOWN_TICKS` слушателя вибраций стража.
    pub warden_vibration_cooldown: u32,
    /// `MemoryModuleType.RECENT_PROJECTILE`: оставшиеся тики.
    pub warden_recent_projectile: u32,
    /// `ROAR_TARGET` и оставшиеся тики рыка (`ROAR_DURATION = 84`).
    pub warden_roar_target: Option<u128>,
    pub warden_roar_remaining: u32,
    /// `Emerging` и `Digging`: сколько тиков стражу ещё выбираться из земли и
    /// уходить в неё.
    pub warden_emerge: u32,
    pub warden_dig: u32,
    /// `DIG_COOLDOWN`: на нуле спокойный страж закапывается.
    pub warden_dig_cooldown: u32,
    /// `SpellcasterIllager`: оставшиеся тики каста (Evoker/Illusioner).
    pub spell_cast: u32,
    /// `SpellcasterIllager`: текущее заклинание (Evoker: 1 vexes, 2 fangs,
    /// 3 wololo; Illusioner: 4 зеркало, 5 слепота).
    pub evoker_spell: u8,
    /// `Ravager.AttackTick`/`StunTick`/`RoarTick` (NBT и анимации).
    pub ravager_attack_tick: i32,
    pub ravager_stun_tick: i32,
    pub ravager_roar_tick: i32,
    /// `Vex.setLimitedLife`: оставшиеся тики жизни, 0 — без ограничения.
    pub limited_life: i32,
    /// `Vex.boundOrigin`: вокруг этой клетки досаждатель кружит.
    pub bound_origin: Option<[i32; 3]>,
    /// `Vex.isCharging`: рывок к цели (видят клиенты).
    pub vex_charging: bool,
    /// Цель хозяина (`Vex.owner`), снятая перед тиком.
    pub owner_target: Option<u128>,
    /// `Vex`: срок жизни истёк — удалить без лута (`discard`).
    pub discard: bool,
    /// `IronGolem.offerFlowerTick`: 400 тиков показа цветка.
    pub offer_flower: i32,
    /// `OfferFlowerGoal.entity`: UUID кандидата (житель или медный голем).
    pub offer_target: Option<u128>,
    /// `CopperGolem.EQUIPMENT_SLOT_ANTENNA` (`EquipmentSlot.SADDLE`).
    pub antenna: Option<Stack>,
    /// Текущая фаза `EnderDragonPhase`.
    pub dragon_phase: u8,
    /// Фазы и полёт дракона.
    pub dragon: Option<Box<DragonMind>>,
    /// Следующий удар придётся дракону в голову или шею.
    pub dragon_head_hit: bool,
    /// Живых кристаллов Края: шанс посадки `1/(кристаллы + 3)`; `-1` — дракон
    /// не из боя (`getDragonFight() == null`).
    pub dragon_crystals: i32,
    /// `PatrollingMonster.patrolling`: идёт в патруле (спавн `PATROL`).
    pub patrolling: bool,
    /// `PatrollingMonster.patrolLeader`: ведёт патруль.
    pub patrol_leader: bool,
    /// `PatrollingMonster.patrolTarget`.
    pub patrol_target: Option<[i32; 3]>,
    /// `Raider`: `Wave`, `CanJoinRaid`, `RaidId` (NBT).
    pub raider_wave: i32,
    pub raider_can_join: bool,
    pub raider_raid_id: Option<i32>,
    /// Снимок рейда для целей разбойника: рейд активен и не окончен,
    /// окончен поражением, центр волны, зов извне деревни, живой капитан.
    pub raider_raid_ongoing: bool,
    pub raider_raid_lost: bool,
    pub raider_raid_calling: bool,
    pub raider_raid_center: Option<[f64; 3]>,
    pub raider_raid_has_leader: bool,
    /// `Raider.IS_CELEBRATING` (метаданные 16, bool).
    pub raider_celebrating: bool,
    /// Домашние POI деревни для `RaiderMoveThroughVillageGoal`.
    pub raid_homes: Vec<[i32; 3]>,
    /// `Entity.isPassenger`: едет на транспорте (праздник не прыгает).
    pub passenger: bool,
    /// Скакун, которым правит этот моб ([`riding::take_reins`]).
    pub steed: Option<Box<riding::Steed>>,
    /// Мобом правит всадник-моб: свои цели ходьбы и взгляда стоят
    /// (`Mob.updateControlFlags`).
    pub led: bool,
    /// `Witch`: кулдаун лечения союзников (`RangedAttackGoal`, 60 тиков).
    pub witch_heal_cooldown: u32,
    /// `Witch.usingTime`: тики питья зелья (0 — не пьёт).
    pub witch_drink_time: i32,
    /// Какое зелье пьёт: 1 лечение, 2 огнестойкость, 3 скорость, 4 подводное дыхание.
    pub witch_drink_kind: u8,
    /// `DropChances` по тем же слотам; > 1 — предмет сохраняется всегда.
    pub drop_chances: [f32; 6],
    /// Множитель скорости от `Speed`/`Slowness` (пересчитывается в тике).
    pub effect_speed: f64,
    /// Штраф урона от `Weakness`.
    pub effect_weakness: f32,
    /// Уровень `Levitation` и `Slow Falling` (пересчитываются в тике).
    pub levitation: Option<u8>,
    pub slow_falling: bool,
    /// `Entity.stuckSpeedMultiplier`: вязкий блок замедлит следующий шаг.
    pub stuck: [f64; 3],
    /// Умер в этом тике: `deathTime` пойдёт со следующего.
    pub just_died: u8,
    /// Рамка в воде и в лаве на начало тика; `None` — смотреть клетку ног.
    pub wet: Option<(bool, bool)>,
    /// Жидкость глубже `getFluidJumpThreshold`: пора всплывать.
    pub deep: Option<bool>,
    /// Крипер: `swell`, `swellDir`, `maxSwell`, `explosionRadius`, заряжен, подожжён.
    pub swell: i32,
    pub swell_dir: i32,
    pub max_swell: i32,
    pub explosion_radius: i32,
    pub powered: bool,
    pub ignited: bool,
    /// Скелет: тики натяжения лука (`getTicksUsingItem`); `None` — не тянет.
    pub using_item: Option<i32>,
    /// `PolarBear.isStanding` и тики до следующего рыка.
    pub bear_standing: bool,
    pub bear_growl: u8,
    /// Дельфин: кого из правящих лодкой или наутилусом сопровождает.
    pub escort: Option<(u128, [f64; 3], f32)>,
    /// `recentKineticEnemies`: кого копьё задело и на каком тике.
    pub stabbed: Vec<(u128, u32)>,
    /// Место на прошлом тике тарана: `getKnownSpeed`.
    pub stab_from: Option<[f64; 3]>,
    /// Слизень: размер (`AbstractCubeMob.ID_SIZE`, 1..127), прошлое
    /// касание земли (`wasOnGround`) и `CubeMobMoveControl`.
    pub cube_size: i32,
    /// Серный куб: состояние архетипа, фитиль и таймеры.
    pub sulfur: sulfur::State,
    pub squid: squid::State,
    pub was_on_ground: bool,
    pub cube: cube::CubeMove,
    /// Цели слизня, запрещённые плагином на этот тик ([`VETO_SWIM`] и соседи).
    pub vetoed: u8,
}

#[chunkwake_units::own_unit]
impl Mob {
    pub fn new(species: Species, pos: [f64; 3], uuid: u128) -> Self {
        let (goals, targets) = goals::for_species(species);
        // `Horse.randomizeAttributes`: три броска на скорость и прыжок.
        // `AbstractChestedHorse.randomizeAttributes` катает только здоровье.
        let horse = species == Species::Horse;
        let chested = matches!(
            species,
            Species::Donkey | Species::Mule | Species::Llama | Species::TraderLlama
        );
        let equine = chested || horse || species == Species::SkeletonHorse;
        let roll = |n: u32| rand::random::<u32>() % n;
        let horse_health = if chested || horse {
            15.0 + roll(8) as f32 + roll(9) as f32
        } else {
            species.max_health()
        };
        let horse_speed = if horse {
            (0.45
                + rand::random::<f64>() * 0.3
                + rand::random::<f64>() * 0.3
                + rand::random::<f64>() * 0.3)
                * 0.25
        } else if species == Species::ZombieHorse {
            // `createBaseHorseAttributes`; случайные раздаёт `finalizeSpawn`.
            f64::from(0.225f32)
        } else {
            species.speed()
        };
        let horse_jump = if horse || species == Species::SkeletonHorse {
            0.4 + (rand::random::<f64>() + rand::random::<f64>() + rand::random::<f64>()) * 0.2
        } else if chested {
            0.5
        } else {
            0.7
        };
        let horse_variant = if horse { roll(7) as u8 } else { 0 };
        let horse_markings = if horse { roll(5) as u8 } else { 0 };
        // `Llama.setRandomStrength`: 1..5, в 4% случаев верхняя граница 5.
        let llama = matches!(species, Species::Llama | Species::TraderLlama);
        let llama_strength = if llama {
            1 + roll(if rand::random::<f32>() < 0.04 { 5 } else { 3 }) as u8
        } else {
            0
        };
        let llama_variant = if llama { roll(4) as u8 } else { 0 };
        let health = if species == Species::SulfurCube {
            8.0
        } else if equine {
            horse_health
        } else {
            species.max_health()
        };
        Self {
            species,
            uuid,
            pos,
            vel: [0.0; 3],
            yaw: 0.0,
            head_yaw: 0.0,
            pitch: 0.0,
            health,
            on_ground: false,
            column: None,
            invulnerable: 0,
            invulnerable_duration: crate::rules::INVULNERABLE,
            absorption: 0.0,
            body_size: None,
            no_physics: false,
            from_bucket: false,
            crystal_beam: None,
            crystal_no_bottom: false,
            piglin_dancing: false,
            crossbow_charging: false,
            wither_invul: 0,
            wither_break: 0,
            wither_burst: false,
            wither_target_ids: [0; 3],
            wither_heads: None,
            dragon_in_wall: false,
            dragon_crystal: None,
            last_damage: 0.0,
            death_time: 0,
            age: 0,
            moistness: 2400,
            love: 0,
            sheared: false,
            color: 0,
            goals,
            targets,
            tick_count: 0,
            look_ctl: LookControl::default(),
            aggressive: false,
            last_hurt_by: None,
            struck: None,
            last_damage_source: None,
            impact: None,
            killing: None,
            loot_table: None,
            last_damage_kind: "",
            out: Vec::new(),
            chicken_jockey: false,
            egg_time: if species == Species::Chicken {
                Self::next_egg_time()
            } else {
                6000
            },
            custom_name: None,
            target: None,
            strike: None,
            touch_strikes: Vec::new(),
            no_action: 0,
            persistent: false,
            can_break_doors: false,
            can_pick_up_loot: matches!(species, Species::Piglin | Species::PiglinBrute),
            no_ai: false,
            resting: 0,
            born_tick: 0,
            born_job: 0,
            silent: false,
            immune: false,
            ridden: false,
            leash: None,
            caravan_head: None,
            caravan_tail: None,
            horizontal_collision: false,
            tamed: false,
            owner: None,
            wolf_teleport_to: None,
            // `Shulker` висит на блоке.
            no_gravity: species == Species::Shulker,
            weather_state: WeatherState::Unaffected,
            next_weather_age: -1,
            ticks: 0,
            statue: false,
            golem_last_lightning: None,
            golem_state: GOLEM_STATE_IDLE,
            opened_chest_pos: None,
            transport_cooldown: if species == Species::CopperGolem {
                Some(60 + (rand::random::<u32>() % 40) as i32)
            } else {
                None
            },
            transport_visited: None,
            transport_unreachable: None,
            transport_target: None,
            transport_state: TRANSPORT_TRAVELLING,
            transport_interaction: TRANSPORT_INTERACT_NONE,
            transport_ticks: 0,
            transport_ops: Vec::new(),
            ambient: 0,
            blaze_step: 0,
            blaze_time: 0,
            blaze_last_seen: 0,
            blaze_charged: false,
            enderman_target_since: (0, None),
            enderman_teleport: false,
            enderman_teleport_attempts: 0,
            enderman_toward: None,
            enderman_chase: 0,
            enderman_watched: Vec::new(),
            enderman_spared: None,
            enderman_stared: false,
            enderman_hands: false,
            carried_block: None,
            ghast_charge: 0,
            ghast_charging: false,
            shulker_attach: 0,
            shulker_peek: 0,
            shulker_peek_amount: 0.0,
            shulker_color: 16,
            shulker_attack_time: 20,
            shulker_peek_time: 0,
            shulker_teleport: false,
            shulker_hit: false,
            effect_veto: 0,
            bat_resting: species == Species::Bat,
            bat_target: None,
            bat_disturbed: false,
            enderman_stare: None,
            enderman_escape: "",
            phantom_size: 0,
            phantom_anchor: None,
            phantom_move_target: [0.0; 3],
            phantom_phase: PHANTOM_CIRCLE,
            phantom_speed: 0.1,
            phantom_spawning_entity: None,
            should_burn_in_day: true,
            endermite_life: 0,
            hoglin_overworld_time: 0,
            immune_to_zombification: false,
            player_created: false,
            has_pumpkin: true,
            piglin_admiring: 0,
            piglin_admiring_disabled: 0,
            mood: Default::default(),
            piglin_cannot_hunt: false,
            piglin_hunted_recently: 0,
            hoglin_cannot_be_hunted: false,
            vindicator_johnny: false,
            silverfish_wake: 0,
            silverfish_wake_ready: false,
            husk_water_time: -1,
            husk_conversion_time: -1,
            follow_bonus: 0.0,
            knock_bonus: 0.0,
            left_handed: false,
            rabbit_variant: 0,
            axolotl_variant: 0,
            salmon_size: SALMON_MEDIUM,
            reinforcement_chance: 0.0,
            eye_in_water: false,
            in_powder_snow: false,
            was_in_powder_snow: false,
            freezing_time: 0,
            freezing_conversion: -1,
            warm_clothes: false,
            throws: false,
            seeks_land: false,
            dives: false,
            rises: false,
            swims: false,
            creaking_observed: false,
            flee_from: None,
            creaking_home: None,
            creaking_tearing: 0,
            creaking_shrug: 0,
            glow_dark: 0,
            pose: 0,
            rabbit_jump_delay: 0,
            armadillo_state: ARMADILLO_IDLE,
            armadillo_state_time: 0,
            armadillo_scute_time: 6000 + (rand::random::<u32>() % 6000) as i32,
            armadillo_next_peek: 0,
            armadillo_danger_was_around: false,
            ocelot_trusting: false,
            fox_variant: FOX_RED,
            fox_flags: 0,
            fox_trusted: [None, None],
            goat_screaming: false,
            goat_left_horn: true,
            goat_right_horn: true,
            panda_main_gene: PANDA_NORMAL,
            panda_hidden_gene: PANDA_NORMAL,
            panda_flags: 0,
            panda_unhappy: 0,
            panda_sneeze: 0,
            panda_eat: 0,
            panda_scared: false,
            panda_roll: 0,
            panda_roll_push: [0.0; 2],
            panda_got_bamboo: false,
            panda_did_bite: false,
            panda_breed_wait: 0,
            panda_gaze: None,
            frog_variant: FROG_TEMPERATE,
            frog_tongue_target: -1,
            frog_pregnant: false,
            sniffer_state: SNIFFER_IDLING,
            sniffer_seed_tick: 0,
            sniffer_explored: Vec::new(),
            strider_boost: 0,
            strider_suffocating: false,
            strider_boost_time: 0,
            strider_boosting: false,
            steer_held: false,
            turtle_has_egg: false,
            turtle_laying: false,
            turtle_home: None,
            turtle_going_home: false,
            turtle_travel: None,
            school_leader: None,
            school_size: 1,
            got_fish: false,
            treasure: None,
            air: 4800,
            stroll_now: false,
            guardian_moving: false,
            turtle_egg_counter: 0,
            allay_dancing: false,
            allay_can_duplicate: true,
            allay_duplication_cooldown: 0,
            allay_liked: None,
            allay_note_block: None,
            allay_note_block_until: 0,
            allay_throw_cooldown: 0,
            age_locked: false,
            fed_timer: 0,
            age_lock_particle_timer: 0,
            camel_dash: false,
            camel_last_pose_tick: 0,
            level_now: 0,
            rider_forward: false,
            panic_end: 0,
            camel_dash_ticks: 0,
            camel_dash_cooldown: 0,
            horse_temper: 0,
            horse_tame_threshold: -1,
            horse_tame_check: 0,
            horse_bred: false,
            horse_eating: false,
            horse_standing: false,
            horse_rearing: 0,
            horse_mouth: 0,
            horse_variant,
            horse_markings,
            horse_health,
            horse_speed,
            horse_jump,
            horse_saddle: false,
            cat_variant: CAT_VARIANT_BLACK,
            cat_sound_variant: CAT_SOUND_CLASSIC,
            cat_collar: 14,
            cat_lying: false,
            cat_relaxed: false,
            wolf_begging: false,
            hidden: false,
            raider_raid_active: false,
            cat_relax_ticks: 0,
            cat_relax_target: None,
            cat_relax_owner_pos: None,
            cat_relax_owner_slept: false,
            cat_sit_target: None,
            cat_sit_next: 0,
            cat_lie_target: None,
            cat_lie_next: 0,
            wolf_variant: WOLF_VARIANT_PALE,
            nautilus_warm: false,
            nautilus_dash_cooldown: 0,
            nautilus_input: 0,
            nautilus_angry_at: None,
            nautilus_anger_ttl: 0,
            nautilus_hunt_cooldown: None,
            nautilus_charge_cooldown: None,
            nautilus_charge: None,
            ghast: matches!(species, Species::Ghast | Species::HappyGhast).then(Box::default),
            home: None,
            nautilus_fight: false,
            wolf_sound_variant: WOLF_SOUND_CLASSIC,
            wolf_collar: 14,
            parrot_variant: PARROT_VARIANT_RED_BLUE,
            cow_variant: COW_VARIANT_TEMPERATE,
            cow_sound_variant: COW_SOUND_CLASSIC,
            pig_variant: PIG_VARIANT_TEMPERATE,
            pig_sound_variant: PIG_SOUND_CLASSIC,
            chicken_variant: CHICKEN_VARIANT_TEMPERATE,
            chicken_sound_variant: CHICKEN_SOUND_CLASSIC,
            fox_crouch: 0,
            egg_ask: false,
            egg_spot: None,
            fox_ticks_since_eaten: 0,
            more_carrot_ticks: 0,
            mooshroom_brown: false,
            mooshroom_stew_effect: None,
            mooshroom_last_lightning: None,
            skeleton_trap: false,
            skeleton_trap_time: 0,
            llama_strength,
            llama_variant,
            trader_despawn_delay: if species == Species::TraderLlama {
                47_999
            } else {
                0
            },
            guardian_attack_time: -10,
            guardian_beam: false,
            guardian_target_id: 0,
            guardian_last_target: None,
            anger_time: 0,
            // `persistentAngerEndTime` — простое поле, у волка и пчелы его
            // задаёт `defineSynchedData`.
            anger_end: match species {
                Species::IronGolem
                | Species::PolarBear
                | Species::Enderman
                | Species::ZombifiedPiglin => 0,
                _ => -1,
            },
            angry_at: None,
            axolotl_play_dead: 0,
            axolotl_air: 6000,
            in_water: false,
            has_nectar: false,
            crops_grown: 0,
            flower_target: None,
            hive_pos: None,
            enter_hive: None,
            hive_wait: 0,
            has_stung: false,
            time_since_sting: 0,
            tropical_variant: 0,
            carried_item: None,
            item_target: None,
            item_target_id: None,
            play_ticks: 0,
            puff_state: 0,
            inflate: 0,
            deflate: 0,
            sonic_cooldown: 0,
            sonic_charge: 0,
            sonic_target: None,
            warden_anger: Vec::new(),
            knock: None,
            wounds: Vec::new(),
            strikes: Vec::new(),
            warden_highest_anger: 0,
            warden_client_anger: 0,
            warden_vibration_cooldown: 0,
            warden_recent_projectile: 0,
            warden_roar_target: None,
            warden_roar_remaining: 0,
            warden_emerge: 0,
            warden_dig: 0,
            warden_dig_cooldown: WARDEN_DIG_COOLDOWN,
            spell_cast: 0,
            evoker_spell: 0,
            ravager_attack_tick: 0,
            ravager_stun_tick: 0,
            ravager_roar_tick: 0,
            limited_life: 0,
            bound_origin: None,
            vex_charging: false,
            owner_target: None,
            discard: false,
            offer_flower: 0,
            offer_target: None,
            antenna: None,
            dragon_phase: DRAGON_HOVERING,
            dragon: None,
            dragon_head_hit: false,
            dragon_crystals: -1,
            patrolling: false,
            patrol_leader: false,
            patrol_target: None,
            raider_wave: 0,
            raider_can_join: false,
            raider_raid_id: None,
            raider_raid_ongoing: false,
            raider_raid_lost: false,
            raider_raid_calling: false,
            raider_raid_center: None,
            raider_raid_has_leader: false,
            raider_celebrating: false,
            raid_homes: Vec::new(),
            passenger: false,
            steed: None,
            led: false,
            witch_heal_cooldown: 0,
            witch_drink_time: 0,
            witch_drink_kind: 0,
            nav: navigation_for(species),
            move_ctl: MoveControl::default(),
            move_speed: 0.0,
            zza: 0.0,
            yya: 0.0,
            jump: false,
            no_jump_delay: 0,
            needs_sync: false,
            xxa: 0.0,
            climbing: false,
            on_fire: false,
            effects: Vec::new(),
            villager_kind: "minecraft:plains".into(),
            villager_profession: "minecraft:none".into(),
            villager_level: 1,
            villager_xp: 0,
            villager_offers_nbt: None,
            mannequin: (species == Species::Mannequin).then(Default::default),
            villager_gossips_nbt: None,
            conversion_time: -1,
            conversion_starter: None,
            equipment: [None; 6],
            attrs: None,
            body_armor: None,
            sitting: false,
            chested: false,
            chest_items: [None; 15],
            drop_chances: [DEFAULT_DROP_CHANCE; 6],
            effect_speed: 1.0,
            effect_weakness: 0.0,
            levitation: None,
            slow_falling: false,
            stuck: [0.0; 3],
            just_died: 0,
            wet: None,
            deep: None,
            swell: 0,
            swell_dir: -1,
            max_swell: 30,
            explosion_radius: 3,
            powered: false,
            ignited: false,
            using_item: None,
            bear_standing: false,
            bear_growl: 0,
            escort: None,
            stabbed: Vec::new(),
            stab_from: None,
            cube_size: if species == Species::SulfurCube { 2 } else { 1 },
            sulfur: sulfur::State::default(),
            squid: squid::State::default(),
            was_on_ground: false,
            cube: cube::CubeMove::default(),
            vetoed: 0,
        }
    }

    /// Скорость с поправкой детёныша зомби (`Zombie.SPEED_MODIFIER_BABY`: +50 % базы).
    pub fn speed(&self) -> f64 {
        (self.attr("minecraft:movement_speed", self.base_speed()) + self.attack_rush())
            * self.effect_speed
    }

    pub(super) fn base_speed(&self) -> f64 {
        if self.species.is_cube() {
            cube::speed(self.cube_size)
        } else if matches!(self.species, Species::Horse | Species::ZombieHorse) {
            self.horse_speed
        } else if self.species == Species::Panda && self.panda_variant() == PANDA_LAZY {
            // `Panda.setAttributes`: ленивая панда медленнее (0.07).
            0.07
        } else if self.species.is_zombie_like() && self.is_baby() {
            self.species.speed() * 1.5
        } else {
            self.species.speed()
        }
    }

    /// Значение атрибута: база вида с правками и снаряжением.
    #[inline]
    pub fn attr(&self, name: &str, base: f64) -> f64 {
        match &self.attrs {
            None => base,
            Some(a) => a.value(name, base),
        }
    }

    /// `random_spawn_bonus` — случайная прибавка `finalizeSpawn`. Она есть у
    /// каждого моба, поэтому лежит в поле, а не в [`Self::attrs`]: величина и
    /// операция (`add_value` = 0, `add_multiplied_base` = 1).
    fn spawn_bonus(&self, name: &str) -> Option<(f64, i32)> {
        let (amount, op) = match name {
            "minecraft:follow_range" => (self.follow_bonus, 1),
            "minecraft:knockback_resistance" => (self.knock_bonus, 0),
            _ => return None,
        };
        (amount != 0.0).then_some((amount, op))
    }

    /// Правка атрибута вместе со случайной прибавкой; `None` — правок нет.
    pub fn attr_state(&self, name: &str) -> Option<chunkwake_mechanics::attributes::AttrState> {
        let mut state = self.attrs.as_ref().and_then(|a| a.state(name)).cloned();
        if let Some((amount, op)) = self.spawn_bonus(name) {
            state.get_or_insert_default().modifiers.push(
                chunkwake_mechanics::attributes::AttrMod {
                    id: SPAWN_BONUS.into(),
                    amount,
                    op,
                    transient: false,
                },
            );
        }
        state
    }

    /// Атрибуты для записи в мир: правки, прибавки и подмога зомби.
    pub fn attr_states(&self) -> Vec<(String, chunkwake_mechanics::attributes::AttrState)> {
        let mut out = self.attrs.as_ref().map_or(Vec::new(), |a| a.states.clone());
        for name in ["minecraft:follow_range", "minecraft:knockback_resistance"] {
            if self.spawn_bonus(name).is_some() {
                out.retain(|(n, _)| n != name);
                out.extend(self.attr_state(name).map(|s| (name.to_owned(), s)));
            }
        }
        // Без `finalizeSpawn` атрибут не тронут, и ваниль его не пишет.
        let rolled = if self.species.is_zombie_like() && self.reinforcement_chance != 0.0 {
            vec![("minecraft:spawn_reinforcements", self.reinforcement_chance)]
        } else if self.species == Species::ZombieHorse {
            let mut list = vec![("minecraft:movement_speed", self.horse_speed)];
            if self.horse_jump != 0.7 {
                list.push(("minecraft:jump_strength", self.horse_jump));
            }
            list
        } else {
            Vec::new()
        };
        for (name, base) in rolled {
            match out.iter_mut().find(|(n, _)| n == name) {
                Some((_, s)) => s.base = s.base.or(Some(base)),
                None => out.push((
                    name.into(),
                    chunkwake_mechanics::attributes::AttrState {
                        base: Some(base),
                        modifiers: Vec::new(),
                    },
                )),
            }
        }
        out
    }

    /// Обратно к [`Self::attr_states`]: одинокая прибавка уходит в поле.
    pub fn set_attr_states(
        &mut self,
        mut states: Vec<(String, chunkwake_mechanics::attributes::AttrState)>,
    ) {
        (self.follow_bonus, self.knock_bonus) = (0.0, 0.0);
        states.retain_mut(|(name, s)| {
            let zombie_horse = self.species == Species::ZombieHorse;
            let own = match name.as_str() {
                "minecraft:spawn_reinforcements" => Some(&mut self.reinforcement_chance),
                "minecraft:movement_speed" if zombie_horse => Some(&mut self.horse_speed),
                "minecraft:jump_strength" if zombie_horse => Some(&mut self.horse_jump),
                _ => None,
            };
            if let Some(own) = own
                && let Some(base) = s.base.take()
            {
                *own = base;
            }
            if s.is_empty() {
                return false;
            }
            let [only] = s.modifiers.as_slice() else {
                return !s.is_empty();
            };
            if s.base.is_some() || only.id != SPAWN_BONUS {
                return true;
            }
            match (name.as_str(), only.op) {
                ("minecraft:follow_range", 1) => self.follow_bonus = only.amount,
                ("minecraft:knockback_resistance", 0) => self.knock_bonus = only.amount,
                _ => return true,
            }
            false
        });
        if !states.is_empty() || self.attrs.is_some() {
            self.attrs.get_or_insert_default().states = states;
        }
    }

    /// `LivingEntity.getAttributeValue(KNOCKBACK_RESISTANCE)`.
    pub fn knockback_resistance(&self) -> f64 {
        self.attr(
            "minecraft:knockback_resistance",
            self.species.info().knockback_resistance,
        ) + self.knock_bonus
    }

    /// `Rabbit.Variant.EVIL`: кролик-убийца.
    pub fn killer_rabbit(&self) -> bool {
        self.species == Species::Rabbit && self.rabbit_variant == crate::RABBIT_EVIL
    }

    /// `Rabbit.setVariant`: убийца получает имя и цели охотника.
    pub fn set_rabbit_variant(&mut self, variant: u8) {
        let was = self.killer_rabbit();
        self.rabbit_variant = variant;
        if was == self.killer_rabbit() {
            return;
        }
        (self.goals, self.targets) = if was {
            goals::for_species(Species::Rabbit)
        } else {
            goals::killer_rabbit()
        };
        if !was && self.custom_name.is_none() {
            self.custom_name = Some(r#"{"translate":"entity.minecraft.killer_bunny"}"#.into());
        }
    }

    /// База брони: у магмового куба — тройной размер (`MagmaCube.setSize`).
    fn base_armor(&self) -> f64 {
        if self.species == Species::MagmaCube {
            f64::from(self.cube_size * 3)
        } else if self.killer_rabbit() {
            8.0
        } else {
            self.species.info().armor
        }
    }

    /// База атрибута до правок; `None` — как в реестре.
    pub fn attr_base(&self, name: &str) -> Option<f64> {
        let info = self.species.info();
        Some(match name {
            "minecraft:max_health" => f64::from(self.base_max_health()),
            "minecraft:movement_speed" => self.base_speed(),
            "minecraft:attack_damage" => f64::from(self.base_attack_damage()),
            "minecraft:follow_range" => self.species.follow_range(),
            "minecraft:armor" => self.base_armor(),
            "minecraft:knockback_resistance" => info.knockback_resistance,
            "minecraft:attack_knockback" => match self.species {
                Species::Hoglin | Species::Zoglin => 1.0,
                Species::Ravager | Species::Warden => 1.5,
                _ => return None,
            },
            "minecraft:step_height" => info.step_height,
            "minecraft:safe_fall_distance" => f64::from(self.species.safe_fall()),
            "minecraft:jump_strength"
                if self.is_equine() || self.species == Species::ZombieHorse =>
            {
                self.horse_jump
            }
            "minecraft:spawn_reinforcements" => self.reinforcement_chance,
            _ => return None,
        })
    }

    pub fn is_equine(&self) -> bool {
        matches!(
            self.species,
            Species::Horse
                | Species::Donkey
                | Species::Mule
                | Species::SkeletonHorse
                | Species::Llama
                | Species::TraderLlama
        )
    }

    /// Правит атрибут (`/attribute`, плагины). Здоровье выше нового
    /// максимума срезается, как в `LivingEntity.onAttributeUpdated`.
    pub fn edit_attr(
        &mut self,
        name: &str,
        change: impl FnOnce(&mut chunkwake_mechanics::attributes::AttrState),
    ) {
        // Прибавку могут снять или сменить: дальше она живёт в общем списке.
        if self.spawn_bonus(name).is_some() {
            let state = self.attr_state(name).unwrap_or_default();
            if name == "minecraft:follow_range" {
                self.follow_bonus = 0.0;
            } else {
                self.knock_bonus = 0.0;
            }
            let attrs = self.attrs.get_or_insert_default();
            attrs.edit(name, |s| *s = state);
        }
        self.attrs.get_or_insert_default().edit(name, change);
        if name == "minecraft:max_health" {
            self.health = self.health.min(self.max_health());
        }
    }

    pub fn follow_range(&self) -> f64 {
        let base = self.species.follow_range();
        self.attr("minecraft:follow_range", base) + base * self.follow_bonus
    }

    pub fn step_height(&self) -> f64 {
        self.attr("minecraft:step_height", self.species.info().step_height)
    }

    pub fn safe_fall(&self) -> f32 {
        self.attr(
            "minecraft:safe_fall_distance",
            f64::from(self.species.safe_fall()),
        ) as f32
    }

    /// Атрибут `scale`: рамка, глаза и рост.
    pub(super) fn scale(&self) -> f64 {
        self.attr("minecraft:scale", 1.0)
    }

    /// Снаряжение в порядке [`chunkwake_mechanics::attributes`]: шесть слотов и броня скакуна.
    pub fn worn(&self) -> [Option<Stack>; 7] {
        let e = &self.equipment;
        [e[0], e[1], e[2], e[3], e[4], e[5], self.body_armor]
    }

    /// `LivingEntity.actuallyHurt` до поглощения: броня, Сопротивление, чары.
    pub(super) fn absorb(&self, amount: f32, src: &Source) -> f32 {
        let mut left = amount;
        if !chunkwake_mechanics::attributes::bypasses_armor(src.kind) {
            let armor = self.attr("minecraft:armor", self.base_armor()) as f32;
            if armor > 0.0 {
                left = chunkwake_mechanics::survival::after_armor_effective(
                    left,
                    armor,
                    self.attr("minecraft:armor_toughness", 0.0) as f32,
                    chunkwake_mechanics::survival::breach_effectiveness(src.breach),
                );
            }
        }
        let id = RESISTANCE_EFFECT.load(std::sync::atomic::Ordering::Relaxed);
        if id >= 0
            && !matches!(
                src.kind,
                "minecraft:out_of_world" | "minecraft:generic_kill" | "minecraft:starve"
            )
            && let Some(level) = effect_amplifier(self, id)
        {
            left = chunkwake_mechanics::survival::resisted(left, Some(level), false);
        }
        if let Some(a) = &self.attrs
            && !matches!(src.kind, "minecraft:sonic_boom" | "minecraft:starve")
        {
            let kind = match src.kind {
                "" => "minecraft:generic",
                "poison" => "minecraft:magic",
                "melting" => "minecraft:on_fire",
                "sweep" => "minecraft:player_attack",
                kind => kind,
            };
            left = chunkwake_mechanics::enchanting::after_protection(
                left,
                a.protection(&self.worn(), kind),
            );
        }
        left
    }

    /// `Phantom.setPhantomSize`: `Mth.clamp(size, 0, 64)`; рамка и урон
    /// пересчитываются из поля (`refreshDimensions`/`ATTACK_DAMAGE`).
    pub fn set_phantom_size(&mut self, size: i32) {
        self.phantom_size = size.clamp(0, PHANTOM_MAX_SIZE);
    }

    /// `Phantom.getDefaultDimensions`: `EntityDimensions.scale(1 + 0.15 × size)`.
    pub(super) fn phantom_scale(&self) -> f64 {
        1.0 + 0.15 * f64::from(self.phantom_size)
    }

    /// `Entity.getFluidJumpThreshold`.
    pub fn float_threshold(&self) -> f64 {
        if self.eye_height() < 0.4 { 0.0 } else { 0.4 }
    }

    /// Высота глаз над ногами с учётом детёныша.
    pub fn eye_height(&self) -> f64 {
        let eye = self.unscaled_eye_height();
        if self.attrs.is_none() {
            return eye;
        }
        eye * self.scale()
    }

    pub(super) fn unscaled_eye_height(&self) -> f64 {
        if self.species == Species::Mannequin {
            return mannequin::pose_dimensions(self).2;
        }
        let eye = self.species.eye_height();
        if self.species == Species::HappyGhast && self.is_baby() {
            return 0.46875;
        }
        if self.species == Species::Phantom {
            return eye * self.phantom_scale();
        }
        if self.species == Species::Salmon {
            return eye * salmon_scale(self.salmon_size);
        }
        if self.species.is_cube() {
            return eye * f64::from(self.cube_size);
        }
        if self.species == Species::Pufferfish {
            let k = match self.puff_state {
                0 => 0.5,
                1 => 0.7,
                _ => 1.0,
            };
            return eye * k;
        }
        if self.species.is_camel() {
            if self.is_baby() {
                return if self.camel_last_pose_tick < 0 {
                    0.41
                } else {
                    1.38
                };
            }
            if self.camel_last_pose_tick < 0 {
                return 0.845;
            }
        }
        if self.is_baby() && self.species != Species::Tadpole {
            eye * baby_scale(self.species)
        } else {
            eye
        }
    }

    pub fn eye(&self) -> [f64; 3] {
        [self.pos[0], self.pos[1] + self.eye_height(), self.pos[2]]
    }

    pub fn is_baby(&self) -> bool {
        self.age < 0 && self.species != Species::CamelHusk
    }

    /// `Warden.VibrationUser.getListenableEvents` (`#minecraft:warden_can_listen`):
    /// все события с ненулевой частотой, кроме взмаха крыльев (`flap`).
    pub fn warden_can_listen(event: &str) -> bool {
        matches!(
            event,
            "minecraft:shriek" | "minecraft:sculk_sensor_tendrils_clicking"
        ) || chunkwake_mechanics::redstone::vibration_frequency(event) > 0
            && event != "minecraft:flap"
    }

    /// `Warden.isDiggingOrEmerging`: неуязвим, глух и неподвижен.
    pub fn warden_burrowed(&self) -> bool {
        self.warden_emerge > 0 || self.warden_dig > 0
    }

    /// `WardenAi.setDigCooldown`: потревоженный страж остаётся наверху.
    pub fn warden_stay(&mut self) {
        if self.warden_dig_cooldown > 0 {
            self.warden_dig_cooldown = WARDEN_DIG_COOLDOWN;
        }
    }

    /// `Emerging` и `Digging` за тик; `true` — страж начал закапываться.
    pub fn warden_burrow_tick(&mut self) -> bool {
        if self.warden_emerge > 0 {
            self.warden_emerge -= 1;
            if self.warden_emerge == 0 {
                self.pose = POSE_STANDING;
            }
            return false;
        }
        if self.warden_dig > 0 {
            self.warden_dig -= 1;
            self.discard |= self.warden_dig == 0;
            return false;
        }
        if self.target.is_some() || self.persistent || self.custom_name.is_some() {
            self.warden_stay();
        }
        self.warden_dig_cooldown = self.warden_dig_cooldown.saturating_sub(1);
        if self.warden_dig_cooldown > 0
            || self.target.is_some()
            || self.warden_roar_remaining > 0
            || !self.nav.is_done()
            || !self.on_ground && !self.in_water
        {
            return false;
        }
        if self.on_ground {
            self.pose = POSE_DIGGING;
            self.warden_dig = WARDEN_DIG_TICKS;
        } else {
            self.discard = true;
        }
        true
    }

    /// `canBeLeashed` с учётом состояния; скакуна под мобом проверяет сервер.
    pub fn can_be_leashed(&self) -> bool {
        match self.species {
            Species::SulfurCube => self.body_armor.is_some(),
            Species::Wolf => self.anger_time == 0,
            s => s.can_be_leashed(),
        }
    }

    /// `Turtle.canFallInLove`: черепаха с яйцом (`has_egg`) больше не идёт в любовь.
    pub fn can_fall_in_love(&self) -> bool {
        !matches!(
            self.species,
            Species::CamelHusk | Species::HappyGhast | Species::SulfurCube
        ) && self.age == 0
            && self.love == 0
            && !(self.species == Species::Turtle && self.turtle_has_egg)
    }

    /// `AngerLevel.byAnger`: 0 — CALM (<40), 1 — AGITATED (40..79),
    /// 2 — ANGRY (>=80). `MAX_ANGER` = 150.
    pub fn warden_anger_level(anger: u32) -> u8 {
        if anger >= 80 {
            2
        } else if anger >= 40 {
            1
        } else {
            0
        }
    }

    pub fn warden_anger_for(&self, uuid: u128) -> u32 {
        self.warden_anger
            .iter()
            .find(|(u, _)| *u == uuid)
            .map_or(0, |(_, a)| u32::from(*a))
    }

    /// `Warden.getActiveAnger`: злость цели, а без цели — наибольшая.
    pub fn warden_active_anger(&self) -> u32 {
        match self.target {
            Some(t) => self.warden_anger_for(t),
            None => u32::from(self.warden_highest_anger),
        }
    }

    pub fn warden_anger_level_now(&self) -> u8 {
        Self::warden_anger_level(self.warden_active_anger())
    }

    /// `AngerManagement.increaseAnger`: новый уровень, не выше 150.
    pub fn warden_increase_anger(&mut self, uuid: u128, amount: u32) -> u32 {
        self.warden_stay();
        let amount = amount.min(150);
        let now = match self.warden_anger.iter_mut().find(|(u, _)| *u == uuid) {
            Some((_, a)) => {
                *a = (u32::from(*a) + amount).min(150) as u16;
                u32::from(*a)
            }
            None => {
                self.warden_anger.push((uuid, amount as u16));
                amount
            }
        };
        self.warden_highest_anger = self.warden_anger.iter().map(|(_, a)| *a).max().unwrap_or(0);
        now
    }

    pub fn warden_clear_anger(&mut self, uuid: u128) {
        self.warden_anger.retain(|(u, _)| *u != uuid);
        self.warden_highest_anger = self.warden_anger.iter().map(|(_, a)| *a).max().unwrap_or(0);
    }

    /// `AngerManagement.tick`: злость каждого подозреваемого падает на 1,
    /// записи с 0..=1 удаляются.
    pub fn warden_decay_anger(&mut self) {
        self.warden_anger.retain_mut(|(_, a)| {
            if *a <= 1 {
                false
            } else {
                *a -= 1;
                true
            }
        });
        self.warden_highest_anger = self.warden_anger.iter().map(|(_, a)| *a).max().unwrap_or(0);
    }

    /// `AngerManagement.Sorter`: сначала ANGRY, затем игроки, затем по убыванию.
    pub fn warden_sort_anger(&mut self, is_player: impl Fn(u128) -> bool) {
        self.warden_anger.sort_by(|(ua, aa), (ub, ab)| {
            use std::cmp::Ordering;
            let ag_a = Self::warden_anger_level(u32::from(*aa)) == 2;
            let ag_b = Self::warden_anger_level(u32::from(*ab)) == 2;
            if ag_a != ag_b {
                return if ag_a {
                    Ordering::Less
                } else {
                    Ordering::Greater
                };
            }
            let pl_a = is_player(*ua);
            let pl_b = is_player(*ub);
            if pl_a != pl_b {
                return if pl_a {
                    Ordering::Less
                } else {
                    Ordering::Greater
                };
            }
            ab.cmp(aa)
        });
        self.warden_highest_anger = self.warden_anger.iter().map(|(_, a)| *a).max().unwrap_or(0);
    }

    /// Первый подозреваемый из отсортированного списка, которого ещё можно
    /// выбрать целью (`Warden.canTargetEntity`).
    pub fn warden_top_target(&self, targetable: impl Fn(u128) -> bool) -> Option<(u128, u32)> {
        self.warden_anger
            .iter()
            .find(|(u, _)| targetable(*u))
            .map(|(u, a)| (*u, u32::from(*a)))
    }

    /// `Fox.getFlag`.
    pub fn fox_flag(&self, flag: u8) -> bool {
        self.fox_flags & flag != 0
    }

    /// `Fox.setFlag`.
    pub fn set_fox_flag(&mut self, flag: u8, on: bool) {
        if on {
            self.fox_flags |= flag;
        } else {
            self.fox_flags &= !flag;
        }
    }

    /// `Fox.aiStep`: раз в тик считает `ticksSinceEaten`, на 560–600 тиках
    /// жуёт еду в пасти, после 600 — съедает.
    pub fn fox_eat_tick(&mut self, food: bool, rnd: f64) -> FoxEat {
        if self.species != Species::Fox || self.no_ai || !self.alive() {
            return FoxEat::None;
        }
        self.fox_ticks_since_eaten = self.fox_ticks_since_eaten.saturating_add(1);
        if !food || self.target.is_some() || !self.on_ground || self.fox_flag(FOX_SLEEPING) {
            return FoxEat::None;
        }
        if self.fox_ticks_since_eaten > 600 {
            self.fox_ticks_since_eaten = 0;
            return FoxEat::Finish;
        }
        if self.fox_ticks_since_eaten > 560 && rnd < 0.1 {
            return FoxEat::Sound;
        }
        FoxEat::None
    }

    /// `Fox.trusts`.
    pub fn fox_trusts(&self, uuid: u128) -> bool {
        self.species == Species::Fox && self.fox_trusted.contains(&Some(uuid))
    }

    /// Кого защищает питомец: лиса — доверенных игроков, волк — владельца.
    pub fn protects_trusted(&self, uuid: u128) -> bool {
        match self.species {
            Species::Fox => self.fox_trusts(uuid),
            Species::Wolf => self.tamed && self.owner == Some(uuid),
            _ => false,
        }
    }

    /// `Fox.addTrustedEntity`: не больше двух, старые вытесняются.
    pub fn fox_trust(&mut self, uuid: u128) {
        if self.species != Species::Fox || self.fox_trusted.contains(&Some(uuid)) {
            return;
        }
        self.fox_trusted = [Some(uuid), self.fox_trusted[0]];
    }

    /// `Panda.getVariant`: проявившийся ген.
    pub fn panda_variant(&self) -> u8 {
        crate::panda_variant(self.panda_main_gene, self.panda_hidden_gene)
    }

    /// `Panda.getFlag`.
    pub fn panda_flag(&self, flag: u8) -> bool {
        self.panda_flags & flag != 0
    }

    /// `Panda.setFlag`.
    pub fn set_panda_flag(&mut self, flag: u8, on: bool) {
        if on {
            self.panda_flags |= flag;
        } else {
            self.panda_flags &= !flag;
        }
    }

    /// `Panda.canPerformAction`: сидеть/лежать/кататься/есть нельзя.
    pub fn panda_can_act(&self) -> bool {
        !self.panda_flag(PANDA_SITTING)
            && !self.panda_flag(PANDA_ON_BACK)
            && !self.panda_flag(PANDA_ROLLING)
            && self.panda_eat <= 0
            && !self.panda_scared
    }

    /// `Panda.sit` из `tryToSit`: в воде её не зовут.
    pub fn panda_sit(&mut self) {
        self.zza = 0.0;
        self.nav.stop();
        self.set_panda_flag(PANDA_SITTING, true);
    }

    /// `Mob.setSpeed`: скорость и ход вперёд.
    pub fn set_speed(&mut self, s: f32) {
        self.move_speed = f64::from(s);
        self.zza = f64::from(s);
    }

    /// Бежит ли в панике (`PanicGoal.isRunning`, `Mob.isPanicking`).
    pub fn panicking(&self) -> bool {
        self.goals
            .running(|g| matches!(g, goals::Goal::Panic { .. }))
    }

    /// `TransportItemsBetweenContainers.canStillUse`: поведение транспорта
    /// голема активно, когда нет памяти кулдауна, моб не паникует и не на
    /// поводке.
    pub fn transport_active(&self) -> bool {
        self.transport_cooldown.is_none() && !self.panicking() && self.leash.is_none()
    }

    /// Сородич для соседей по тику ([`goals::Kin`]).
    pub fn kin(&self, id: i32) -> Kin {
        Kin {
            id,
            species: self.species,
            pos: self.pos,
            age: self.age,
            in_love: self.love > 0,
            panicking: self.panicking(),
            tamed: self.tamed,
            leashed: self.leash.is_some(),
            caravan_head: self.caravan_head,
            caravan_tail: self.caravan_tail.is_some(),
            armadillo_scared: self.species == Species::Armadillo
                && self.armadillo_state == ARMADILLO_SCARED,
            hunted_recently: self.piglin_hunted_recently > 0,
            school_leader: self.school_leader,
            school_size: self.school_size,
        }
    }

    /// `homePos.closerToCenterThan(position, d)` черепахи.
    pub fn near_home(&self, d: f64) -> bool {
        self.turtle_home
            .is_none_or(|h| super::dist2(h.map(|v| f64::from(v) + 0.5), self.pos) < d * d)
    }

    /// `LivingEntity.DATA_HEALTH_ID`: у кристалла Края на этом месте другое
    /// поле, и клиент от чужого типа отключился бы.
    pub fn synced_health(&self) -> Option<f32> {
        (self.species != Species::EndCrystal).then_some(self.health)
    }

    pub fn alive(&self) -> bool {
        self.death_time == 0 && self.health > 0.0
    }

    /// Ширина и высота с учётом детёныша (`getScale` 0.5).
    pub fn size(&self) -> (f64, f64) {
        let (w, h) = self.unscaled_size();
        if self.attrs.is_none() {
            return (w, h);
        }
        let k = self.scale();
        (w * k, h * k)
    }

    pub(super) fn unscaled_size(&self) -> (f64, f64) {
        if let Some((w, h)) = self.body_size {
            return (f64::from(w), f64::from(h));
        }
        if self.species == Species::Mannequin {
            let (w, h, _) = mannequin::pose_dimensions(self);
            return (w, h);
        }
        let (w, h) = self.species.size();
        if self.warden_burrowed() {
            return (w, 1.0);
        }
        if self.species == Species::Phantom {
            let k = self.phantom_scale();
            return (w * k, h * k);
        }
        if self.species == Species::Salmon {
            let k = salmon_scale(self.salmon_size);
            return (w * k, h * k);
        }
        if self.species.is_cube() {
            let k = f64::from(self.cube_size);
            return (w * k, h * k);
        }
        if self.species == Species::Pufferfish {
            // `Pufferfish.getDefaultDimensions`: масштаб 0.5/0.7/1.0 по `puffState`.
            let k = match self.puff_state {
                0 => 0.5,
                1 => 0.7,
                _ => 1.0,
            };
            return (w * k, h * k);
        }
        if self.species.is_camel() {
            // `Camel.getDefaultDimensions`: детёныш 0.95×1.4, сидящий
            // взрослый ниже на 1.43 блока.
            if self.is_baby() {
                return if self.camel_last_pose_tick < 0 {
                    (0.95, 0.425)
                } else {
                    (0.95, 1.4)
                };
            }
            if self.camel_last_pose_tick < 0 {
                return (w, h - 1.43);
            }
        }
        if self.is_baby() && self.species != Species::Tadpole {
            let k = baby_scale(self.species);
            (w * k, h * k)
        } else if self.species == Species::Shulker && self.shulker_attach == 0 {
            // `Shulker.getDefaultDimensions`: у крепления DOWN рамка растёт
            // вверх на `1 + currentPeekAmount`.
            (w, h * (1.0 + f64::from(self.shulker_peek_amount)))
        } else {
            (w, h)
        }
    }

    /// Атрибут `max_health`: у слизня — квадрат размера (`setSize`), у
    /// серного куба — `4 × размер`.
    pub fn max_health(&self) -> f32 {
        let base = self.base_max_health();
        match &self.attrs {
            None => base,
            Some(a) => a.value("minecraft:max_health", f64::from(base)) as f32,
        }
    }

    /// `TamableAnimal.setTame(tame, true)`: у ручного волка 40 здоровья, и
    /// приручение лечит; у дикого — 8.
    pub fn set_tame(&mut self, tame: bool) {
        self.tamed = tame;
        if self.species != Species::Wolf {
            return;
        }
        let health = if tame { 40.0 } else { 8.0 };
        self.edit_attr("minecraft:max_health", |s| s.base = Some(health));
        if tame {
            self.health = health as f32;
        }
    }

    pub(super) fn base_max_health(&self) -> f32 {
        if self.species == Species::SulfurCube {
            (4 * self.cube_size) as f32
        } else if self.species.is_cube() {
            (self.cube_size * self.cube_size) as f32
        } else if matches!(
            self.species,
            Species::Horse
                | Species::Donkey
                | Species::Mule
                | Species::SkeletonHorse
                | Species::Llama
                | Species::TraderLlama
        ) {
            self.horse_health
        } else if self.species == Species::Panda && self.panda_variant() == PANDA_WEAK {
            // `Panda.setAttributes`: слабая панда — 10 HP вместо 20.
            10.0
        } else {
            self.species.max_health()
        }
    }

    /// Атрибут `attack_damage`: у слизня — размер, у серного куба — 0
    /// (`canDealDamage` false).
    pub fn attack_damage(&self) -> f32 {
        if self.species == Species::SulfurCube {
            return 0.0;
        }
        let base = self.base_attack_damage();
        let value = match &self.attrs {
            None => base,
            Some(a) => a.value("minecraft:attack_damage", f64::from(base)) as f32,
        };
        (value - self.effect_weakness).max(0.0)
    }

    pub fn base_attack_damage(&self) -> f32 {
        if self.species == Species::Phantom {
            // `Phantom.updatePhantomSizeInfo`: `ATTACK_DAMAGE = 6 + size`.
            6.0 + self.phantom_size as f32
        } else if self.species.is_cube() {
            self.cube_size as f32
        } else if self.killer_rabbit() {
            // База 3 и постоянная прибавка `evil` 5.
            8.0
        } else if self.is_baby() && matches!(self.species, Species::Hoglin | Species::Zoglin) {
            // `ageBoundaryReached`/`setBaby`: удар детёныша — 0.5.
            0.5
        } else if self.is_baby() && self.species == Species::Goat {
            1.0
        } else {
            self.species.attack_damage()
        }
    }

    /// `LivingEntity.setItemSlot` по индексу [`EQUIPMENT_SLOTS`].
    pub fn set_item(&mut self, slot: usize, item: Option<Stack>) {
        if let Some(s) = self.equipment.get_mut(slot) {
            *s = item.filter(|s| s.count > 0);
        }
    }

    pub fn item(&self, slot: usize) -> Option<Stack> {
        self.equipment.get(slot).copied().flatten()
    }

    /// `DropChances.byEquipment`.
    pub fn drop_chance(&self, slot: usize) -> f32 {
        self.drop_chances
            .get(slot)
            .copied()
            .unwrap_or(DEFAULT_DROP_CHANCE)
    }

    /// `LivingEntity.addEffect`: сильнее — заменяет, равный — продлевает.
    pub fn add_effect(&mut self, effect: chunkwake_mechanics::survival::Effect) {
        if crate::effects::immune(self.species, effect.id) {
            return;
        }
        if let Some(old) = self.effects.iter_mut().find(|e| e.id == effect.id) {
            if effect.amplifier > old.amplifier
                || (effect.amplifier == old.amplifier && effect.duration > old.duration)
            {
                *old = effect;
            }
        } else {
            self.effects.push(effect);
        }
    }

    /// Эффект из NBT: `canBeAffected` спрашивают только при наложении.
    pub fn load_effect(&mut self, effect: chunkwake_mechanics::survival::Effect) {
        self.effects.retain(|e| e.id != effect.id);
        self.effects.push(effect);
    }

    pub fn has_effect(&self, id: i32) -> bool {
        self.effects.iter().any(|e| e.id == id)
    }

    /// `LivingEntity.tickEffects`: лечение, яд, иссушение и истечение срока.
    pub fn tick_effects(
        &mut self,
        kinds: chunkwake_mechanics::survival::EffectKinds,
    ) -> chunkwake_mechanics::survival::EffectTick {
        let mut out = tick_effect_list(&mut self.effects, kinds);
        // `AbsorptionMobEffect.applyEffectTick`: без жёлтых сердец эффекта нет.
        if kinds.absorption.is_some() && self.absorption <= 0.0 {
            self.effects.retain(|e| Some(e.id) != kinds.absorption);
        }
        match std::mem::take(&mut self.effect_veto) {
            0 => {}
            veto => {
                if veto & 1 != 0 {
                    out.heal = 0.0;
                }
                out.poison &= veto & 2 == 0;
                out.wither &= veto & 4 == 0;
            }
        }
        let pull = EffectPull::of(&self.effects, kinds);
        self.levitation = pull.levitation;
        self.slow_falling = pull.slow_falling;
        self.effect_speed = pull.speed;
        self.effect_weakness = pull.weakness;
        out
    }

    /// Опыт за убийство: основа и по 1–3 за каждую вещь, которую моб не
    /// подобрал сам (шанс дропа не выше 1).
    pub fn xp_reward(&self, rnd: &mut dyn FnMut() -> f64) -> i32 {
        let base = self.xp(rnd());
        if base == 0 || !self.species.pays_for_gear() {
            return base;
        }
        (0..EQUIPMENT_SLOTS.len())
            .filter(|&slot| self.item(slot).is_some() && self.drop_chance(slot) <= 1.0)
            .fold(base, |sum, _| {
                sum + 1 + (rnd() * 3.0).floor().min(2.0) as i32
            })
    }

    /// Опыт за убийство игроком: у слизня `xpReward` = размер, у серного
    /// куба 0 у детёныша и `1 + nextInt(2)` у взрослого.
    pub fn xp(&self, r: f64) -> i32 {
        if self.species == Species::SulfurCube {
            if self.is_baby() {
                0
            } else {
                1 + i32::from(r >= 0.5)
            }
        } else if self.species.is_cube() {
            self.cube_size
        } else if self.species == Species::Chicken && self.chicken_jockey {
            // `Chicken.getBaseExperienceReward`: курица-наездник даёт 10.
            10
        } else {
            self.species.xp(self.is_baby(), r)
        }
    }

    /// `Chicken.aiStep`: взрослая курица несёт яйцо, если не наездник.
    pub fn chicken_lays_egg(&self) -> bool {
        self.species == Species::Chicken && !self.is_baby() && !self.chicken_jockey
    }

    pub(super) fn next_egg_time() -> i32 {
        rand::Rng::gen_range(&mut rand::thread_rng(), 6000..12000)
    }

    /// `Enderman.customServerAiStep`: днём под открытым небом эндермен, не
    /// менявший цель 600 тиков, бросает её и телепортируется.
    pub fn enderman_shuns_sun(&mut self, bright: bool, light: f32, sky: bool, roll: f32) -> bool {
        if self.target != self.enderman_target_since.1 {
            let since = if self.target.is_some() {
                self.tick_count
            } else {
                self.enderman_stared = false;
                0
            };
            self.enderman_target_since = (since, self.target);
        }
        let leaves = bright
            && !self.no_ai
            && self.tick_count >= self.enderman_target_since.0 + 600
            && light > 0.5
            && sky
            && roll * 30.0 < (light - 0.4) * 2.0;
        if leaves {
            self.target = None;
        }
        leaves
    }

    pub fn tick_chicken_egg(&mut self) -> Option<&'static str> {
        if !self.chicken_lays_egg() {
            return None;
        }
        self.egg_time = self.egg_time.wrapping_sub(1);
        if self.egg_time > 0 {
            return None;
        }
        self.egg_time = Self::next_egg_time();
        // `gameplay/chicken_lay`: три альтернативы по `minecraft:chicken/variant`.
        Some(match self.chicken_variant {
            CHICKEN_VARIANT_COLD => "minecraft:blue_egg",
            CHICKEN_VARIANT_WARM => "minecraft:brown_egg",
            CHICKEN_VARIANT_TEMPERATE => "minecraft:egg",
            _ => return None,
        })
    }

    /// `Mob.getSoundVolume`: у слизня 0.4 × размер.
    pub fn volume(&self) -> f32 {
        if self.species.is_cube() {
            0.4 * self.cube_size as f32
        } else if self.species == Species::HappyGhast && self.is_baby() {
            1.0
        } else {
            self.species.volume()
        }
    }

    /// Звук `kind` (`hurt`, `death`): у маленького слизня — `<kind>_small`.
    pub fn sound(&self, kind: &str) -> String {
        if self.silent {
            // Пустое имя звука не найдётся в реестре: пакета не будет.
            return String::new();
        }
        if self.species.is_nautilus() {
            let prefix = if self.is_baby() {
                "minecraft:entity.baby_nautilus"
            } else {
                self.species.sound()
            };
            let land = !self.eye_in_water
                && matches!(kind, "ambient" | "hurt" | "death" | "dash" | "dash_ready");
            return format!("{prefix}.{kind}{}", if land { "_land" } else { "" });
        }
        // `HappyGhast`: у детёныша голос `ghastling`.
        if self.species == Species::HappyGhast && self.is_baby() {
            return format!("minecraft:entity.ghastling.{kind}");
        }
        // `Cat`: звуковой вариант (`classic`/`royal`), у котят `baby_cat`.
        // `Cat.getAmbientSound` выбирает purr/purreow/ambient/stray_ambient.
        if self.species == Species::Cat {
            let kind = if kind == "ambient" {
                cat_ambient_kind(self.tamed, self.love > 0, rand::random::<u32>())
            } else {
                kind
            };
            return cat_sound_name(self.cat_sound_variant, self.is_baby(), kind);
        }
        // `Wolf`: звуковой вариант; у котят `baby_wolf`, взрослый шаг общий.
        if self.species == Species::Wolf {
            return wolf_sound_name(self.wolf_sound_variant, self.is_baby(), kind);
        }
        // `Cow`/`Pig`/`Chicken`: звук зависит от звукового варианта и возраста.
        if self.species == Species::Cow {
            return cow_sound_name(self.cow_sound_variant, self.is_baby(), kind);
        }
        if self.species == Species::Pig {
            return pig_sound_name(self.pig_sound_variant, self.is_baby(), kind);
        }
        if self.species == Species::Chicken {
            return chicken_sound_name(self.chicken_sound_variant, self.is_baby(), kind);
        }
        if self.species == Species::Turtle {
            return match kind {
                "hurt" if self.is_baby() => "minecraft:entity.turtle.hurt_baby".to_owned(),
                "death" if self.is_baby() => "minecraft:entity.turtle.death_baby".to_owned(),
                "step" if self.is_baby() => "minecraft:entity.turtle.shamble_baby".to_owned(),
                "step" => "minecraft:entity.turtle.shamble".to_owned(),
                "swim" => "minecraft:entity.turtle.swim".to_owned(),
                "ambient" => "minecraft:entity.turtle.ambient_land".to_owned(),
                _ => format!("{}.{kind}", self.species.sound()),
            };
        }
        // `Enderman.getAmbientSound`: с целью (`isCreepy`) кричит.
        if self.species == Species::Enderman && kind == "ambient" && self.target.is_some() {
            return "minecraft:entity.enderman.scream".to_owned();
        }
        // `Warden.getAmbientSound`: звук зависит от `AngerLevel`; в рыке
        // ambient не подаётся (`getAmbientSound() == null`).
        if self.species == Species::Warden && kind == "ambient" {
            return match Self::warden_anger_level(self.warden_active_anger()) {
                0 => "minecraft:entity.warden.ambient".to_owned(),
                1 => "minecraft:entity.warden.agitated".to_owned(),
                _ => "minecraft:entity.warden.angry".to_owned(),
            };
        }
        // `Panda.getAmbientSound`: у aggressive/worried свои ambient-звуки.
        // `Illusioner.getCelebrateSound`: праздник звучит как ambient.
        if self.species == Species::Illusioner && kind == "celebrate" {
            return "minecraft:entity.illusioner.ambient".to_owned();
        }
        if self.species == Species::Panda && kind == "ambient" {
            return match self.panda_variant() {
                PANDA_AGGRESSIVE => "minecraft:entity.panda.aggressive_ambient".to_owned(),
                PANDA_WORRIED => "minecraft:entity.panda.worried_ambient".to_owned(),
                _ => "minecraft:entity.panda.ambient".to_owned(),
            };
        }
        // `Goat.getAmbientSound`/`getHurtSound`/`getDeathSound`/`getEatingSound`:
        // у крикуна своя ветка `entity.goat.screaming.*`.
        // `getAmbientSound` видов, у которых нет простого `ambient`.
        if kind == "ambient" {
            let own = match self.species {
                Species::Axolotl if self.in_water => "axolotl.idle_water",
                Species::Axolotl => "axolotl.idle_air",
                Species::Breeze if self.on_ground => "breeze.idle_ground",
                Species::Breeze => "breeze.idle_air",
                Species::Allay if self.equipment[0].is_some() => "allay.ambient_with_item",
                Species::Allay => "allay.ambient_without_item",
                Species::Sniffer => match self.sniffer_state {
                    SNIFFER_DIGGING | SNIFFER_SEARCHING => return String::new(),
                    _ => "sniffer.idle",
                },
                _ => "",
            };
            if !own.is_empty() {
                return format!("minecraft:entity.{own}");
            }
        }
        // `Guardian`, `Drowned`: в воде и на суше голос разный.
        if matches!(kind, "ambient" | "hurt" | "death") {
            let tail = match self.species {
                Species::Guardian | Species::ElderGuardian if !self.in_water => "_land",
                Species::Drowned if self.in_water => "_water",
                Species::Shulker if kind == "hurt" && self.shulker_peek == 0 => "_closed",
                _ => "",
            };
            if !tail.is_empty() {
                return format!("{}.{kind}{tail}", self.species.sound());
            }
        }
        // `Creaking.getHurtSound`: без сердца — общий звук урона.
        if self.species == Species::Creaking && kind == "hurt" {
            return match self.creaking_home {
                Some(_) => "minecraft:entity.creaking.sway".to_owned(),
                None => "minecraft:entity.generic.hurt".to_owned(),
            };
        }
        if self.species == Species::Horse && self.is_baby() {
            return format!("minecraft:entity.baby_horse.{kind}");
        }
        if self.species == Species::Goat && self.goat_screaming {
            return format!("minecraft:entity.goat.screaming.{kind}");
        }
        if self.species == Species::CopperGolem {
            // `CopperGolemOxidationLevels`: у weathered/oxidized свои звуки.
            let base = match self.weather_state {
                WeatherState::Weathered => "minecraft:entity.copper_golem_weathered",
                WeatherState::Oxidized => "minecraft:entity.copper_golem_oxidized",
                _ => "minecraft:entity.copper_golem",
            };
            return format!("{base}.{kind}");
        }
        if self.species == Species::SulfurCube {
            if self.cube_size <= 1 {
                return format!("minecraft:entity.small_sulfur_cube.{kind}");
            }
            if kind == "squish" && self.body_armor.is_some() {
                return "minecraft:entity.sulfur_cube.bounce".into();
            }
        }
        // `MagmaCube.getJumpSound` одинаков для всех размеров.
        let same = self.species == Species::MagmaCube && kind == "jump";
        if self.species.is_cube() && self.cube_size <= 1 && !same {
            format!("{}.{kind}_small", self.species.sound())
        } else {
            format!("{}.{kind}", self.species.sound())
        }
    }

    /// `AgeableMob.ageUp(…, forced)`: накормленный детёныш две секунды искрит.
    pub fn fed(&mut self) {
        if self.fed_timer == 0 {
            self.fed_timer = 40;
        }
    }

    /// Звук поедания (`playEatingSound`): у части видов свой звук/громкость/pitch.
    pub fn eat_sound(&self) -> (String, f32, f32) {
        // `makeSound`: громкость и высота голоса.
        let voice = (rand::random::<f32>() - rand::random::<f32>()) * 0.2
            + if self.is_baby() { 1.5 } else { 1.0 };
        match self.species {
            Species::Pig | Species::Armadillo | Species::SulfurCube => {
                (self.sound("eat"), self.volume(), voice)
            }
            Species::Strider => (
                "minecraft:entity.strider.eat".to_owned(),
                1.0,
                1.0 + (rand::random::<f32>() - rand::random::<f32>()) * 0.2,
            ),
            Species::Frog => ("minecraft:entity.frog.eat".to_owned(), 2.0, 1.0),
            Species::Fox => ("minecraft:entity.fox.eat".to_owned(), 1.0, 1.0),
            Species::Goat => (
                if self.goat_screaming {
                    "minecraft:entity.goat.screaming.eat".to_owned()
                } else {
                    "minecraft:entity.goat.eat".to_owned()
                },
                1.0,
                0.8 + rand::random::<f32>() * 0.4,
            ),
            Species::Sniffer => (
                "minecraft:entity.sniffer.eat".to_owned(),
                1.0,
                0.8 + rand::random::<f32>() * 0.4,
            ),
            Species::Cat | Species::Nautilus | Species::ZombieNautilus => {
                (self.sound("eat"), 1.0, 1.0)
            }
            // `Animal.playEatingSound` пуст: корова, овца, волк едят молча.
            _ => (String::new(), 1.0, 1.0),
        }
    }

    /// Серный куб с предметом в теле (`hasBodyItem`).
    pub fn sulfur_filled(&self) -> bool {
        self.species == Species::SulfurCube && self.body_armor.is_some()
    }

    /// `SulfurCube.canPickUpLoot` + `canHoldItem`: взрослый без тела.
    pub fn sulfur_can_pick_up(&self) -> bool {
        self.species == Species::SulfurCube && self.body_armor.is_none() && !self.is_baby()
    }

    /// `SulfurCubeMobMoveControl` при занятом теле и `setSpeed(0)`.
    pub fn sulfur_stop(&mut self) {
        self.zza = 0.0;
        self.xxa = 0.0;
        self.nav.stop();
        self.move_ctl.op = path::MoveOp::Wait;
        self.move_ctl.speed = 0.0;
        self.move_speed = 0.0;
    }

    /// `SulfurCube.knockback` с учётом архетипа; сейчас базовая версия.
    pub fn sulfur_hit(
        &mut self,
        from: [f64; 3],
        _attacker: Option<u128>,
        amount: f32,
        knockback_power: f64,
    ) {
        let _ = amount;
        if self.sulfur_filled() {
            let xd = from[0] - self.pos[0];
            let zd = from[2] - self.pos[2];
            sulfur::knockback_with_body(
                self,
                0.4,
                xd,
                zd,
                None,
                None,
                Some(from),
                knockback_power,
                false,
            );
        }
    }

    /// `AbstractCubeMob.setSize`: размер 1..127, здоровье не выше нового
    /// максимума, `heal` — полное. Серный куб при `heal` и размере 1
    /// становится детёнышем.
    pub fn set_size(&mut self, size: i32, heal: bool) {
        self.cube_size = size.clamp(1, 127);
        if self.species == Species::SulfurCube && heal && size == 1 && !self.is_baby() {
            self.age = BABY_AGE;
        }
        let max = self.max_health();
        self.health = if heal { max } else { self.health.min(max) };
    }

    /// Попадает ли луч в рамку моба (для подбора цели по ближайшему).
    pub fn contains(&self, p: [f64; 3]) -> bool {
        let (w, h) = self.size();
        (p[0] - self.pos[0]).abs() <= w / 2.0
            && (p[2] - self.pos[2]).abs() <= w / 2.0
            && p[1] >= self.pos[1]
            && p[1] <= self.pos[1] + h
    }
}

/// `AbstractNautilus.finalizeSpawn` → `NautilusAi.initMemories`.
pub fn nautilus_init_memories(m: &mut Mob) {
    nautilus::init_memories(m);
}

/// Срок и действие эффектов за тик (`MobEffectInstance.tickServer`).
pub fn tick_effect_list(
    effects: &mut Vec<chunkwake_mechanics::survival::Effect>,
    kinds: chunkwake_mechanics::survival::EffectKinds,
) -> chunkwake_mechanics::survival::EffectTick {
    use chunkwake_mechanics::survival::effect_due;
    let mut out = chunkwake_mechanics::survival::EffectTick::default();
    for e in effects.iter_mut() {
        let due = |kind: Option<i32>, every| {
            kind == Some(e.id) && effect_due(e.duration, e.age, every, e.amplifier)
        };
        if due(kinds.regeneration, 50) {
            out.heal += 1.0;
        }
        out.poison |= due(kinds.poison, 25);
        out.wither |= due(kinds.wither, 40);
        if e.duration < 0 {
            e.age = e.age.wrapping_add(1);
        } else if e.duration > 0 {
            if e.duration == 1 {
                out.expired.push(*e);
            }
            e.duration -= 1;
        }
    }
    if !out.expired.is_empty() {
        effects.retain(|e| e.duration != 0);
    }
    out
}

/// Как действующие эффекты меняют движение и удар.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EffectPull {
    pub levitation: Option<u8>,
    pub slow_falling: bool,
    /// Множитель скорости: `add_multiplied_total` +20%/−15% за уровень.
    pub speed: f64,
    /// `Weakness` — `add_value` −4 за уровень, `Strength` — +3.
    pub weakness: f32,
}

#[chunkwake_units::own_unit]
impl EffectPull {
    pub fn of(
        effects: &[chunkwake_mechanics::survival::Effect],
        kinds: chunkwake_mechanics::survival::EffectKinds,
    ) -> Self {
        let mut out = Self {
            levitation: None,
            slow_falling: false,
            speed: 1.0,
            weakness: 0.0,
        };
        for e in effects {
            let id = Some(e.id);
            if kinds.levitation == id {
                out.levitation = Some(e.amplifier);
            }
            out.slow_falling |= kinds.slow_falling == id;
            let level = f64::from(e.amplifier) + 1.0;
            if kinds.speed == id {
                out.speed += 0.2 * level;
            }
            if kinds.slowness == id {
                out.speed -= 0.15 * level;
            }
            if kinds.weakness == id {
                out.weakness += 4.0 * level as f32;
            }
            if kinds.strength == id {
                out.weakness -= 3.0 * level as f32;
            }
        }
        out.speed = out.speed.max(0.0);
        out
    }
}
