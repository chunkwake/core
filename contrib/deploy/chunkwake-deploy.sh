#!/usr/bin/env bash
# Установка присланного бинарника Chunkwake и перезапуск службы.
# Ставится на тестовый сервер как /usr/local/sbin/chunkwake-deploy (root:root
# 0755). Пользователь deploy может запускать его через sudo без пароля;
# аргументы: путь к загруженному бинарнику и необязательный короткий git-хеш —
# он дописывается в конец motd в server.properties (прошлый хеш снимается).
# При неудачном старте возвращает предыдущий бинарник и server.properties.
set -euo pipefail

if [ "$#" -lt 1 ] || [ "$#" -gt 2 ]; then
  echo "usage: $0 /path/to/chunkwake [git-hash]" >&2
  exit 2
fi
src=$1
git_hash=${2:-}
if [ -n "$git_hash" ] && ! [[ "$git_hash" =~ ^[0-9a-fA-F]{7,40}$ ]]; then
  echo "chunkwake-deploy: invalid git hash: $git_hash" >&2
  exit 2
fi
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
props="$server_dir/server.properties"
port=$(sed -n 's/^server-port=//p' "$props" | head -n 1)
port=${port:-25565}
cd "$server_dir"

work=$(mktemp -d /tmp/chunkwake-deploy.XXXXXX)
tmp=$(mktemp /usr/local/bin/.chunkwake.new.XXXXXX)
cleanup() { rm -f "$tmp"; rm -rf "$work"; }
trap cleanup EXIT

# Проверяем новый бинарник от имени chunkwake, а не root.
install -m 0755 -o root -g root "$src" "$tmp"
version=$(runuser -u chunkwake -- env CHUNKWAKE_HOME="$server_home" "$tmp" --version 2>&1) || {
  echo "chunkwake-deploy: new binary failed to run:" >&2
  echo "$version" >&2
  exit 1
}
echo "new binary: $version"

had_props_backup=0
if [ -n "$git_hash" ]; then
  cp -p "$props" "$work/server.properties"
  had_props_backup=1
  python3 - "$props" "$git_hash" <<'PY'
import re
import sys

path, commit = sys.argv[1], sys.argv[2]
with open(path, "r", encoding="utf-8", newline="") as f:
    lines = f.readlines()

found = False
for i, line in enumerate(lines):
    if not re.match(r"^motd\s*=", line):
        continue
    eol = "\r\n" if line.endswith("\r\n") else ("\n" if line.endswith("\n") else "")
    value = line.split("=", 1)[1].rstrip("\r\n")
    # Снимаем хеш, добавленный прошлым деплоем, чтобы он не копился.
    base = re.sub(r" [0-9a-fA-F]{7,40}$", "", value)
    lines[i] = "motd=" + (f"{base} {commit}" if base else commit) + eol
    found = True
    break

if not found:
    if lines and not lines[-1].endswith(("\n", "\r")):
        lines[-1] += "\n"
    lines.append(f"motd={commit}\n")

with open(path, "w", encoding="utf-8", newline="") as f:
    f.writelines(lines)
PY
  echo "motd: $(sed -n 's/^motd=//p' "$props" | head -n 1)"
fi

had_prev=0
if [ -f "$dest" ]; then
  cp -p "$dest" "$prev"
  had_prev=1
fi
mv -f "$tmp" "$dest"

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
  if [ "$had_props_backup" -eq 1 ]; then
    cp -p "$work/server.properties" "$props"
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
