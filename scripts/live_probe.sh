#!/usr/bin/env bash
# Живой прогон: свой каталог сервера, плагины и бот. Останавливает только
# сервер, который запустил сам.
#
#   scripts/live_probe.sh <порт> <секунд после старта> <команда бота…>
#
# В команде бота {addr} и {packets} заменяются адресом и packets.json.
# PLUGINS="a.jar b.jar" — плагины (по умолчанию event-probe),
# SERVER=exe, PROPS="ключ=значение …", CONSOLE="команда;команда" — в консоль после бота,
# KEEP=1 — не стирать мир прошлого запуска (проверка сохранения),
# EXTRA="c.jar" — в каталог extra: их грузит на ходу `PluginManager.loadPlugin`,
# DATAPACK=каталог — датапак в мир до старта,
# DURING="команда;…" — в консоль через DURING_AFTER секунд после захода бота.
#
# Всё, что сервер прислал ботам, после прогона читают классы самой игры
# (`scripts/packet_check.py`); нечитаемый пакет — код возврата 1.
# PACKETS=0 — не проверять, CW_DUMP=файл — куда писать записи.
set -u
port=$1; wait_s=$2; shift 2
root=$(cd "$(dirname "$0")/.." && pwd)
server=${SERVER:-$root/target/debug/chunkwake.exe}
plugins=${PLUGINS:-$root/java/event-probe/build/libs/chunkwake-event-probe.jar}
dir=${LIVE_TMP:-/e/tmp/live}/$port
if [ -n "${KEEP:-}" ]; then
  rm -f "$dir/stop" "$dir/cmd" "$dir/stdin" "$dir/server.log"
else
  rm -rf "$dir"
fi
mkdir -p "$dir/plugins"
LIVE_DIR=$(cygpath -m "$dir"); export LIVE_DIR
[ -z "${plugins// /}" ] || cp $plugins "$dir/plugins/"
if [ -n "${EXTRA:-}" ]; then mkdir -p "$dir/extra"; cp $EXTRA "$dir/extra/"; fi
if [ -n "${DATAPACK:-}" ]; then
  mkdir -p "$dir/world/datapacks"; cp -r "$DATAPACK" "$dir/world/datapacks/"
fi
# Работающий exe Windows не даёт перезаписать: запускаем копию, чтобы сборка
# во время прогона не падала.
cp "$server" "$dir/server.exe"; server=$dir/server.exe
cat > "$dir/server.properties" <<P
server-ip=127.0.0.1
server-port=$port
online-mode=false
level-type=flat
level-seed=1
generate-structures=false
spawn-protection=0
max-players=20
view-distance=4
simulation-distance=4
difficulty=normal
gamemode=survival
$(printf '%s\n' ${PROPS:-})
P
# Боты операторы: офлайн-UUID считается от имени.
py -3.10 - "$dir/ops.json" ${OPS:-probe probe2 effects bot} <<'P'
import hashlib, json, sys, uuid
out = []
for n in sys.argv[2:]:
    h = bytearray(hashlib.md5(("OfflinePlayer:" + n).encode()).digest())
    h[6] = h[6] & 0x0F | 0x30; h[8] = h[8] & 0x3F | 0x80
    out.append({"uuid": str(uuid.UUID(bytes=bytes(h))), "name": n, "level": 4, "bypassesPlayerLimit": True})
json.dump(out, open(sys.argv[1], "w"))
P
if [ -z "${CHUNKWAKE_JAVA:-}" ]; then
  CHUNKWAKE_JAVA=$(find "$HOME/.gradle/jdks" -path '*25*' -name java.exe | head -1)
fi
export CHUNKWAKE_JAVA CHUNKWAKE_PLUGIN_API=${CHUNKWAKE_PLUGIN_API:-$root/java/dist}
log=$dir/server.log
[ "${PACKETS:-1}" = 0 ] || export CW_DUMP=${CW_DUMP:-$LIVE_DIR/packets.bin}
mkfifo "$dir/stdin" 2>/dev/null
( sleep 0.1; exec "$server" --dir "$(cygpath -w "$dir")" ) < <(tail -f -n +1 "$dir/console" 2>/dev/null & while [ ! -e "$dir/stop" ]; do sleep 0.3; [ -s "$dir/cmd" ] && { cat "$dir/cmd"; : > "$dir/cmd"; }; done) > "$log" 2>&1 &
pid=$!
# Без плагинов (PLUGINS=" ") строки о них не будет: готовность — конец загрузки мира.
ready='plugin(s) in\|of [0-9]* enabled\|Done ('
[ -n "$(ls "$dir/plugins")" ] || ready='chunks: view distance'
for _ in $(seq 1 240); do
  grep -q "$ready" "$log" && break
  kill -0 $pid 2>/dev/null || break
  sleep 0.25
done
if [ $# -gt 0 ]; then
  args=(); for a in "$@"; do a=${a//\{addr\}/127.0.0.1:$port}; args+=("${a//\{packets\}/$root/target/vanilla-cache/26.4.1/reports/packets.json}"); done
  timeout "$wait_s" "${args[@]}" > "$dir/bot.log" 2>&1 & bot=$!
  if [ -n "${DURING:-}" ]; then
    sleep "${DURING_AFTER:-5}"; printf '%s\n' "$DURING" | tr ';' '\n' > "$dir/cmd"
  fi
  wait $bot; echo "bot exit $?"
else
  sleep "$wait_s"
fi
printf '%s\n' "${CONSOLE:-eventprobe}" | tr ';' '\n' > "$dir/cmd"; sleep 1.5
echo stop > "$dir/cmd"
for _ in $(seq 1 40); do kill -0 $pid 2>/dev/null || break; sleep 0.25; done
touch "$dir/stop"
kill $pid 2>/dev/null
echo "log: $log"
[ "${PACKETS:-1}" = 0 ] && exit 0
dumps=("${CW_DUMP%.bin}".bin "${CW_DUMP%.bin}".[0-9]*.bin)
for i in "${!dumps[@]}"; do [ -s "${dumps[i]}" ] || unset "dumps[i]"; done
[ ${#dumps[@]} -gt 0 ] || exit 0
PYTHONUTF8=1 py -3.10 "$root/scripts/packet_check.py" "${dumps[@]}" || { echo "packets: ОШИБКИ"; exit 1; }
