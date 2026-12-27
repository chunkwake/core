# Мобы

Состояние на 27.12.2026. Источник — `crates/mobs/src`, `crates/net/src/play/mobs`,
`crates/net/src/play/villagers` и [фич-матрица](feature-matrix.md). Это не
описание ванили по вики: ниже только то, что есть в коде.

## Кратко

- В `Species::ALL` **90 видов**; для каждого есть запись атрибутов в `BUILTIN`.
- Базовые животные (корова, свинья, овца, курица) и боссы (дракон, визер) —
  готовы.
- Враждебные семейства — **частично**: базовое поведение играется,
  отдельные виды, варианты и цели ещё не доведены; мирные, нейтральные и
  водные виды строки 90 реализованы.
- Жители и странствующий торговец — отдельная подсистема в
  `play/villagers`, их нет в `Species::ALL`.
- Общие системы — спавн, исчезновение, pathfinding, экипировка, размножение,
  NBT и плагинный API — работают для видов, у которых есть поведение; `Giant`
  в 26.3, как и в ванили, без целей ИИ — у него есть данные и спавн.

## Где что лежит

| Файл | Что внутри |
|---|---|
| `crates/mobs/src` | `Species`, атрибуты, размеры, звуки, физика, урон, спавн, исчезновение — по модулю на тему |
| `crates/mobs/src/goals` | цели и селекторы: ходьба, атака, паника, взгляд, двери, сон |
| `crates/mobs/src/path.rs` | A*, `WalkNodeEvaluator`, вода, полёт, амфибии |
| `crates/net/src/play/mobs` | спавн в мире, урон, смерть, лут, экипировка, события плагинов |
| `crates/net/src/play/villagers` | жители, профессии, торговля, слухи, рейды, мозг |
| `java/api-impl/.../MobImpl.java` | Bukkit-обёртки мобов и `Tameable` |

## Состав `Species::ALL`

| Группа | Виды | Статус |
|---|---|---|
| Базовые животные | `Cow`, `Pig`, `Sheep`, `Chicken` | готово |
| Боссы | `EnderDragon`, `Wither` | частично: полёт дракона упрощён |
| Наутилусы | `Nautilus`, `ZombieNautilus` | частично |
| Враждебные и нейтральные | `Zombie`, `ZombieVillager`, `Creeper`, `Skeleton`, `Spider`, `Slime`, `Drowned`, `Piglin`, `Phantom`, `Pillager`, `Vindicator`, `Evoker`, `Illusioner`, `Vex`, `Witch`, `Ravager`, `Warden`, `Blaze`, `WitherSkeleton`, `MagmaCube`, `Guardian`, `ZombifiedPiglin`, `Enderman`, `Ghast`, `Shulker`, `Husk`, `Stray`, `CaveSpider`, `Silverfish`, `Endermite`, `ElderGuardian`, `Hoglin`, `Zoglin`, `PiglinBrute`, `Bogged`, `Breeze`, `Creaking`, `Giant`, `ZombieHorse`, `CamelHusk`, `Parched`, `Frostbite` | частично |
| Мирные, нейтральные и водные | `Wolf`, `Cod`, `IronGolem`, `SnowGolem`, `CopperGolem`, `Parrot`, `Cat`, `Bat`, `Salmon`, `GlowSquid`, `Bee`, `Squid`, `Dolphin`, `TropicalFish`, `Pufferfish`, `Axolotl`, `Donkey`, `Mooshroom`, `Rabbit`, `PolarBear`, `Armadillo`, `Ocelot`, `Fox`, `Goat`, `Panda`, `Frog`, `Sniffer`, `Strider`, `Turtle`, `Allay`, `Tadpole`, `Camel`, `Horse`, `Mule`, `SkeletonHorse`, `Llama`, `TraderLlama` | готово |
| Летающие верховые | `HappyGhast` | готово |
| Неживое | `EndCrystal` | сущность, не моб |
| Отдельно | `Villager`, `WanderingTrader` | частично, вне `Species::ALL` |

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
- **Wither:** ритуал, неуязвимость и взрыв при появлении, полёт, черепа, босс-бар, ломает блоки после удара, роза визера.

### Счастливый гаст

`HappyGhast` (20 HP, 4×4) летает без тяжести: `GhastMoveControl` толкает его к
точке, только если всё тело проходит по прямой, и сторонится жидкостей и
`#happy_ghast_avoids`. Дом — 64 блока, в упряжи 32; седок или поводок его
снимают. Сесть можно только на взрослого в упряжи, мест четыре, правит первый.
Если над спиной стоит игрок, гаст на 10 тиков замирает, выравнивается по
сторонам света и служит опорой; пока он замер, управление не действует.

Гастёнок (0.95 блока) живёт мозгом `HappyGhastAi`: паника, приманка снежком,
следование за игроком и взрослым зверем, прогулки. Он не тонет и ест снежки;
взрослые не размножаются. `dried_ghast` в воде размокает за три стадии по 5000
тиков и на четвёртой оживает; на суше высыхает обратно.

### Поводки

Натянутый поводок тянет пружиной ванили (`checkElasticInteractions`) и крутит
привязанного. Предел 12 блоков, свободная длина 6; у счастливого гаста 16 и 10.
Лошади, верблюды, нюхач и лодки висят на гасте на четырёх креплениях. Shift+ПКМ
перевешивает мобов с руки на другого моба или лодку, ножницы (и раздатчик с
ними) срезают все поводки, а затем снимают сбрую.

### Наутилусы и утопленники

У обоих наутилусов 15 HP, урон 3, сопротивление отбрасыванию 0.3, рамка
0.875×0.95, глаза на 0.2751. Они строят пути в воде и плавают без цели.
`Nautilus` (`water_creature`, скорость 1.0) появляется в воде от 25 до 5 блоков
ниже уровня моря включительно. На суше после запаса в 300 тиков теряет
2 HP каждые 20 тиков; в воде `Air` восстанавливается сразу.
`ZombieNautilus` (`monster`, 1.1) — взрослая нежить. На солнце его защищает
броня `body`. В биомах `#spawns_coral_variant_zombie_nautilus` (`warm_ocean`)
появляется `minecraft:warm`, иначе `minecraft:temperate` (NBT `variant`,
метаданные 21, сериализатор 32).

Оба вида идут за рыбой `#nautilus_food`. Диких взрослых приручают иглобрюхом
или ведром с ним (`#nautilus_taming_items`, шанс 1/3, события 7/6). У приручённых
рыба лечит на удвоенную питательность, рыба из ведра — на 1 HP; остаётся ведро
воды. У детёныша кормление ускоряет рост, если возраст не заморожен. Потомство
даёт только обычный наутилус, детёныш наследует владельца матери.

У взрослого приручённого наутилуса одно место. Shift+ПКМ открывает инвентарь
седла и брони. Сесть можно без седла, управлять и делать рывок — с седлом.
Рывок по взгляду всадника (`START_RIDING_JUMP`, флаг 20) перезаряжается 40 тиков.
`breath_of_the_nautilus` выдаётся на 60 тиков, обновляется каждые 40 и под водой
приостанавливает расход воздуха без пополнения запаса.
[Проба езды](../crates/bots/examples/nautilus_ride_probe.rs) проверяет пакеты
приручения, экипировки, посадки, эффекта и рывка.

Боевой Brain (`NautilusAi`, `ChargeAttack`): память `angry_at` (обидчик в воде
на 400 тиков; яд не действует), `attack_target_cooldown` (2400–3600 тиков) и
`charge_cooldown_ticks` (80 тиков), сохраняемые в NBT `Brain.memories`. В IDLE
`StartAttacking` выбирает ближайшую враждебную цель в воде (кроме гастов,
творческих/наблюдателей и мирной сложности) через
`NearestVisibleLivingEntities`; приманка рыбой переключает на IDLE. В FIGHT
`ChargeAttack` разгоняет наутилуса к цели со скоростью 0.6 (`ZombieNautilus`
0.5), останавливается на 12 блоках от старта или 11 от цели, бьёт на 3 урона
с отбрасыванием (учитывает Силу/Замедление, сопротивление отбрасыванию и
тормозит атакующего), звук `entity.nautilus.dash` /
`entity.zombie_nautilus.dash`. Поводок запрещён при агрессии (у
`ZombieNautilus` также под управлением моба).

Естественный спавн `Drowned` требует темноты и воды в клетке и под ней.
В `#more_frequent_drowned_spawns` шанс 1/15, иначе 1/40 и строго ниже
`sea_level − 5`. После обычной экипировки пустая вторая рука с шансом 3 %
получает `nautilus_shell` (`drop_chances.offhand = 2.0`). Взрослый утопленник
с трезубцем при `NATURAL` или `STRUCTURE` вне речного тега с шансом 50 %
садится на `ZombieNautilus` (`JOCKEY`, при `STRUCTURE` — постоянный).
Наездник сохраняется в `Passengers`. Так же сохраняется детёныш зомби на курице.
При повторном входе в зону видимости клиент получает `set_passengers` после
обоих `add_entity`. Конверсия зомби переносит снаряжение без повторных бросков.
[Живая проба](../crates/bots/examples/nautilus_probe.rs)
проверяет детёныша, коралловый вариант и раковину у призванных утопленников.

### Враждебные: что уже есть

- Зомби, крипер, скелет, паук и слизень: базовый AI, атака, урон, лут, опыт.
  `Zombie.finalizeSpawn` для всех зомби-подобных: 5 % детёнышей у `/summon`
  без NBT (в `NATURAL` группа общая), 55 % × `specialMultiplier` на подбор
  снаряжения (`CanPickUpLoot`, по умолчанию `false`), двери у зомби, хуска,
  утопленника, зомби-жителя и зомби-пиглина, детёныш-наездник на курице (5 %
  существующая в рамке +5×3×5 без наездника, иначе 5 % новая курица `JOCKEY`);
  `IsChickenJockey`/`EggLayTime` в NBT, курица-наездник не несёт яйца и даёт
  10 опыта; `DATA_BABY_ID` (16) синхронизируется у всех зомби-подобных.
  По `gameplay/chicken_lay` холодные курицы несут синие яйца, тёплые — коричневые,
  умеренные — обычные. При кладке звучит `entity.chicken.egg` и возникает вибрация
  `entity_place` с UUID курицы. Проба сверяет ID каждого яйца и отсутствие кладки у курицы-наездника.
- `Drowned`, husk, stray, bogged, parched: варианты, экипировка, эффекты.
- **CamelHusk** (новый вид 26.3, тип 20): 32 HP, скорость 0.09, дальность 16,
  шаг 1.5, рамка 1.7×2.375, глаза 2.275, категория `MONSTER`, нежить, корм
  `#camel_husk_food` (кроличья лапка лечит 2 HP). Не бывает детёнышем, не
  влюбляется и не размножается; взаимодействие ставит `PersistenceRequired`,
  исчезает вдали; поводок разрешён, если первый пассажир не моб. Наследует
  верблюда: `LastPoseTick` (NBT и метаданные 20 VarLong), сидение, DASH, седло
  и два места. NBT `Passengers` восстанавливает до двух `Husk`/`Parched` в
  порядке списка; `vehicle_seat`/`reseat` сохраняют порядок «игроки, затем
  мобы» после посадки и высадки, tracking повторяет `set_passengers` для мест.
  `HuskGroupData.triedToSpawnCamelHusk`: при естественной генерации одна
  попытка на группу Husk, проверка свободного AABB CamelHusk в центре блока
  Husk до броска 10 %, при успехе передний Husk с железным копьём, CamelHusk и
  Parched сзади. Проба — [`camel_husk_probe`](../crates/bots/examples/camel_husk_probe.rs).
- Пиглины, хоглины, зоглины и зомби-пиглины: поведение Нижнего мира;
  пиглин охотится на взрослых хоглинов с `HUNTED_RECENTLY` (30–120 с),
  созывает сородичей в 16 блоках, уважает `CannotHunt`/`CannotBeHunted`.
- Разбойники, ведьма, опустошитель, векс и фантом: рейды и бой.
- **Phantom**: размер `ID_SIZE` 0..64 (рамка `1 + 0.15·size`, глаза,
  урон `6 + size`), метаданные 16 (INT), NBT `anchor_pos`, `size`,
  `Paper.SpawningEntity`, `Paper.ShouldBurnInDay` и старый long-`anchor_pos`;
  `PhantomMoveControl` + `travelFlying` (без гравитации, сопротивление 0.91,
  разворот при столкновении), `PhantomLookControl` пуст, урон падения
  поглощается. Цели — бессонные игроки (`time_since_rest ≥ 72000`, кроме
  наблюдателей) в области `inflate(16, 64, 16)` и до 64 блоков, выбор по
  `getY` сверху вниз; `PhantomAttackStrategyGoal` (CIRCLE/SWOOP, звук
  `entity.phantom.swoop`, якорь над целью и возврат на высотную карту),
  `PhantomCircleAroundAnchorGoal` (кружение и обход блоков),
  `PhantomSweepAttackGoal` (пикирование, укус с `levelEvent 1039`, страх
  перед кошкой в 16 блоках с `Cat.hiss()`), `PhantomAttackPlayerTargetGoal`
  (скан раз в 60 тиков). Естественный `PhantomSpawner`: попытка раз в
  60–119 с (Paper defaults), ночью (`skyDarken ≥ 5`) или без неба; игроки не
  в творческом/наблюдателе, `y ≥ sea_level`, открытое небо; шанс по
  `DifficultyInstance`, `nextInt(time_since_rest) ≥ 72000`; группа
  `1..(сложность+1)` в `above(20 + nextInt(15)).east(±10).south(±10)` с
  проверкой `NaturalSpawner.isValidEmptySpawnBlock`; на каждого —
  отменяемое `PhantomPreSpawnEvent` (мост `Event::PhantomPreSpawn`: `c` —
  пропустить фантома, `a` — прервать группу; `getSpawningEntity()` —
  игрок) и спавн `NATURAL` с `Paper.SpawningEntity`. Проверки: юнит-тесты
  `phantom_*` и живые headless-пробы (`Size=2` в метаданных, горение по
  умолчанию, `Paper.ShouldBurnInDay=0` без урона, пикирование и урон 8 с
  резистом 60 % → 16.8 HP; ночной спавн `PhantomSpawner` над бессонным
  игроком, `PhantomPreSpawnEvent` с `reason=NATURAL` и
  `entity=PLAYER:<uuid>`, отмена и `shouldAbortSpawn` без появления
  фантомов).
- Иллюзионист: лук, зеркало (невидимость 1200 тиков), слепота на Hard,
  избегание крикинга, `DATA_SPELL_CASTING_ID` (17) и `SpellTicks`; у эвокера
  и иллюзиониста цели — игрок, житель и железный голем, у обоих избегание
  крикинга; у пиллагера и виндикатора — избегание крикинга и цели на
  жителей/големов, у паука — избегание броненосца и цель на голема, у
  слизня/магмового куба — цель на голема; виндикатор `Johnny` атакует всех
  живых (`Johnny` в NBT); урон моба другому мобу обновляет
  его здоровье в метаданных; эффекты мобов синхронизируются клиентам.
- Страж, древний страж, шалкер, гаст, всполох, магмовый куб.
- Летучая мышь: ванильный `customServerAiStep` (сон вниз головой, пробуждение
  от игрока в 4 блоках, случайный полёт, `BatFlags`), `BatToggleSleepEvent`.
- Копия шалкера от чужого снаряда шалкера (`ShulkerDuplicateEvent`).
- Водяное зелье: урон эндерменам, ифритам, страйдерам и снежным големам,
  тушение, увлажнение аксолотлей (`WaterBottleSplashEvent`).
- Колокол: резонанс и подсветка рейдеров (`BellResonateEvent`,
  `BellRevealRaiderEvent`). Звонит от игрока и жителя, но не от редстоуна.
- Дракон: огненный шар в фазе захода и облако 3→7 блоков на 600 тиков.
  Положение пасти приближённое.
- Размножение: черепаха получает яйцо, нюхач роняет `sniffer_egg`; опыт
  подчиняется правилу `mob_drops`.
- Шалкер: `ShulkerNearestAttackGoal` и `ShulkerDefenseAttackGoal` ищут цель
  в вытянутой по оси крепления области (±4 поперёк оси), `ShulkerDefenseAttackGoal`
  с приоритетом 3 атакует чужих `Enemy` только при наличии команды у шалкера
  (союзники по UUID исключаются, гасты не выбираются), `ShulkerBullet`
  наводится и на игрока, и на моба.
- Чешуйница: `SilverfishMergeWithStoneGoal` — без цели и при законченной
  навигации с шансом `1/5 × 1/6` прячется в соседний блок-хозяин (`stone`,
  `cobblestone`, `stone_bricks`, `mossy_stone_bricks`, `cracked_stone_bricks`,
  `chiseled_stone_bricks`, `deepslate` с переносом `axis`), превращая его в
  `infested_*`, шлёт событие сущности 20 и удаляется; учитывает
  `mob_griefing`, а `getWalkTargetValue` ценит блок-хозяин под клеткой на +10.
  Проба — [`silverfish_merge_probe`](../crates/bots/examples/silverfish_merge_probe.rs).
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

- Враждебные мобы в целом — частично: не все виды и варианты доведены до
  ванильного поведения.
- Мирные и нейтральные — частично: остаются отдельные варианты и цели.
  Например, часть редких вариантов и второстепенных целей.
- Жители и рейды — частично: мозг жителя, профессии, слухи, пополнение
  сделок и волны рейда ещё не покрыты полностью. Сверено с `Villager.class`
  26.3: `catchUpDemand`/`restock` (сначала `updateDemand`, затем на каждую
  сделку `VillagerReplenishTradeEvent`, отмена оставляет `uses`), лечение
  зомби-жителя (`major_positive +20`, `minor_positive +25`) и ветки
  `StrollToPoi*`/`StrollAroundPoi` (не запирают `RunOne` при пустой
  памяти или паузе, поэтому житель возвращается к `WorkAtPoi`); проверки
  `gossip_merge_decay_and_reputation`, `replenish_event_payload_has_offer_and_entity`
  и `NewEventsTest.villagerReplenishTradeEvent`.
- Утопленник ходит и дерётся как зомби: нет броска трезубца, похода к воде и
  на берег и всплытия (`DrownedTridentAttackGoal`, `DrownedGoToWaterGoal`,
  `DrownedGoToBeachGoal`, `DrownedSwimUpGoal`).
- Полной поведенческой parity для всех 90 видов нет; статус вида смотрите в
  [фич-матрице](feature-matrix.md).

## Проверки

Основные живые пробы:

- `passive_mobs_probe`, `mob_path_probe`, `mob_holes_probe`, `mob_potions_probe`
- `cold_content_probe` — обмороженный, превращения в снегу, хрупкий лёд,
  сосульки, заморозка, плейлист проигрывателя
- `night_probe`, `zombie_equipment_probe`, `zombie_finalize_probe`
- `structure_mobs_probe` — мобы структур: жители, ведьмы, утопленники,
  старейшие стражи, вагонетки с сундуком
- `dragon_probe`, `dragon_phases_probe`, `wither_probe`
- `warden_probe`, `warden_sonic_probe`
- `villager_probe`, `villager_schedule_probe`, `villager_breed_probe`,
  `villager_golem_probe`
- `raid_groups_probe`, `raid_captain_probe`, `vex_raid_mounts_probe`,
  `raider_behavior_probe`, `raider_raid_goals_probe`, `illusioner_probe`,
  `hostile_prey_probe`, `piglin_hunt_probe`, `vindicator_johnny_probe`,
  `silverfish_merge_probe`
- `fox_probe`, `fox_sleep_probe`, `fox_avoid_probe`, `fox_berries_probe`,
  `fox_item_probe`
- `cat_collar_probe`, `pet_variants_probe`, `farm_variants_probe`, `mob_sounds_probe`, `cat_behavior_probe`, `cat_blocks_probe`, `cat_gift_probe`, `ocelot_probe`, `armadillo_probe`, `goat_probe`,
  `panda_probe`, `frog_probe`, `frogspawn_probe`, `turtle_probe`, `sniffer_probe`, `allay_probe`
- `horse_probe`, `skeleton_horse_probe`, `llama_probe`, `camel_probe`,
  `camel_husk_probe`, `wandering_trader_probe`
- `copper_golem_transport_probe`, `adv_copper_golem_probe`,
  `adv_copper_golem_weather_probe`, `copper_golem_statue_probe`,
  `adv_copper_chest_probe`, `lightning_mobs_probe`

Юнит-тесты лежат в `crates/mobs/src/tests.rs`, `goals/tests.rs` и `path.rs`.

## Связанные документы

- [Фич-матрица](feature-matrix.md) — построчный статус механик.
- [Команды](commands.md) — `/summon`, `/data`, `/execute`, селекторы.
- [Этапы](milestones.md) — место мобов в M5/M7.
