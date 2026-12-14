# Сравнение Paper и Chunkwake по p99 MSPT и TPS (2026-11-23)

Сырые данные к [`docs/ab-p99.md`](../../docs/ab-p99.md).

- `results.md` — отчёт со всеми 30 окнами по раундам, объединёнными
  перцентилями, TPS по `server_ticks` и парными знаковыми тестами.
- `samples/chunkwake/samples-rN-<scenario>.csv` и
  `samples/paper/samples-rN-<scenario>.csv` — сырые длительности
  `ServerTickEndEvent` в миллисекундах, по значению на строку.
- Сценарии: `cows200`, `cows1000`, `redstone`. Раунды: 1..5.
- Каждый раунд использует чистые каталоги серверов и один и тот же скрипт команд бота.

Сборка и запуск:

```powershell
cd java
gradlew --offline --no-daemon :perf-probe:jar dist

cd ..
cargo build --release -p chunkwake-server
powershell -ExecutionPolicy Bypass -File scripts/ab_p99.ps1 -Rounds 5 -SampleMs 15000
# Режим низкой нагрузки для общей рабочей машины:
powershell -ExecutionPolicy Bypass -File scripts/ab_p99.ps1 -Rounds 5 -SampleMs 15000 `
  -AffinityMask 255 -ProcessPriority BelowNormal
py -3 scripts/analyze_ab_p99.py
```

`results.md` и `samples/` в репозитории — от финальной release-сборки
(`172406d`) и парного прогона с низкой нагрузкой: оба сервера с affinity
`0xFF` и `BelowNormal`, 5 раундов по 15 с. `cache/` и `versions/` Paper
заранее копируются в каждый чистый стенд, чтобы сетевые сбои Paperclip не
прерывали раунд.

На каждой стороне работает один плагин — `PerfProbe` 1.2. Длительность тика
Chunkwake включает Rust-тик, Java-планировщик и тик плагина за тот же тик.
У Paper это полный тик сервера. TPS считается по дельте
`Server.getCurrentTick()` за окно, а не по числу событий тика Java. Chunkwake
использует release-бинарь и цикл тика `MissedTickBehavior::Burst`.

Прежний набор в режиме debug и `Skip` сохранён в истории git (коммит
`ae9275e`) и в `target/ab-p99-debug-skip`; его заменил этот прогон release/Burst.
