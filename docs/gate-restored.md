# Восстановленный plugin gate (25.11.2026)

> Исторический прогон. После 25.11.2026 код менялся; 100/100 — результат этого
> набора плагинов на тот момент, а не текущая гарантия совместимости.

Исходный стенд `load-gate-extra` был удалён вместе с диском C:. Стенд собран
заново из Modrinth-плагинов для Paper/Bukkit/Spigot 26.3 и локальных
test/probe-плагинов.

## Результат

```
plugins: enabled 100 plugin(s) in 68896 ms
FAILED: (пусто)
LOADERR: (пусто)
SKIPPED: (пусто)
PANICS: 0
JARS: 104
PROBES: folia=True cw-folia=True
PROBE-FAIL: (пусто)
```

Контрольный прогон на финальном бинаре с dynamic worlds, player effects и
mob species — 25.11.2026 22:35, 100/100. Время плавает от сетевых проверок
плагинов (Geyser и др.): соседний прогон в 21:50 занял 136521 ms с тем же
результатом 100/100.

`JARS: 104` — 100 плагинов + библиотечные/зависимые jar-ы, которые Chunkwake
не считает отдельными плагинами. Финальный прогон 25.11.2026: 100/100, без failed/loaderr/skipped/panics. Гейт теперь **дожидается выполнения probe-задач** после enable: `FoliaProbe` должен пройти все 7 планировщиков (`all-schedulers-ok`), `ChunkwakeTest` — `folia: done global-fixed-rate (4/4)`. Если маркер не появился за 120 с, скрипт печатает `PROBE-FAIL` и возвращает exit 1. Раньше сервер убивался сразу после `enabled`, и FoliaProbe успевал только до `4/7` — часть Folia-планировщиков вообще не проверялась. Для GravesX в тестовом стенде отключён update-check (он зависает на сетевой загрузке библиотек). Добавлены ещё 4 тяжёлых NMS/API-плагина: `Skript`, `ProtocolLib`, `Orebfuscator`, `AxiomPaper`. Ранее были добавлены 6 реальных Paper/Folia-плагинов: `mob-heads`, `BuildPaste`, `no-enderman-grief`, `instantrestock`, `legacyfreecam`, `EnderChest`. CommandAPI и Pl3xMap больше не пропускаются:
добавлены `WorldData`, `ServerFunctionLibrary`, `LevelData`, `getSeed`,
`StreamMemberEncoder` и `CustomPacketPayload.codec`. Конфликт WorldEdit/FAWE
закрыт порядком зависимостей в `PluginClassGroup`: точное имя плагина
важнее `provides`-алиаса.

Полный список файлов:
[gate-restored-plugins.txt](gate-restored-plugins.txt).

## Важно

- Это **не побайтно тот же** набор, что старый 83/83: старые jar-ы утеряны.
  Набор собран заново из доступных 26.3-версий; часть проектов заменилась
  более новыми сборками.
- `journeymap` (клиентский мод), `QuickShop-Hikari` (конфликт WorldEdit),
  `EconomyShopGUI`, `ClickVillagers`, `FreedomChat`, `NexusCore`,
  `NexusAuctionHouse`, `DonutAuctionHouse`, `BKCommonLib`, `Sit`,
  `CrazyEnchantments` и `LagFixer` были исключены: они падали на этом стенде.
- Добавлены реальные Folia/Leaf-совместимые плагины: `Chunksmith`,
  `OneBlock`, `SmartSpawner`, `ClearLag++`, `Pl3xMap`, `AdvancedPortals`,
  `PvPManager`.
- CE включается; data pack загружает 45 recipes и 40 blocks,
  `CEProbe`/`CEStateProbe` проходят custom blocks, а `BlockState.blockState()`
  и entity world tracking hook больше не падают. Этот gate проверяет
  загрузку/enable плагинов, выполнение Folia/async probe-задач и отсутствие
  runtime-ошибок; полная parity произвольных плагинов им не доказывается.
- Отдельный CraftEngine parity-прогон: `CEProbe`/`CEStateProbe` на Paper и
  Chunkwake, 28/28 ключевых наблюдений совпали (BlockData, state, collision,
  drops, persist/fresh для `topaz_ore`, `table_lamp`, `palm_stairs`,
  `palm_door`). См. `docs/ce-parity.md` и `benchmarks/ce-parity/`.
- Console-command parity: 10 команд WorldEdit, Multiverse-Core, PlaceholderAPI,
  Chunky, BlueMap, ViaVersion, Plan, Skript, LuckPerms, TAB — 10/10 распознаны
  и вернули ожидаемый ответ на Paper и Chunkwake. Попутно исправлен
  `CommandSender.spigot()` у консоли (`Console.spigot()` теперь пересылает
  `BaseComponent` в лог, BlueMap больше не падает с NPE). См.
  `docs/plugin-commands.md` и `benchmarks/plugin-commands/`.
- Базовый `load-gate-server` (27/27) этим прогоном не восстанавливался.

## Свежий прогон (22.12.2026)

Повторный прогон `scripts/gate_restored.ps1` на debug-бинаре после правок
`PlayerProfile`/SkinsRestorer, `ChunkGenerator`/связи NMS `Blocks`,
`BlockPopulator`/целей враждебных мобов, блок-сущностей кастомных генераторов
и сохранения `FireBlock` при связывании полей `Blocks` (14:01:10 — 100
плагинов за 54369 ms, 0 loaderr, 0 паник):

```text
SUMMARY: 2026-12-22 14:01:10  INFO plugins: enabled 100 plugin(s) in 54369 ms
FAILED: (пусто)
LOADERR: (пусто)
SKIPPED: (пусто)
PANICS: 0
JARS: 103
PROBES: folia=True cw-folia=True
PROBE-FAIL: (пусто)
```

Все 100 доступных плагинов включились, probe-задачи Folia и ChunkwakeTest
прошли; в текущем стенде 103 jar (два старых jar из исторического набора
отсутствуют в окружении).

## Прогон 24.12.2026

103 jar, debug-сборка, свой каталог сервера, вход бота и 45 секунд работы.
Второй сервер с проверкой API шёл параллельно, поэтому время старта не показательно.

```text
plugins: 100 of 100 enabled in 69716 ms
failed: 0   panics: 0   NoSuch/Unsupported: 1
```

Отдельный прогон того же дня без соседей занял 36,6 с. Почти половину времени
медленного прогона (32 с) занял `ImageFrame`: он ждал ответа `api.loohpjames.com`
в `onEnable`.

Что осталось в журнале и почему:

| Запись | Причина |
|---|---|
| CraftEngine: `AbstractArrowProxy` | нет NMS-класса стрелы; свой вид у брошенных предметов CraftEngine не появится |
| FAWE: `BlockTypesCache` | нет NMS-адаптера FAWE для 26.3 |
| ProtocolLib: `handle cannot be NULL` | серверный injector-API не поддержан |
| ItemJoin: `no Vector class` | WorldEdit и FAWE стоят рядом: WorldGuard связан с одним, ItemJoin находит другой |
| nightcore: `Invalid ItemStack tag` | старый конфиг стенда; с чистыми настройками ошибки нет |
| `BindException`, `Read timed out`, токен DiscordSRV | окружение стенда |

## Воспроизведение

```powershell
powershell -ExecutionPolicy Bypass -File scripts/restore_gate_plugins.ps1
powershell -ExecutionPolicy Bypass -File scripts/gate_restored.ps1
```
