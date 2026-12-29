# Команды

Дерево команд объявлено один раз в
[`crates/net/src/play/commands/registry.rs`](../crates/net/src/play/commands/registry.rs):
из него собираются пакет `commands` для клиента, подсказки tab-complete и
проверка прав. Поэтому дерево, права и выполнение не могут разойтись.

Консоль сервера подставляет фразы из `en_us.json` ванильного jar. Игроку уходит ключ перевода, клиент показывает его на своём языке. Ошибка команды игрока дополнительно пишется в лог этой фразой.

Форма узлов совпадает с ванильным `reports/commands.json` 26.4.1: имена
аргументов, типы парсеров и флаг `executable`. Это проверяет
[`commands_parity.rs`](../crates/net/tests/commands_parity.rs)
(`nodes_match_vanilla_shape`), иначе клиент красит рабочую команду как ошибку.

Ванильные алиасы — это `redirect` в пакете и разворот имени при разборе:
`tell`/`w` → `msg`, `tm` → `teammsg`, `tp` → `teleport`, `xp` → `experience`.
`/execute` объявлен подкомандами (`as`, `at`, `positioned`, `rotated`,
`facing`, `in`, `if`/`unless`, `align`, `anchored`, `on`, `store`, `run`) с возвратом
разбора в свой корень. `on` читает живые связи: `vehicle` и `passengers` (лодка и вагонетка тоже),
`controller` — водитель лодки, обычной вагонетки или осёдланного скакуна,
`owner` — владелец приручённого моба, `origin` и `owner` — стрелок снаряда
или поплавка, `leasher` — держатель поводка, `attacker` — обидчик за последние
100 тиков, `target` — текущая цель. Нет связи — «сущность не найдена». `store` пишет
в счёт и в NBT блока или сущности.

Подкоманда — всегда литерал дерева, поэтому она приходит в `Call::path`, а
не в хвосте строки. Обработчик, чей узел не исполняем (например
`/time query`), выполняет ближайшего предка с обработчиком.

Уровни прав ванильные (`reports/commands.json` версии 26.4.1):

| Уровень | Кто | В ваниле |
|---|---|---|
| 0 | все | — |
| 2 | гейм-мастер | `gamemasters` |
| 3 | админ | `admins` |
| 4 | владелец сервера | `owners` |

## Реализовано

| Команда | Уровень | Что делает | Отличия от ванили |
|---|---|---|---|
| `help [command]` | 0 | список доступных команд или использование | клик предлагает команду в чат, наведение показывает использование |
| `list [uuids]` | 0 | игроки онлайн | `uuids` печатает UUID рядом с именем |
| `tps` | 0 | строка TPS/MSPT | **расширение Chunkwake** (формат для `chunkwake-lab`) |
| `top [cpu\|tick\|mem\|world\|net]` | 2 | снимок нагрузки | **расширение Chunkwake** |
| `say <message>` | 2 | сообщение от имени сервера | — |
| `me <action>` | 0 | действие от своего имени | — |
| `msg`/`tell`/`w` | 0 | личное сообщение | нет истории и `/socialspy` |
| `teammsg`/`tm` | 0 | сообщение команде | только участникам команды отправителя; без команды — `commands.teammsg.failed` |
| `team` | 2 | команды: состав, цвет, префикс, столкновения | `friendlyFire` выключает урон по своим. `collisionRule` режет толчки лодок и вагонеток: `never` запрещает, `pushOwnTeam` не толкает союзников, `pushOtherTeams` не толкает чужих. `deathMessageVisibility` фильтрует чат смерти погибшего: `never` никому, `hideForOtherTeams` только своим, `hideForOwnTeam` всем кроме своих |
| `tellraw` | 2 | компонент в чат | — |
| `title` | 2 | заголовок на экране | — |
| `playsound`/`stopsound` | 2 | звуки | категория (`master`…`ui`); дальше `volume * 16` звук играет у игрока с `minVolume`, `0` — ему ничего не уходит; без позиции звук у цели. `/stopsound <targets> [<source>] [<sound>]`, `*` — без категории |
| `give` | 2 | предмет в инвентарь | клиенту уходят чары, имя, lore, `custom_data`, износ и остальные разобранные компоненты, включая `attribute_modifiers`, свои эффекты и цвет зелья и `container_loot`. `lock` остаётся на сервере |
| `clear` | 2 | очистить инвентарь | совпадают заданные компоненты; `#тег` снимает все id тега |
| `effect give\|clear` | 2 | эффекты | `infinite` и `hideParticles` |
| `xp add\|set\|query` | 2 | опыт | — |
| `gamemode`/`defaultgamemode` | 2 | режим игры | — |
| `kill` | 2 | убить | мобов и предметы тоже |
| `tp`/`teleport` | 2 | телепорт, в том числе `^` и `facing` | `^` считается от взгляда исполнителя; без углов поворот не сбрасывается |
| `damage` | 2 | урон | `fall`, `out_of_world`, `starve`, `magic`, `wither`, `arrow`; неизвестный тип — обычный урон |
| `rotate` | 2 | повернуть | — |
| `spawnpoint` | 2 | точка возрождения | пишется в сохранение игрока (`SpawnX`/`Y`/`Z`) |
| `setblock` | 2 | поставить блок | `keep` не трогает не-воздух, `destroy` дропает, `strict` падает без изменения |
| `fill` | 2 | залить область | предел 32 768; `destroy` дропает; фильтр `replace` — предикат блока: имя или `#тег`, свойства и `{nbt}` (тот же у `clone … filtered` и `execute if block`) |
| `clone` | 2 | скопировать область | `replace`/`masked`/`filtered`, `normal`/`force`/`move`, `strict` не будит соседей; чанк должен быть уже загружен; измерение только текущее |
| `summon` | 2 | призвать сущность | виды из `Species::ALL` (91), жители и странствующий торговец, немобовые виды вплоть до маркера, подушки и узла поводка; NBT применяется как в ванили |
| `weather` | 2 | погода | тик осадков ставит снег и лёд и наполняет котёл |
| `gamerule` | 2 | правила мира | 59 правил 26.4.1. Тик читает урон, погоду, случайные тики, снег, лианы, сон, `pvp`, жидкости, ТНТ, дроп блоков, `keep_inventory`, сообщения о смерти, задержку портала в Ад и `allow_entering_nether_using_portals`, `respawn_radius` (квадрат вокруг спавна мира) и `limited_crafting` (только открытые рецепты; крафтер не ограничен). `max_command_forks` ограничивает одну стадию `as`/`at`/`on`/`summon`: контекстов не меньше правила — `command.forkLimit`, и хвост не идёт. `max_command_sequence_length` — общий бюджет внешней команды (стадия `/execute`, вызов функции, каждая строка); ноль ничего не выполняет. Дроп взрыва: `tnt_explosion_drop_decay`, `block_explosion_drop_decay` и `mob_explosion_drop_decay` дают шанс `1 / мощность`, выключенное правило роняет лут всегда. Огонь обновляется только ближе `fire_spread_radius_around_player` к игроку не в режиме наблюдателя (по умолчанию 128; `0` замирает, `-1` без ограничения). `ender_pearls_vanish_on_death` снимает жемчуг мёртвого владельца на тике снаряда (после титров Края жемчуг остаётся). Выключенное `spectators_generate_chunks` не даёт наблюдателю создавать новый рельеф: чанк из памяти и с диска он получает. `projectiles_can_break_blocks` (по умолчанию выключено) позволяет ударному снаряду сломать цветок хоруса и расписной горшок; трезубец со скоростью больше 0.6 ломает капельник. Приключение не ломает, снаряд моба — только при `mob_griefing`. Клиенту при входе уходят `reduced_debug_info`, `limited_crafting` и инверсия `immediate_respawn` (экран смерти); смена — `game_event` 11 и 12 и `entity_event` 22/23. Выключенное `advance_time` не двигает время суток и шлёт часы со скоростью 0. Включённое `locator_bar` ставит каждого игрока на шкалу своего измерения (`waypoint`, без себя); смена блока — обновление, выход и выключенное правило точку снимают. Запрос редактора (`client_command` 2, права 2) отвечает пакетом `game_rule_values`. Успех команды другим операторам уходит серой строкой `chat.type.admin`, пока включено `send_command_feedback`; `log_admin_commands` пишет ту же строку в лог, если команду ввёл не сервер. Вагонетка с командным блоком сообщает админам только при `command_block_output` и `TrackOutput` (имя по умолчанию `@`); свой успех в `LastOutput` пишется при `send_command_feedback`. Команда выполняется, пока включено `command_blocks_work`. Провал остаётся только у выполнившего. `show_advancement_messages` (по умолчанию включено) пишет в чат только что закрытое достижение с `announce_to_chat`; тост уходит и без правила. `global_sound_events` (по умолчанию включено) шлёт открытие портала в Край (1038) каждому игроку с точкой звука не дальше 32 блоков; выключенное правило оставляет пакет только в 64 блоках этого измерения и без флага, так что клиент звук не играет. Рёв визера и смерть дракона в этом ядре не звучат. `max_entity_cramming` (по умолчанию 24): если в хитбоксе не меньше стольких толкаемых сущностей, живой получает 6 урона `cramming` с шансом 1/4 за тик; 0 выключает. Не читает спавн патрулей, фантомов и варденов, рейды и `universal_anger` |
| `time set\|add\|query` | 2 | время | `query` — `time` и `gametime`, как в 26.4.1 (`daytime` ещё принимается) |
| `difficulty` | 2 | сложность | — |
| `seed` | 2 | зерно мира | — |
| `version` | 2 | версия сервера | — |
| `setworldspawn` | 2 | точка появления мира | — || `worldborder` | 2 | граница мира | центр, диаметр, предупреждение и урон хранятся и уходят клиенту; урон на кромке считается каждый тик игрока (`max(1, floor(-(distance + buffer) * damage))`), в том числе когда он стоит |
| `forceload` | 2 | чанк остаётся в симуляции | `add`/`remove` берут прямоугольник до 256 чанков, `remove all` снимает все, `query` без позиции перечисляет. Чанка ещё нет в памяти — он встаёт в очередь и читается с диска пачкой по 16 за тик |
| `locate biome\|poi\|structure` | 2 | биом по климату; структура по сиду; точка интереса по блокам загруженных чанков | биом: `BiomeSource.findClosestBiome3d` — радиус 6400, шаг 32, по высоте через 64 от точки выполнения, поэтому находятся и пещерные биомы; высота в ответе — найденной клетки. Структура: деревни, аванпосты, заброшенные лагеря, пустынные пирамиды, джунглевые храмы, хижины, иглу, кораблекрушения, шахты, океанский монумент, крепость, лесной особняк, руины портала, океанские руины и камеры испытаний; остальные id — «не найдено». `poi` чанки не создаёт, радиус 256 |
| `scoreboard objectives` | 2 | цели счёта | `modify` — `displayname`, `rendertype`, `numberformat` (`blank`, `fixed`, `styled`; голое слово сбрасывает формат) и `displayautoupdate`. Новая цель его не включает: при включении смена числа онлайн-игрока копирует его текущее имя (с префиксом команды) в подпись счёта. Формат цели уходит в `set_objective` |
| `scoreboard players` | 2 | значения счёта | `list [target]` выводит всех держателей или счета одного (`list.success`/`list.entity.success`/`list.entity.empty`); `reset <targets> [objective]` без цели снимает все счета (`reset.all.*`), с целью — один (`reset.specific.*`), и succeeds даже без существовавшего счёта. `get` печатает значение (`commands.scoreboard.players.get.success`, без счёта — `get.null`); `operation` выполняет `=`, `+=`, `-=`, `*=`, `/=`, `%=`, `<`, `>`, `><` с округлением к минус бесконечности, остатком знака делителя и `arguments.operation.div0`/`invalid`; `get` отдаёт число в `execute store result`. `display numberformat` хранится на счёте и пишется в `set_score` (и при смене значения); нет своего формата — клиент берёт формат цели. `display name` ставит подпись счёта (без текста сбрасывает) и заводит 0, если значения ещё не было; `reset` подпись снимает. `enable` открывает цель `trigger` |
| `data get\|merge\|modify` | 2 | NBT блока и сущности | У моба — полный NBT, тот же, что в файле мира; у игрока пока только положение, здоровье, инвентарь и режим. путь `Foo.Bar[0]`, `merge`, `modify set\|merge\|append\|prepend\|insert`. У вагонетки с командным блоком живые `Command`, `TrackOutput`, `SuccessCount` и `LastOutput`. `Pos` и `Rotation` лодки, вагонетки, предмета, стрелы, динамита, сферы опыта, облака, ока и поплавка пишутся в живое состояние |
| `compute` | 2 | посчитать провайдер числа | `default`, `block <pos>` или `entity <цель>`, затем `integer <провайдер>` или `float <провайдер> [масштаб]`. Число, `{snbt}` или id провайдера. `store result` получает целое (`float` — пол вниз после масштаба), `store success` — 1 и при нуле. Деление на ноль — `command.compute.result.*.invalid`. `environment_attribute` читает числовой атрибут окружения: значение по умолчанию, измерение, биом и таймлайн по времени суток; дождь затемняет `gameplay/sky_light_level`. Нечисловой атрибут — ошибка. `enchantment_level` считает `amount` от уровня чар в контексте лута; у `/compute` этого параметра нет, поэтому результат недействителен |
| `datapack list [available\|enabled]` / `enable <name>` / `disable <name>` / `create <id> <description>` | 2 | датапаки мира | список в `<world>/datapacks/.chunkwake-enabled.json`; `create` пишет `pack.mcmeta` |
| `function <name> [{nbt}\|with block\|entity\|storage <source> [<path>]]` | 2 | выполнить `.mcfunction` или тег | файлы из датапаков; вложенность до 64. Строка с `$` без аргументов пропускается. `$(ключ)` берётся из составного тега (строка без кавычек), `$$` — один `$`; нет ключа — ошибка |
| `schedule function <name> <time> [append\|replace]` / `clear <name>` | 2 | отложенный запуск функции | очередь по `game_time` |
| `execute … run <command>` | 2 | цепочка контекстов | `align`, `anchored`, `on`, `store` в счёт и в NBT блока или сущности; `summon` ставит сущность и продолжает от её имени; `if`/`unless` — `biome`, `blocks`, `data`, `loaded`, `items`, `slots` (в 26.4.1 без предмет-предиката: непустой набор слотов источника), `score matches`, `function` (ненулевой результат — истина, ноль и `return fail` — ложь), `predicate` (предикат лута из `{snbt}` или `predicate/`; успех — 1, провал — 0); `positioned over` ставит Y по карте высот |
| `tag` | 2 | метки сущностей | до 1024 меток; селектор `tag=` их видит |
| `swing` | 2 | взмах руки | `mainhand`/`offhand`, анимации `none`/`whack`/`stab`; предмет и снаряд — `notliving` |
| `spectate` | 2 | камера наблюдателя | только режим spectator; пакет `set_camera` |
| `ride` | 2 | посадить и снять | пассажир не садится на игрока и не замыкает круг; клиенту уходит `set_passengers` |
| `trigger` | 0 | свой trigger-счёт | работает после `scoreboard players enable`; повтор без enable — `unprimed` |
| `random` | 0 | случайное число | `roll` пишет в чат, `value` возвращает число. Именованная последовательность — ванильный `RandomSequence`: `Xoroshiro128++` от сида мира и `hashCode` id, состояние живёт, пока сервер запущен. Без имени каждый вызов независим |
| `bossbar` | 2 | полоска босса | зрители задаются `set players`; при входе и возрождении полоска приходит снова. Небо, музыка и туман не включаются |
| `enchant` | 2 | чары на предмет в руке | уровень `0` снимает чары; несовместимые не заменяются; книга пишет `stored_enchantments` |
| `spreadplayers` | 2 | разбросать сущности | без `under` высота — поверхность `motion_blocking` уже загруженного чанка. `under` спускается от потолка и ставит на первую не-воздушную опору, над которой два блока воздуха; жидкость и огонь эту опору бракуют |
| `stopwatch` | 2 | секундомер | считает реальное время, не тики; `query` для `execute store` отдаёт `floor(секунды × scale)` |
| `posteffect` | 2 | эффект экрана | игроку уходит полный список `post_effects` |
| `attribute` | 2 | база и модификаторы атрибута | игрок — набор игрока, моб — набор моба; пакет `update_attributes`. Спринт сессии входит в `get` как `minecraft:sprinting` (+30% к итогу) |
| `fillbiome` | 2 | биом в коробке | чанки должны быть загружены; клиенту уходит `chunks_biomes`; объём ограничен `max_block_modifications` |
| `waypoint` | 2 | цвет и стиль путевой точки | точка есть у каждого игрока и уходит на шкалу своего измерения без этой команды; моб и предмет — `argument.waypoint.invalid`. Команда только красит уже существующую точку |
| `dialog` | 2 | закрыть или открыть диалог | `clear` шлёт пустой `clear_dialog`. `show` открывает запись реестра `dialog` (имя без `:` дополняется до `minecraft:`); неизвестный id — `argument.resource.not_found`; тег `#` не раскрывается |
| `particle` | 2 | частицы у игроков рядом | простые типы (`flame`, `heart`, …) уходят `level_particles`. Настройки — SNBT у имени, как в 26.4.1: `dust{color,scale}`, `dust_color_transition`, `block`/`block_marker`/`block_crumble`/`falling_dust`/`dust_pillar` с `block_state`, `item`, `vibration` (назначение `block` или `entity` с `source_entity` и `y_offset`; сущности нет — в пакете id 0), `trail`, `sculk_charge`, `shriek`, `flash`/`tinted_leaves`/`entity_effect`, `effect`/`instant_effect`/`dragon_breath` (у трёх последних поля можно не писать), `geyser*` с `water_blocks`. Лишний `{…}` у простой частицы и битые поля — `particle.invalidOptions`. Дальше 32 блоков нужна `force` (до 512) |
| `return` | 2 | выход из функции | вне функции — ошибка. Внутри `.mcfunction` останавливает только её: `<value>` — успех с этим числом (и с нулём), `fail` — провал, `run` забирает результат и успех команды. Без `return` результат — результат последней строки. `execute store result` читает это число, `store success` — 1, если функция не провалилась |
| `item` | 2 | предмет в слот | `replace block <pos>` и `replace entity <targets>`: `with <item> [count]` ставит одну стопку в каждый названный слот; `from block <pos> <slots>` и `from entity <targets> <slots>` копируют стопки по порядку (пустая очищает слот, лишние слоты цели не меняются). Слоты игрока: `weapon`, `weapon.mainhand`, `weapon.offhand`, `weapon.*`, `armor.head`…`armor.feet`, `armor.*`, `hotbar.N`, `inventory.N`, `container.N`, а у `from` ещё `hotbar.*`, `inventory.*`, `container.*` и `contents`. Сундук — `container.N`. У моба — `weapon.*`, `armor.*`, `armor.body` и `saddle`. У `from` необязательный модификатор (`{snbt}` или id из `item_modifier/`) применяется к копиям источника тем же путём, что `modify`; сам источник не меняется. Количество 0 очищает копию, ложное условие оставляет её как была. `fill` повторяет стопки источника по всем слотам цели, `override` копирует по порядку и очищает хвост. `fill … with` кладёт предмет в каждый слот, `override … with` — в первый и очищает остальные. `replace … with` по-прежнему кладёт предмет в каждый названный слот. `modify block|entity <слоты> <модификатор>` меняет предмет, который уже лежит в слоте: `{snbt}` или id из `item_modifier`. Считаются `set_count` (число, `constant`, `uniform`, `binomial`, `linear`; ноль очищает слот, верх — 99), `limit_count`, `set_damage` (доля от максимальной прочности), `set_name`, `set_components`, `set_lore`, `set_writable_book_pages`, `set_written_book_pages`, `set_book_cover`, `set_stew_effect`, `set_instrument`, `set_fireworks`, `set_banner_pattern`, `set_attributes`, `set_custom_data`, `set_loot_table`, `set_random_dyes`, `set_random_potion`, `set_ominous_bottle_amplifier`, `copy_components`, `copy_state`, `set_enchantments`, `set_custom_model_data` (`floats`/`flags`/`strings`/`colors`, режим `replace_all`/`append`/`insert`/`replace_section`), `set_firework_explosion` (`shape`, `colors`, `fade_colors`, `trail`, `twinkle`), `toggle_tooltips` (истина показывает компонент, ложь прячет), `copy_name` (имя блок-сущности пишется в `custom_name`; нет сущности — имя не меняется), `set_contents` и `modify_contents` (`container`, `bundle_contents`, `charged_projectiles`; запись `item`, `empty`, `tag`, `group`, `alternatives`, `sequence` или `loot_table`; у `tag` поле `items`, у `loot_table` — `value` (id или таблица целиком); `expand` ложь берёт один случайный), `copy_custom_data` (пути NBT блока или хранилища в `custom_data`: `replace`, `append`, `merge`; нет источника — предмет не меняется) и `enchant_with_levels`/`enchant_randomly` (книга становится зачарованной), `set_potion`, `set_item`, `furnace_smelt` (рецепт `smelting`), `apply_bonus`, `enchanted_count_increase` (чары в руке исполнителя), `filtered`, `discard`, `sequence` и `reference`. `explosion_decay` количество не меняет. Пустой слот и та же стопка — `commands.item.target.no_changes`. Условие (`condition` или id предиката) считается на контексте команды: ложь оставляет слот, неизвестное условие — отказ. `set_components` и аргумент предмета принимают компоненты, которые стопка уже хранит и шлёт клиенту: `unbreakable`, `dyed_color`, `item_model`, `tooltip_style`, `tooltip_display` (`hide_tooltip` и список `hidden_components`: id компонентов, которые клиент прячет в подсказке), `enchantment_glint_override`, `repair_cost`, `custom_model_data` (`floats`, `flags`, `strings`, `colors`), `map_id`, `attribute_modifiers`, `potion_contents`, `suspicious_stew_effects`, `fireworks`, `firework_explosion`, `trim`, `instrument`, `charged_projectiles`, `container` (вложенная стопка: `id`, `count`, `components`; у `container` ещё `slot`), `bundle_contents` (те же стопки без `slot`). Полный мешок весит 1: обычный предмет — `1/max_stack` за штуку, улей с пчёлами занимает мешок целиком, мешок внутри мешка — `1/16`, `recipes` (список id; книга знаний открывает их и тратится, в креативе нет; неизвестный id не открывает ничего, книга всё равно тратится). `profile` — имя, uuid и текстура головы (строка — только имя); поставленная голова пишет их в блок. `can_break` и `can_place_on` — предикаты блока (`blocks`: id или тег `#`, `state`: точное значение или `min`/`max`). В приключении без подходящего `can_break` блок не ломается, без `can_place_on` предмет не ставится на блок и не применяется к нему (огонь, вагонетка, кристалл Края, глаз, поводок, метка карты, бутылка воды). `use_remainder` — стопка, которая остаётся после еды вместо остатка из описания предмета. `food` (`nutrition`, `saturation`, `can_always_eat`) делает стопку едой или заменяет сытость из описания; время поедания берётся из описания, иначе 1.6 с. `consumable` (`consume_seconds`, `animation`, `sound`, `has_consume_particles`, `on_consume_effects`) задаёт время, анимацию и эффекты еды или питья вместо описания. `use_cooldown` (`seconds`, необязательный `cooldown_group`) задаёт перезарядку этой стопки: без группы имя группы — id предмета. `death_protection` (`death_effects`) в руке спасает от смерти вместо описания предмета: пустой список тоже оставляет 1 здоровье, эффекты те же, что у еды. `tool` (`rules`, `default_mining_speed`, `damage_per_block`, `can_destroy_blocks_in_creative`) задаёт скорость ломки, дроп и износ этой стопки вместо описания; `false` у творческого флага не даёт ломать блоки в креативе. `equippable` (`slot` и остальные поля) задаёт слот этой стопки вместо описания: шифт-клик и стойка для брони кладут её туда; правый клик надевает её, если `swappable` (по умолчанию да) и слот доступен игроку. `dispensable: false` не даёт раздатчику надеть её на стойку. Проклятие удержания на уже надетом предмете не даёт заменить его вне креатива. `written_book_content`, `writable_book_content`, `ominous_bottle_amplifier` (0…4; выпитая бутылка даёт `bad_omen` на 120000 тиков без частиц и тратится в выживании и приключении), `block_state`, `bees`, `sign_text_front` и `sign_text_back` (четыре строки, цвет и свечение). Поставленная табличка переносит эти стороны и `block_entity_data` на блок. `copy_components` с `source: block_entity` переносит на предмет `custom_name`, `profile`, `note_block_sound`, `pot_decorations` (стороны `sherds`: back, left, right, front; поставленная ваза пишет их в блок. Рука и шёлковое касание возвращают вазу с этими сторонами; меч, топор, кирка, лопата, мотыга, трезубец и булава без шёлка, а также снаряд, роняют стороны по отдельности), `item_name`, `tooltip_display` (`hide_tooltip`), `banner_patterns`, `rarity`, `container`, `lock`, `container_loot` и `bees`; у `/item` этого параметра нет. Поставленный улей возвращает `bees` в блок. `copy_state` переносит названные свойства добытого блока в `block_state` (`honey_level`, `copper_golem_pose`), если блок совпал; у `/item` параметра `block_state` нет. Поставленный такой предмет получает эти свойства |
| `loot` | 2 | выдать или выбросить по таблице | `give`, `spawn`, `insert`, `replace block` и `replace entity` берут источник `loot <table>`, `kill <entity>`, `mine <pos> [mainhand\|offhand\|<предмет>]` или `fish <table> <pos> [mainhand\|offhand\|<предмет>]`. `loot` крутится без подставленного убийства и без руки. `kill` берёт таблицу вида и руку исполнителя, но моба не убивает. `mine` берёт таблицу блока и не ломает его; `copy_components` и `copy_state` таблицы пишутся на предмет, содержимое шалкера и узор знамени тоже. Слом блока той же таблицей пишет эти функции на выпавший предмет. Шёлковое касание оставляет пчёл на предмете улья, без него они вылетают. `fish` крутит названную таблицу выбранной удочкой. Урон, зелья и чары из таблицы применяются; карта сокровищ ищется как при дропе. Первое открытие сундука, бочки и другого контейнера с `LootTable` применяет те же функции: `enchant_randomly` и `enchant_with_levels` берут набор из тега (`#on_random_loot`), `set_damage`, `set_potion` и `set_name` пишутся на стопку. У сущности ролл пишется в слоты игрока подряд от названного; `count` сначала очищает столько слотов. У моба слотов нет |
| `place` | 2 | шаблон, фича, jigsaw или структура | `template` ставит шаблон из `data/<ns>/structure`, включая NBT: сундук получает `LootTable` и `LootTableSeed`, табличка, знамя и спавнер пишутся как при генерации, мобы из шаблона не появляются. `integrity` и `seed` — `block_rot` (1 или пропуск сохраняет каждый блок, 0 не пишет ничего). `strict` отменяет команду до записи, если блок вне загруженного мира; без него такие блоки пропускаются. Пропущенная позиция — точка выполнения. `feature` ставит configured feature в точку без модификаторов размещения. `jigsaw` собирает пул от названного разъёма, глубина 1–20, без проекции на рельеф. `structure` ставит все куски в чанк позиции: высота — поверхность уже загруженного мира, биом считается подходящим, сетка спавна не проверяется |
| `fetchprofile` | 2 | профиль игрока | `entity` показывает профиль игрока как есть и сеть не трогает; у моба — `commands.fetchprofile.no_profile`. `name` и `id` сначала берут уже зашедшего игрока, иначе спрашивают Mojang (имя через `api.minecraftservices.com`, текстуры через session server). Успех — четыре зелёные ссылки: скопировать SNBT профиля, выдать `player_head`, призвать `mannequin`, скопировать компонент с головой |
| `test` | 2 | игровые тесты | `create` ставит `test_instance_block` в точке выполнения: без размера это 5×5×5, одна ось — куб, три оси — ширина, высота и глубина; ось вне 1…48 — `commands.test.error.too_large` и блок не пишется. `clearall` (радиус 200), `clearthese` (200) и `clearthat` (блок под прицелом) снимают маркеры; `reset*` с теми же радиусами (`resetclosest` — 15) заново ставит шаблон, если он есть у экземпляра. `locate` ищет уже поставленные маркеры. `run` берёт `test_instance` из датапака: шаблон ставится, функция запускается от угла площадки. У теста без функции команда сразу отвечает `commands.test.run.running`, а тик мира смотрит площадку: `accept` — `commands.test.summary`, `fail` или конец `max_ticks` (иначе 100; `setup_ticks` сначала только ждут) — `commands.test.summary.failed`. `stop` снимает ожидающие площадки этого измерения и отвечает `commands.test.summary` с их числом; пустая очередь — `commands.test.no_tests`. `store result` у `clear` и `reset` — число площадок |
| `op`/`deop` | 3 | права оператора | `ops.json` ванилы |
| `kick` | 3 | выгнать | причина попадает в ответ |
| `whitelist` | 3 | белый список | включённый список проверяется при входе; оператор проходит |
| `ban`/`ban-ip`/`banlist`/`pardon`/`pardon-ip` | 3 | баны | имя и IP проверяются при входе |
| `reload` | 2 | перечитать `ops.json` | датапаки переключаются через `/datapack` |
| `tick` | 3 | `query`, `rate`, `freeze`, `step`, `sprint` | `sprint` гоняет тики без пауз и в конце пишет отчёт операторам; клиент получает `ticking_state` и `ticking_step` |
| `debug start\|stop` | 3 | профиль тика в `debug/profile-*.txt` | запись MSPT по тикам, не `spark` |
| `jfr start\|stop` | 4 | запись Java Flight Recorder в `debug/server-*.jfr` | `Recording` стандартного профиля `default` во встроенной JVM; `start` пишет `debug/server-<дата>.jfr`, `stop` останавливает запись и отдаёт кликабельный путь. Повторный `start` и `stop` без записи отвечают ванильными ошибками. Без встроенной JVM (нет плагинов/API) — `commands.jfr.start.failed` |
| `perf start\|stop` | 4 | снимок нагрузки и профиль | — |
| `stop` | 4 | сохранить мир и выйти | — |
| `save-all`/`save-off`/`save-on` | 4 | автосейв | `save-all` просит автосейв вне расписания |
| `publish`/`unpublish` | 4 | LAN-публикация | только флаг, UPnP не трогаем |
| `transfer` | 3 | переслать на другой сервер | клиенту уходит пакет `transfer`, затем сессия закрывается |
| `setidletimeout` | 3 | таймаут простоя | нет игровых пакетов дольше N минут — сессия закрывается; 0 выключает таймаут |

## Чего пока нет

Список ниже сверяется тестом
[`commands_parity.rs`](../crates/net/tests/commands_parity.rs) с ванильным
деревом 26.4.1: тест падает, если ванильной команды нет в коде и она не
перечислена явно. Сейчас список пуст — все команды ванильного дерева
реализованы. `jfr` требует встроенной JVM моста (она поднимается при
наличии плагинов и API); без неё команда отвечает ванильной ошибкой запуска.

## Селекторы

Поддерживаются `@s`, `@p`, `@r`, `@a`, `@e` и имя игрока с аргументами:

```
@a[distance=..20,gamemode=creative]
@e[type=minecraft:cow,limit=5,sort=nearest,tag=farm]
@p[x=0,y=64,z=0,dx=10,dy=10,dz=10]
@a[name=Ali*,level=1..]
```

Разбираются `sort`, `limit`, `distance`, `dx`/`dy`/`dz`, `gamemode`, `name`,
`tag`, `scores`, `rot`; `type=` отличает моба от игрока.

## Подсказки

Литералы и аргументы клиент подсказывает сам по пакету `commands`. То, что
знает только сервер, он спрашивает пакетом `command_suggestion`: в дереве у
таких аргументов стоит `ask_server`, места те же, что у ванили (тест
`suggestions_ask_the_server_like_vanilla`). Отвечает
[suggest.rs](../crates/net/src/play/commands/suggest.rs):

- метки времени и шкалы `/time`, полоски боссов, секундомеры, хранилища;
- функции с `#тегами`, отложенные функции, датапаки, рецепты, последовательности;
- держатели счёта, цели `/trigger`, метки сущностей, модификаторы атрибутов;
- операторы, баны и белый список — только те имена, которым команда поможет;
- достижения и их критерии, структуры, таблицы лута, предикаты, шаблоны.

Совпадение ванильное: `da` находит и `minecraft:day`, и `my_pack:big_day`. К
этому добавляются имена команд плагинов и ответы `TabComplete`. Список
дополняется, а не заменяется: пустой ответ не затирает дерево.

## Консоль

Те же команды, что и в чате, без `/`: `chunkwake` читает `stdin` построчно.
`stop` завершает сервер, `top` печатает снимок нагрузки в лог.
