#!/usr/bin/env bash
# Установка присланного бинарника Chunkwake и перезапуск службы.
# Ставится на тестовый сервер как /usr/local/sbin/chunkwake-deploy (root:root
# 0755). Пользователь deploy может запускать его через sudo без пароля;
# аргумент — путь к загруженному бинарнику. При неудачном старте возвращает
# предыдущий бинарник.
set -euo pipefail

if [ "$#" -ne 1 ]; then
  echo "usage: $0 /path/to/chunkwake" >&2
  exit 2
fi
src=$1
# Симлинк не принимаем: root не должен ставить что угодно по чужой ссылке.
if [ ! -f "$src" ] || [ -L "$src" ]; then
  echo "chunkwake-deploy: not a regular file: $src" >&2
  exit 2
fi

dest=/usr/local/bin/chunkwake
prev=/usr/local/bin/chunkwake.prev
unit=chunkwake.service
server_dir=/srv/chunkwake
server_home=/var/lib/chunkwake

if [ ! -f "$server_dir/server.properties" ]; then
  echo "chunkwake-deploy: $server_dir/server.properties missing; run setup first" >&2
  exit 1
fi
port=$(sed -n 's/^server-port=//p' "$server_dir/server.properties" | head -n 1)
port=${port:-25565}
cd "$server_dir"

tmp=$(mktemp /usr/local/bin/.chunkwake.new.XXXXXX)
cleanup() { rm -f "$tmp"; }
trap cleanup EXIT

# Проверяем новый бинарник от имени chunkwake, а не root.
install -m 0755 -o root -g root "$src" "$tmp"
version=$(runuser -u chunkwake -- env CHUNKWAKE_HOME="$server_home" "$tmp" --version 2>&1) || {
  echo "chunkwake-deploy: new binary failed to run:" >&2
  echo "$version" >&2
  exit 1
}
echo "new binary: $version"

had_prev=0
if [ -f "$dest" ]; then
  cp -p "$dest" "$prev"
  had_prev=1
fi
mv -f "$tmp" "$dest"
trap - EXIT

restart_ok=1
systemctl restart "$unit" || restart_ok=0

ready=0
if [ "$restart_ok" -eq 1 ]; then
  for _ in $(seq 1 40); do
    state=$(systemctl show -p ActiveState --value "$unit" 2>/dev/null || true)
    if [ "$state" = "failed" ]; then
      break
    fi
    if [ "$state" = "active" ] && ss -H -ltn "sport = :$port" | grep -q .; then
      ready=1
      break
    fi
    sleep 1
  done
fi

if [ "$ready" -ne 1 ]; then
  echo "chunkwake-deploy: service did not become ready on port $port; rolling back" >&2
  journalctl -u "$unit" -n 60 --no-pager >&2 || true
  if [ -f "$server_dir/logs/latest.log" ]; then
    echo "--- latest.log ---" >&2
    tail -n 40 "$server_dir/logs/latest.log" >&2 || true
  fi
  if [ "$had_prev" -eq 1 ]; then
    mv -f "$prev" "$dest"
    systemctl restart "$unit" || true
  else
    systemctl stop "$unit" || true
  fi
  exit 1
fi
rm -f "$prev"
echo "chunkwake-deploy: OK ($(systemctl is-active "$unit"), port $port)"
