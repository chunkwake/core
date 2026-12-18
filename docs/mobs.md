# Мобы

Состояние на 18.12.2026. Источник — `crates/net/src/mobs`, `crates/net/src/play/mobs.rs`,
`crates/net/src/play/villagers.rs` и [фич-матрица](feature-matrix.md). Это не
описание ванили по вики: ниже только то, что есть в коде.

## Кратко

- В `Species::ALL` **84 вида**; для каждого есть запись атрибутов в `BUILTIN`.
- Базовые животные (корова, свинья, овца, курица) и боссы (дракон, визер) —
  готовы.
- Враждебные семейства — **частично**: базовое поведение играется,
  отдельные виды, варианты и цели ещё не доведены; мирные, нейтральные и
  водные виды строки 90 реализованы.
- Жители и странствующий торговец — отдельная подсистема в
  `play/villagers.rs`, их нет в `Species::ALL`.
- Общие системы — спавн, исчезновение, pathfinding, экипировка, размножение,
  NBT и плагинный API — работают для видов, у которых есть поведение; у
  отдельных записей вроде `Giant` есть только данные и спавн.

## Где что лежит

| Файл | Что внутри |
|---|---|
| `crates/net/src/mobs/mod.rs` | `Species`, атрибуты, размеры, звуки, лут, NBT, спавн, исчезновение |
| `crates/net/src/mobs/goals.rs` | цели и селекторы: ходьба, атака, паника, взгляд, двери, сон |
| `crates/net/src/mobs/path.rs` | A*, `WalkNodeEvaluator`, вода, полёт, амфибии |
| `crates/net/src/play/mobs.rs` | спавн в мире, урон, смерть, лут, экипировка, события плагинов |
| `crates/net/src/play/villagers.rs` | жители, профессии, торговля, слухи, рейды, мозг |
| `java/api-impl/.../MobImpl.java` | Bukkit-обёртки мобов и `Tameable` |

## Состав `Species::ALL`

| Группа | Виды | Статус |
|---|---|---|
| Базовые животные | `Cow`, `Pig`, `Sheep`, `Chicken` | готово |
| Боссы | `EnderDragon`, `Wither` | готово |
| Враждебные и нейтральные | `Zombie`, `ZombieVillager`, `Creeper`, `Skeleton`, `Spider`, `Slime`, `Drowned`, `Piglin`, `Phantom`, `Pillager`, `Vindicator`, `Evoker`, `Illusioner`, `Vex`, `Witch`, `Ravager`, `Warden`, `Blaze`, `WitherSkeleton`, `MagmaCube`, `Guardian`, `ZombifiedPiglin`, `Enderman`, `Ghast`, `Shulker`, `Husk`, `Stray`, `CaveSpider`, `Silverfish`, `Endermite`, `ElderGuardian`, `Hoglin`, `Zoglin`, `PiglinBrute`, `Bogged`, `Breeze`, `Creaking`, `Giant`, `ZombieHorse`, `Parched` | частично |
| Мирные, нейтральные и водные | `Wolf`, `Cod`, `IronGolem`, `SnowGolem`, `CopperGolem`, `Parrot`, `Cat`, `Bat`, `Salmon`, `GlowSquid`, `Bee`, `Squid`, `Dolphin`, `TropicalFish`, `Pufferfish`, `Axolotl`, `Donkey`, `Mooshroom`, `Rabbit`, `PolarBear`, `Armadillo`, `Ocelot`, `Fox`, `Goat`, `Panda`, `Frog`, `Sniffer`, `Strider`, `Turtle`, `Allay`, `Tadpole`, `Camel`, `Horse`, `Mule`, `SkeletonHorse`, `Llama`, `TraderLlama` | готово |
| Неживое | `EndCrystal` | сущность, не моб |
| Отдельно | `Villager`, `WanderingTrader` | частично, вне `Species::ALL` |
| Нет в реестре | `Illusioner` | нет |

## Что уже работает

### Общее для всех видов

- Атрибуты, размеры, звуки и таблицы лута из `reports/entities.csv`.
- Спавн по тику (`NaturalSpawner`), лимиты, свет, поверхность, биомные веса.
- Исчезновение (`Mob.checkDespawn`): 128 блоков, 32 блока после 600 тиков,
  шанс 1/800; именованные и призванные плагином мобы остаются.
- Экипировка: шанс брони, материал, чары, `drop_chances`, `equipment` в NBT.
- Размножение, детёныши, возраст, `Age`/`AgeLocked` и еда.
- NBT: загрузка и сохранение в `entities/*.mca`.
- Плагины: `World.spawnEntity`, `getEntities`, `getLivingEntities`,
  `getNearbyEntities`, `Mob`, `Tameable`, `Projectile`, `ExperienceOrb`,
  события удара, смерти, спавна, размножения и стрижки.
- Босс-бары, рейды, достижения и статистика, связанные с мобами.

### Базовые животные

Корова, свинья, овца и курица: физика, паника, еда в руке, прогулки, удар,
дроп, опыт, размножение, стрижка, молоко, яйца и яйцо призыва. Это самые
полные виды в реестре.

### Боссы

- **EnderDragon:** полёт по кругу, фазы, дыхание, кристаллы, лечение, смерть,
  возрождение, босс-бар, лут и события.
- **Wither:** ритуал, полёт, черепа, босс-бар, взрыв при смерти, роза визера.

### Враждебные: что уже есть

- Зомби, крипер, скелет, паук и слизень: базовый AI, атака, урон, лут, опыт.
  `Zombie.finalizeSpawn` для всех зомби-подобных: 5 % детёнышей у `/summon`
  без NBT (в `NATURAL` группа общая), 55 % × `specialMultiplier` на подбор
  снаряжения (`CanPickUpLoot`, по умолчанию `false`), двери у зомби, хуска,
  утопленника, зомби-жителя и зомби-пиглина, детёныш-наездник на курице (5 %
  существующая в рамке +5×3×5 без наездника, иначе 5 % новая курица `JOCKEY`);
  `IsChickenJockey`/`EggLayTime` в NBT, курица-наездник не несёт яйца и даёт
  10 опыта; `DATA_BABY_ID` (16) синхронизируется у всех зомби-подобных.
- `Drowned`, husk, stray, bogged, parched: варианты, экипировка, эффекты.
- Пиглины, хоглины, зоглины и зомби-пиглины: поведение Нижнего мира;
  пиглин охотится на взрослых хоглинов с `HUNTED_RECENTLY` (30–120 с),
  созывает сородичей в 16 блоках, уважает `CannotHunt`/`CannotBeHunted`.
- Разбойники, ведьма, опустошитель, векс и фантом: рейды и бой.
- Иллюзионист: лук, зеркало (невидимость 1200 тиков), слепота на Hard,
  избегание крикинга, `DATA_SPELL_CASTING_ID` (17) и `SpellTicks`; у эвокера
  и иллюзиониста цели — игрок, житель и железный голем, у обоих избегание
  крикинга; у пиллагера и виндикатора — избегание крикинга и цели на
  жителей/големов, у паука — избегание броненосца и цель на голема, у
  слизня/магмового куба — цель на голема; виндикатор `Johnny` атакует всех
  живых (`Johnny` в NBT); урон моба другому мобу обновляет
  его здоровье в метаданных; эффекты мобов синхронизируются клиентам.
- Страж, древний страж, шалкер, гаст, всполох, магмовый куб.
- Хранитель: злость и слушатель вибраций, рык, тьма и sonic boom.
- Breeze, creaking, bogged и parched: новые виды 26.3.
- Разбойники: патрульные держат цель (`HoldGroundAttackGoal`), сбрасывают
  простой в активном рейде и присоединяются к нему (`CanJoinRaid`, `Wave`,
  `RaidId` в NBT); рейдовые цели — подбор знамени капитана, путь к рейду с
  вербовкой соседей, обход домов деревни и празднование после поражения
  (`IS_CELEBRATING`, метаданные 16).

### Мирные и нейтральные: что уже есть

- Волк, кот, оцелот, лиса, панда, белый медведь, кролик, броненосец, коза,
  нюхач, страйдер, черепаха, аллей, головастик и лягушка.
- Лошадь, осёл, мул, скелет-лошадь, лама, торговец-лама и верблюд.
- Кошка, волк и попугай: приручение, ошейники, варианты (включая звуковые
  варианты кошки и волка), звуки по варианту и возрасту.
- Попугай имитирует звуки мобов из `MOB_SOUND_MAP` рядом (радиус 20, раз в
  400 тиков с шансом 1/2) и в ambient (1/1000 вне мирной сложности);
  неприрученная кошка приманивается рыбой (`#minecraft:cat_food`) и
  выпрашивает еду каждые 100 тиков.
- Корова, свинья и курица: биомные варианты (`cold`/`temperate`/`warm`),
  звуковые варианты, звуки по возрасту и наследование варианта при размножении.
- Кошка 26.3: синхронизированные `IS_LYING`/`RELAX_STATE_ONE`, отдых у
  спящего владельца на кровати с мурчанием, побег неприрученной кошки от
  игрока в 16 блоках, лежание на кровати, сидение на сундуке/печи/ноге
  кровати и утренний подарок из `gameplay/cat_morning_gift` после полного
  сна владельца.
- Лиса: варианты, сон, побег от волков и медведей, ягоды и предметы.
- Лама: сила, варианты, караван и исчезновение торговца.
- Скелет-лошадь: ловушка и экипировка.
- Странствующий торговец: сделки, `DespawnDelay`, `WanderTarget`.
- Медный голем: переносит предметы из медных сундуков в обычные/ловушечные
  (`TransportItemsBetweenContainers`): ожидание, взаимодействие 60 тиков,
  звуки и метаданные задачи, очередь при открытом сундуке, память
  посещённых/недостижимых позиций и кулдаун; пустая рука забирает предмет из
  руки голема и бросает его игроку.

## Известные пробелы

- **Giant** есть в реестре, но отдельного полноценного AI у него нет.
- Враждебные мобы в целом — частично: не все виды и варианты доведены до
  ванильного поведения.
- Мирные и нейтральные — частично: остаются отдельные варианты и цели.
  Например, бурая грибная корова, поедание морковных грядок кроликом,
  слабая/агрессивная панда и часть редких вариантов.
- Жители и рейды — частично: мозг жителя, профессии, слухи, пополнение
  сделок и волны рейда ещё не покрыты полностью.
- Полной поведенческой parity для всех 83 видов нет; статус вида смотрите в
  [фич-матрице](feature-matrix.md).

## Проверки

Основные живые пробы:

- `passive_mobs_probe`, `mob_path_probe`, `mob_holes_probe`, `mob_potions_probe`
- `night_probe`, `zombie_equipment_probe`, `zombie_finalize_probe`
- `dragon_probe`, `dragon_phases_probe`, `wither_probe`
- `warden_probe`, `warden_sonic_probe`
- `villager_probe`, `villager_schedule_probe`, `villager_breed_probe`,
  `villager_golem_probe`
- `raid_groups_probe`, `raid_captain_probe`, `vex_raid_mounts_probe`,
  `raider_behavior_probe`, `raider_raid_goals_probe`, `illusioner_probe`,
  `hostile_prey_probe`, `piglin_hunt_probe`, `vindicator_johnny_probe`
- `fox_probe`, `fox_sleep_probe`, `fox_avoid_probe`, `fox_berries_probe`,
  `fox_item_probe`
- `cat_collar_probe`, `pet_variants_probe`, `farm_variants_probe`, `mob_sounds_probe`, `cat_behavior_probe`, `cat_blocks_probe`, `cat_gift_probe`, `ocelot_probe`, `armadillo_probe`, `goat_probe`,
  `panda_probe`, `frog_probe`, `frogspawn_probe`, `turtle_probe`, `sniffer_probe`, `allay_probe`
- `horse_probe`, `skeleton_horse_probe`, `llama_probe`, `camel_probe`,
  `wandering_trader_probe`
- `copper_golem_transport_probe`, `adv_copper_golem_probe`,
  `adv_copper_golem_weather_probe`, `copper_golem_statue_probe`,
  `adv_copper_chest_probe`, `lightning_mobs_probe`

Юнит-тесты лежат в `mobs/mod.rs`, `mobs/goals.rs` и `mobs/path.rs`.

## Связанные документы

- [Фич-матрица](feature-matrix.md) — построчный статус механик.
- [Команды](commands.md) — `/summon`, `/data`, `/execute`, селекторы.
- [Этапы](milestones.md) — место мобов в M5/M7.
