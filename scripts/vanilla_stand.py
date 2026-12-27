"""Стенд сверки: ванильный server.jar и Chunkwake выполняют одно и то же по тикам.

Оба сервера стоят на `tick freeze`. Сценарии из `vanilla_stand/*.json` строятся
одинаковыми командами, каждый на своей площадке 3×3 чанка. Дальше мир шагает по
одному тику, сохраняется, и файлы регионов сравниваются: блоки, NBT блоков,
отложенные тики и сущности.

    py -3.10 scripts/vanilla_stand.py --accept-vanilla-eula [--only redstone] [--ticks 40]

Код возврата 1 — есть расхождения, которых нет в списке известных.
"""

import argparse
import gzip
import json
import math
import os
import re
import shutil
import socket
import struct
import subprocess
import sys
import tempfile
import time
import zlib
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
VERSION = '26.4.1'
GENERATED = ROOT / 'target/vanilla-cache'
JAR = GENERATED / f'jar-{VERSION}/server.jar'
SCENARIOS = Path(__file__).with_name('vanilla_stand')
AREA = 48           # площадка 3×3 чанка
ROW = 8             # площадок в ряду
BASE = (16, -60, 16)  # точка сценария внутри площадки: угол среднего чанка
LOW_PRIORITY = 0x4000 if os.name == 'nt' else 0
EPS = 1e-6
RANDOM_TICKS = 400  # случайных тиков на секцию во втором проходе

# Случайное, служебное или зависящее от номера запуска.
SKIP_ENTITY = {'UUID', 'Paper.Origin', 'Paper.OriginWorld', 'Paper.SpawnReason', 'Bukkit.updateLevel',
               'Spigot.ticksLived', 'WorldUUIDLeast', 'WorldUUIDMost', 'Owner', 'Thrower', 'leash'}
SKIP_BLOCK = {'x', 'y', 'z', 'keepPacked', 'LootTableSeed', 'last_interacted_slot'}


# --- NBT и Anvil -------------------------------------------------------------

def read_nbt(data):
    pos = 0

    def take(fmt):
        nonlocal pos
        out = struct.unpack_from('>' + fmt, data, pos)
        pos += struct.calcsize('>' + fmt)
        return out[0] if len(out) == 1 else out

    def text():
        nonlocal pos
        n = take('H')
        raw = data[pos:pos + n]
        pos += n
        return raw.decode('utf8', 'replace')

    def array(fmt, n):
        nonlocal pos
        size = struct.calcsize('>' + fmt)
        out = struct.unpack_from(f'>{n}{fmt}', data, pos)
        pos += size * n
        return list(out)

    def value(kind):
        if kind <= 6:
            return take('xbhiqfd'[kind])
        if kind == 7:
            return array('b', take('i'))
        if kind == 8:
            return text()
        if kind == 9:
            inner, n = take('b'), take('i')
            items = [value(inner) for _ in range(n)]
            # Список разных типов хранится как список `{"": значение}`.
            return [v[''] if isinstance(v, dict) and v.keys() == {''} else v for v in items]
        if kind == 10:
            out = {}
            while (k := take('b')) != 0:
                name = text()
                out[name] = value(k)
            return out
        return array('i' if kind == 11 else 'q', take('i'))

    kind = take('b')
    text()
    return value(kind)


class Regions:
    """Чанки каталога с файлами `r.X.Z.mca`; неизменившиеся не разбираются заново."""

    def __init__(self, path, width, depth):
        self.path, self.width, self.depth = path, width, depth
        self.cache = {}

    def load(self):
        out = {}
        if not self.path.is_dir():
            return out
        for file in self.path.glob('r.*.*.mca'):
            rx, rz = map(int, file.name.split('.')[1:3])
            data = file.read_bytes()
            for i in range(len(data[:4096]) // 4):
                entry = int.from_bytes(data[i * 4:i * 4 + 4], 'big')
                key = (rx * 32 + i % 32, rz * 32 + i // 32)
                if entry == 0 or not (0 <= key[0] < self.width and 0 <= key[1] < self.depth):
                    continue
                at = (entry >> 8) * 4096
                size = int.from_bytes(data[at:at + 4], 'big')
                raw = data[at + 4:at + 4 + size]
                old = self.cache.get(key)
                if old is None or old[0] != raw:
                    body = {1: lambda b: zlib.decompress(b, 31), 2: zlib.decompress, 3: bytes}[raw[0]](raw[1:])
                    old = (raw, self.parse(read_nbt(body)))
                    self.cache[key] = old
                out[key] = old[1]
        return out

    def parse(self, nbt):
        return nbt


# Исходный плоский мир: в снимок попадают только отличия от него, поэтому
# несохранённый нетронутый чанк равен сохранённому.
FLAT = {-64: 'bedrock', -63: 'dirt', -62: 'dirt', -61: 'grass_block[snowy=false]'}


# Свойства по умолчанию: ваниль такие в палитру не пишет.
DEFAULTS = {}


def load_defaults(report):
    for name, block in json.loads(report.read_text(encoding='utf8')).items():
        state = next(s for s in block['states'] if s.get('default'))
        DEFAULTS[name] = state.get('properties', {})


def state_text(state):
    if isinstance(state, str):  # блок целиком по умолчанию
        state = {'id': state}
    name = state.get('id') or state['Name']
    props = DEFAULTS.get(name, {}) | (state.get('properties') or state.get('Properties') or {})
    name = name.removeprefix('minecraft:')
    return name + ('[' + ','.join(f'{k}={v}' for k, v in sorted(props.items())) + ']' if props else '')


class Blocks(Regions):
    def parse(self, nbt):
        cells = {}
        cx, cz = nbt['xPos'] * 16, nbt['zPos'] * 16
        for section in nbt['sections']:
            states = section.get('block_states')
            if not states:
                continue
            palette = [state_text(s) for s in states['palette']]
            y0 = section['Y'] * 16
            data = states.get('data')
            if not data:
                if palette[0] == 'air' and y0 != -64:
                    continue
                data, palette = [0] * 256, palette * 16
            bits = max(4, (len(palette) - 1).bit_length())
            per, mask = 64 // bits, (1 << bits) - 1
            for i in range(4096):
                word = data[i // per] & 0xFFFFFFFFFFFFFFFF
                name = palette[word >> (i % per * bits) & mask]
                if name != FLAT.get(y0 + (i >> 8), 'air'):
                    cells[cx + (i & 15), y0 + (i >> 8), cz + (i >> 4 & 15)] = name
        tiles = {(t['x'], t['y'], t['z']): clean(t, SKIP_BLOCK) for t in nbt.get('block_entities', [])}
        ticks = {}
        for kind in ('block_ticks', 'fluid_ticks'):
            for t in nbt.get(kind, []):
                ticks.setdefault((t['x'], t['y'], t['z']), []).append(f"{t['i'].removeprefix('minecraft:')} t={t['t']} p={t['p']}")
        return cells, tiles, {k: sorted(v) for k, v in ticks.items()}


def write_nbt(value):
    """Тип тега и его тело; числа и списки задаются классами ниже."""
    def text(s):
        return struct.pack('>H', len(s.encode())) + s.encode()
    if isinstance(value, bool):
        return 1, struct.pack('>b', value)
    if isinstance(value, Long):
        return 4, struct.pack('>q', value)
    if isinstance(value, int):
        return 3, struct.pack('>i', value)
    if isinstance(value, float):
        return 5, struct.pack('>f', value)
    if isinstance(value, str):
        return 8, text(value)
    if isinstance(value, tuple):
        return 11, struct.pack(f'>i{len(value)}i', len(value), *value)
    if isinstance(value, list):
        items = [write_nbt(v) for v in value]
        return 9, struct.pack('>bi', items[0][0] if items else 0, len(items)) + b''.join(b for _, b in items)
    out = b''
    for k, v in value.items():
        kind, body = write_nbt(v)
        out += bytes([kind]) + text(k) + body
    return 10, out + b'\0'


class Long(int):
    pass


RAIDS = 'world/dimensions/minecraft/overworld/data/minecraft/raids.dat'


def write_raids(work, scenarios, sites):
    """Рейды сценариев: номер рейда — номер сценария плюс один.

    Центр стоит в трёх чанках к северу от площадки и не загружен: рейд спит,
    пока сценарий не загрузит его чанк, а жители тем временем занимают точки.
    """
    raids = []
    for i, s in enumerate(scenarios):
        if 'raid' in s:
            x, z = sites[i] % ROW * AREA, sites[i] // ROW * AREA
            raid = {'id': i + 1, 'started': False, 'active': False, 'ticks_active': 0, 'raid_omen_level': 1,
                    'groups_spawned': 0, 'cooldown_ticks': 300, 'post_raid_ticks': 0, 'total_health': 0.0,
                    'group_count': 5, 'status': 'ongoing', 'center': (x + 24, -56, z - 40),
                    'heroes_of_the_village': [], **s['raid']}
            raid['ticks_active'], raid['center'] = Long(raid['ticks_active']), tuple(raid['center'])
            raids.append(raid)
    if raids:
        path = work / RAIDS
        path.parent.mkdir(parents=True, exist_ok=True)
        root = {'data': {'tick': 0, 'next_id': 1000, 'raids': raids}, 'DataVersion': 5023}
        path.write_bytes(gzip.compress(b'\x0a\0\0' + write_nbt(root)[1]))


def clean(nbt, skip):
    if isinstance(nbt, dict):
        return {k: clean(v, skip) for k, v in nbt.items() if k not in skip}
    if isinstance(nbt, list):
        return [clean(v, skip) for v in nbt]
    return nbt


# Поля с игровым временем: у серверов оно к началу сценариев разное.
CLOCKS = ('LastGossipDecay', 'LastRestock')


class Entities(Regions):
    start = 0

    def parse(self, nbt):
        out = []

        def add(e):
            out.append(clean({k: v for k, v in e.items() if k != 'Passengers'}, SKIP_ENTITY))
            for k in CLOCKS:
                if e.get(k):
                    out[-1][k] = e[k] - self.start
            for p in e.get('Passengers', []):
                add(p)
        for e in nbt.get('Entities', []):
            add(e)
        # UUID и срок злости случайны: сверяется, злится ли моб и на кого.
        names = {}

        def name(e):
            if e.get('UUID'):
                names[tuple(e['UUID'])] = e.get('id')
            for p in e.get('Passengers', []):
                name(p)
        for e in nbt.get('Entities', []):
            name(e)
        for e in out:
            if e.get('angry_at'):
                e['angry_at'] = names.get(tuple(e['angry_at']), '?')
            if e.get('anger_end_time', 0) > 0:
                e['anger_end_time'] = 1
        return out


# --- Серверы -----------------------------------------------------------------

def free_port():
    with socket.socket() as s:
        s.bind(('127.0.0.1', 0))
        return s.getsockname()[1]


class Server:
    def __init__(self, name, command, work, extra=''):
        self.name, self.work = name, work
        port, self.rcon, metrics = free_port(), free_port(), free_port()
        self.password = f'stand{self.rcon}'
        (work / 'server.properties').write_text(
            f'server-ip=127.0.0.1\nserver-port={port}\nonline-mode=false\nlevel-type=minecraft:flat\nlevel-seed=12345\n'
            'generate-structures=false\nview-distance=2\nsimulation-distance=3\ndifficulty=normal\nspawn-protection=0\n'
            f'pause-when-empty-seconds=-1\nenable-rcon=true\nrcon.port={self.rcon}\nrcon.password={self.password}\n'
            'broadcast-rcon-to-ops=false\nmax-tick-time=-1\n' + extra.format(metrics=metrics))
        self.log = work / 'stand.log'
        self.proc = subprocess.Popen(command, cwd=work, stdin=subprocess.DEVNULL, stdout=self.log.open('wb'),
                                     stderr=subprocess.STDOUT, creationflags=LOW_PRIORITY)
        self.sock = None

    def connect(self, timeout=150):
        end = time.monotonic() + timeout
        while b'RCON running' not in self.log.read_bytes():
            if self.proc.poll() is not None or time.monotonic() > end:
                raise RuntimeError(f'{self.name} не запустился, журнал: {self.log}\n' + self.tail())
            time.sleep(0.1)
        self.sock = socket.create_connection(('127.0.0.1', self.rcon), timeout=60)
        self.sock.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
        self.packet(self.password, 3)

    def tail(self):
        return self.log.read_text(encoding='utf8', errors='replace')[-1500:]

    def exact(self, n):
        out = b''
        while len(out) < n:
            part = self.sock.recv(n - len(out))
            if not part:
                raise RuntimeError(f'{self.name} закрыл RCON\n' + self.tail())
            out += part
        return out

    def packet(self, text, kind=2):
        body = text.encode()
        self.sock.sendall(struct.pack('<iii', len(body) + 10, 7, kind) + body + b'\0\0')
        size = struct.unpack('<i', self.exact(4))[0]
        return self.exact(size)[8:-2].decode('utf8', 'replace')

    def time(self):
        return int(re.search(r'(\d+) tick', self.packet('time query gametime'))[1])

    def step(self):
        start = self.time()
        self.packet('tick step 1')
        end = time.monotonic() + 20
        while (now := self.time()) != start + 1:
            if now > start + 1 or time.monotonic() > end:
                raise RuntimeError(f'{self.name}: шаг тика {start} → {now}')

    def world(self):
        for path in ('world/dimensions/minecraft/overworld', 'world'):
            if any((self.work / path / kind).is_dir() for kind in ('region', 'entities')):
                return self.work / path
        raise RuntimeError(f'{self.name}: мир не найден')

    def snapshot(self):
        reply = self.packet('save-all flush')
        if 'aved the' not in reply:
            raise RuntimeError(f'{self.name}: мир не сохранён: {reply}')
        if not hasattr(self, 'blocks'):
            if not any(self.work.rglob('r.*.mca')):
                return {}, {}  # Ничего ещё не менялось: сохранять было нечего.
            self.blocks, self.entities = (
                kind(self.world() / name, ROW * 3, self.rows * 3) for kind, name in ((Blocks, 'region'), (Entities, 'entities')))
            self.entities.start = self.start
        return self.blocks.load(), self.entities.load()

    def raids(self):
        """Записанные рейды по номеру."""
        path = self.work / RAIDS
        root = read_nbt(gzip.decompress(path.read_bytes())) if path.exists() else {}
        return {r['id']: r for r in root.get('data', {}).get('raids', [])}

    def stop(self):
        if self.proc.poll() is None:
            try:
                self.packet('stop')
                self.proc.wait(30)
            except (OSError, RuntimeError, AttributeError, subprocess.TimeoutExpired):
                self.proc.kill()
                self.proc.wait()


# --- Сравнение ---------------------------------------------------------------

def is_format(kind, path, vanilla, ours):
    """Разница записи, а не поведения: нет ключа, иначе хранится расписание.

    Сущность без `Health` — уже поведение: её урон остался бы незамеченным."""
    if path.endswith(' Health'):
        return False
    return kind == 'тики' or kind != 'блок' and (vanilla is None or ours is None)


def full_id(value):
    if isinstance(value, dict):
        return {(k if ':' in k or k != k.lower() else k): full_id(v) for k, v in value.items()}
    if isinstance(value, list):
        return [full_id(v) for v in value]
    return value.removeprefix('minecraft:') if isinstance(value, str) else value


def differ(a, b, path=''):
    """Отличия двух NBT: `(путь, ваниль, наше)`."""
    if isinstance(a, str) and isinstance(b, str):
        a, b = full_id(a), full_id(b)
    if isinstance(a, dict) and isinstance(b, dict):
        for k in sorted(a.keys() | b.keys()):
            yield from differ(a.get(k), b.get(k), f'{path}.{k}' if path else k)
    elif isinstance(a, list) and isinstance(b, list) and len(a) == len(b):
        for i, (x, y) in enumerate(zip(a, b)):
            yield from differ(x, y, f'{path}[{i}]')
    elif isinstance(a, float) and isinstance(b, float):
        if not math.isclose(a, b, rel_tol=1e-6, abs_tol=EPS):
            yield path, a, b
    elif a != b:
        yield path, a, b


def area(snapshot, index, north=0):
    """Состояние площадки в координатах сценария."""
    blocks, entities = snapshot
    ax, az = index % ROW * AREA, index // ROW * AREA
    ox, oy, oz = ax + BASE[0], BASE[1], az + BASE[2]
    cells, tiles, ticks, mobs = {}, {}, {}, []
    for cx in range(ax // 16, ax // 16 + 3):
        for cz in range((az - north) // 16, az // 16 + 3):
            if chunk := blocks.get((cx, cz)):
                for source, target in zip(chunk, (cells, tiles, ticks)):
                    for (x, y, z), v in source.items():
                        target[x - ox, y - oy, z - oz] = v
            for e in entities.get((cx, cz), []):
                e = dict(e)
                e['Pos'] = [e['Pos'][0] - ox, e['Pos'][1] - oy, e['Pos'][2] - oz]
                mobs.append(e)
    # Порядок сущностей в чанке не гарантирован: пары ищем по виду и месту.
    mobs.sort(key=lambda e: (e['id'], e.get('Tags', []), str(e.get('Item', {}).get('id')), [round(v, 2) for v in e['Pos']]))
    return cells, tiles, ticks, mobs


def resting(e):
    """Почти лежащий предмет: ваниль двигает его раз в 4 тика, и тик зависит от номера сущности."""
    m = e.get('Motion')
    return e['id'] == 'minecraft:item' and m and m[0] ** 2 + m[2] ** 2 <= 1e-3 and abs(m[1]) <= 0.17


def close(x, y):
    return all(abs(p - q) <= 0.02 for p, q in zip(x['Pos'], y['Pos']))


def compare(vanilla, ours):
    out = []
    for kind, a, b in zip(('блок', 'nbt', 'тики'), vanilla, ours):
        for at in sorted(a.keys() | b.keys()):
            x, y = a.get(at), b.get(at)
            if x == y:
                continue
            if kind == 'nbt' and x is not None and y is not None:
                out += [(kind, f'{at} {p}', u, v) for p, u, v in differ(x, y)]
            else:
                empty = None
                if kind == 'блок':
                    empty = FLAT.get(at[1] + BASE[1], 'air')
                out.append((kind, str(at), x or empty, y or empty))
    a, b = vanilla[3], ours[3]
    if [e['id'] for e in a] != [e['id'] for e in b]:
        x, y = (Counter(e['id'] for e in side) for side in (a, b))
        out.append(('сущности', 'лишние', sorted((x - y).elements()), sorted((y - x).elements())))
    else:
        for i, (x, y) in enumerate(zip(a, b)):
            if resting(x) and resting(y) and close(x, y):
                x, y = ({k: v for k, v in e.items() if k not in ('Pos', 'Motion')} for e in (x, y))
            out += [('сущность', f"{x['id'].removeprefix('minecraft:')}#{i} {p}", u, v) for p, u, v in differ(x, y)]
    return out


def check(scenario, vanilla, ours, i):
    x, y = area(vanilla, i), area(ours, i)
    if scenario.get('no_entities'):
        x, y = (*x[:3], []), (*y[:3], [])
    noise = scenario.get('random', [])
    # Случайные поля не должны решать, какая сущность какой соответствует.
    for mobs in (x[3], y[3]):
        mobs.sort(key=lambda e: (e['id'], e.get('Tags', []), json.dumps(e.get('Item'), sort_keys=True, default=str),
                                 [round(v, 2) for v in e['Pos']] if 'Pos' not in noise else [],
                                 *(e.get(k, 0) for k in ('Age', 'PickupDelay') if k not in noise)))
    def steady(d):
        if d[0] == 'блок':  # Случайное свойство блока, например `age` водоросли.
            a, b = (re.sub(rf"\b({'|'.join(noise)})=\w+", '', str(v)) if noise else v for v in d[2:4])
            return a != b
        return d[0] != 'сущность' or not any(f' {k}' in d[1] for k in noise)

    return [d for d in compare(x, y) if steady(d)]


RAIDERS = ('pillager', 'vindicator', 'witch', 'evoker', 'ravager')


def check_raid(scenario, vanilla, ours, x, y):
    """Рейд сценария и то, что общего у разбойников каждого вида.

    Состав волны случаен, поэтому сами сущности не сравниваются.
    """
    noise = scenario.get('random', [])
    if (x is None) != (y is None):
        return [('рейд', 'есть', x is not None, y is not None)]
    out = [('рейд', p, u, v) for p, u, v in differ(x or {}, y or {}) if not any(p.startswith(n) for n in noise)]
    for kind in RAIDERS:
        a, b = ([e for e in side[3] if e['id'] == f'minecraft:{kind}'] for side in (vanilla, ours))
        if a and b:
            for key in ('Wave', 'RaidId', 'CanJoinRaid', 'HandDropChances', 'OnGround'):
                u, v = (sorted({repr(e.get(key)) for e in side}) for side in (a, b))
                if u != v and key not in noise:
                    out.append(('разбойники', f'{kind} {key}', u, v))
    if x or y:
        u, v = (sum(bool(e.get('PatrolLeader')) for e in side[3]) for side in (vanilla, ours))
        if u != v:
            out.append(('разбойники', 'капитанов', u, v))
    exact = scenario.get('raiders')
    if exact:
        u, v = (sum(e['id'][10:] in RAIDERS for e in side[3]) for side in (vanilla, ours))
        if u != v:
            out.append(('разбойники', 'число', u, v))
    return out


def layout(scenarios):
    """Площадка каждого сценария: рейд действует в 96 блоках, ему нужен простор."""
    plain = sum('raid' not in s for s in scenarios)
    row, k, n, out = (plain + ROW - 1) // ROW, 0, 0, []
    for s in scenarios:
        if 'raid' in s:
            out.append((row + 3 + k // 2 * 5) * ROW + k % 2 * 5)
            k += 1
        else:
            out.append(n)
            n += 1
    return out


def load_scenarios(only):
    out = []
    for file in sorted(SCENARIOS.glob('*.json')):
        for item in json.loads(file.read_text(encoding='utf8')):
            item['name'] = f"{file.stem}/{item['name']}"
            if not only or any(o in item['name'] for o in only):
                out.append(item)
    return out


def java_25():
    """Java для ванили: `CHUNKWAKE_JAVA`, иначе JDK 25 из каталога Gradle."""
    found = sorted(Path.home().glob('.gradle/jdks/*25*/bin/java.exe')) + sorted(Path.home().glob('.gradle/jdks/*25*/bin/java'))
    return os.environ.get('CHUNKWAKE_JAVA') or (str(found[0]) if found else 'java')


def main():
    sys.stdout.reconfigure(encoding='utf8')
    sys.stderr.reconfigure(encoding='utf8')
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument('--accept-vanilla-eula', action='store_true', required=True)
    p.add_argument('--jar', type=Path, default=JAR)
    p.add_argument('--exe', type=Path, default=ROOT / 'target/debug/chunkwake.exe')
    p.add_argument('--java', default=java_25())
    p.add_argument('--generated', type=Path, default=GENERATED)
    p.add_argument('--only', action='append', help='часть имени сценария; можно несколько раз')
    p.add_argument('--ticks', type=int, help='не больше стольких тиков на сценарий')
    p.add_argument('--out', type=Path, help='полный отчёт в JSON')
    p.add_argument('--limit', type=int, default=6, help='строк отличий на сценарий')
    p.add_argument('--format', action='store_true', help='показать разницу записи NBT и расписания')
    p.add_argument('--all', action='store_true', help='не останавливаться на первом отличии: каждое поле и тик, где оно разошлось')
    p.add_argument('--zero', action='store_true', help='сравнивать и до первого тика')
    p.add_argument('--work', type=Path, help='каталог серверов; без него временный')
    args = p.parse_args()
    scenarios = load_scenarios(args.only)
    if not scenarios:
        sys.exit('нет подходящих сценариев')
    load_defaults(args.generated / VERSION / 'reports/blocks.json')
    work = args.work or Path(tempfile.mkdtemp(prefix='cw-stand-'))
    started = time.monotonic()
    report = []
    try:
        # `solo`: сценарий меняет правило или сложность всего мира.
        for group in [[s for s in scenarios if not s.get('solo')]] + [[s] for s in scenarios if s.get('solo')]:
            if group:
                report += session(work, group, args)
    finally:
        if not args.work:
            shutil.rmtree(work, ignore_errors=True)
    if args.out:
        args.out.write_text(json.dumps(report, ensure_ascii=False, indent=1), encoding='utf8')
    bad, known = (sum(r['status'] == status for r in report) for status in ('ОТЛИЧИЕ', 'известно'))
    print(f'сценариев {len(report)}: совпало {len(report) - bad - known}, отличается {bad}, известно {known}')
    print(f'время: {time.monotonic() - started:.0f} с')
    sys.exit(1 if bad else 0)


def session(work, scenarios, args):
    """Запустить оба сервера в новых мирах и прогнать сценарии."""
    for name in ('vanilla', 'ours'):
        shutil.rmtree(work / name / 'world', ignore_errors=True)
        (work / name).mkdir(parents=True, exist_ok=True)
        write_raids(work / name, scenarios, layout(scenarios))
    (work / 'vanilla/eula.txt').write_text('eula=true\n')
    exe = work / 'ours' / args.exe.name
    shutil.copy2(args.exe, exe)  # работающий exe мешал бы сборке
    servers = []
    try:
        servers.append(Server('ваниль', [args.java, '-XX:ActiveProcessorCount=2', '-Xmx1G',
                               f'-Djdk.net.unixdomain.tmpdir={work}',  # путь TEMP бывает слишком длинным
                               '-jar', str(args.jar.resolve()), 'nogui'],
                              work / 'vanilla'))
        servers.append(Server('chunkwake', [str(exe), 'run', '--dir', str(work / 'ours')], work / 'ours',
                              'metrics-port={metrics}\n' + f'generated-dir={args.generated.resolve().as_posix()}\n'))
        return run(servers, scenarios, args)
    finally:
        with ThreadPoolExecutor() as pool:
            list(pool.map(Server.stop, servers))


def run(servers, scenarios, args):
    pool = ThreadPoolExecutor(2)

    def both(action):
        return list(pool.map(action, servers))

    both(Server.connect)
    rules = ['random_tick_speed 0', 'spawn_mobs false', 'advance_time false', 'advance_weather false', 'mob_drops false']
    setup = ['tick freeze', 'tick rate 1000'] + [f'gamerule {r}' for r in rules] + ['time set noon', 'weather clear', 'kill @e']
    sites = layout(scenarios)
    rows = max(sites) // ROW + 1
    for server in servers:
        server.rows = rows
    full = (sum('raid' not in s for s in scenarios) + ROW - 1) // ROW
    for row in range(full):
        setup.append(f'forceload add 0 {row * AREA} {ROW * AREA - 1} {row * AREA + AREA - 1}')
    corners = [(site % ROW * AREA, site // ROW * AREA) for site in sites]
    for x, z in corners:
        if z >= full * AREA:
            setup.append(f'forceload add {x} {z} {x + AREA - 1} {z + AREA - 1}')

    def prefix(i, command):
        x, y, z = corners[i][0] + BASE[0], BASE[1], corners[i][1] + BASE[2]
        return f'execute positioned {x} {y} {z} run {command}'

    def prepare(server):
        for c in setup:
            reply = server.packet(c)
            if 'nknown' in reply or 'ncorrect' in reply:
                raise RuntimeError(f'{server.name}: {c} → {reply}')
        # Чанк тикает, только когда загружены и все его соседи.
        for x, z in corners:
            loaded(server, x, z, x + AREA - 1, z + AREA - 1)
        # Часть правил ванили смотрит на остаток игрового времени от 20.
        if raids:
            while server.time() % 20:
                server.step()

    def loaded(server, x0, z0, x1, z1):
        end = time.monotonic() + 60
        for x in range(x0 // 16, x1 // 16 + 1):
            for z in range(z0 // 16, z1 // 16 + 1):
                while 'passed' not in server.packet(f'execute if loaded {x * 16} 0 {z * 16}'):
                    if time.monotonic() > end:
                        raise RuntimeError(f'{server.name}: чанк {x} {z} не загрузился')
                    time.sleep(0.02)

    raids = any('raid' in s for s in scenarios)
    both(prepare)

    def commands(tick):
        out = []
        for i, s in enumerate(scenarios):
            # Ваниль не пересохраняет чанк, где сменились только счётчики
            # блок-сущностей: рядом мигает посторонний блок.
            if s.get('touch'):
                out.append((i, f"setblock ~12 ~40 ~12 {('stone', 'glass')[tick % 2]}"))
            for c in s['setup'] if tick == 0 else s.get('at', {}).get(str(tick), []):
                out.append((i, c))
        return out

    for server in servers:
        server.start = server.time()
    replies = {}

    def issue(tick, late=False):
        batch = [(i, c) for i, c in commands(tick) if bool(scenarios[i].get('final')) == late]
        a, b = both(lambda s: [s.packet(prefix(i, c)) for i, c in batch])
        # `wake`: загрузить чанки к северу от площадки, где стоит центр рейда.
        for i, s in enumerate(scenarios):
            if not late and tick == s.get('wake', -1):
                x, z = corners[i]
                both(lambda server: (server.packet(f'forceload add {x} {z - 80} {x + AREA - 1} {z - 1}'),
                                     loaded(server, x, z - 80, x + AREA - 1, z - 1)))
        for (i, c), x, y in zip(batch, a, b):
            if x != y:
                replies.setdefault(i, []).append(('ответ', f'{tick}: {c}', x, y))
            if re.search(r'<--\[HERE\]|Unknown|Invalid', x):
                print(f"! {scenarios[i]['name']}: ваниль не приняла «{c}»: {x[:160]}")

    # `final`: случайные тики, сравнивается только конец — его ждёт второй проход.
    length = [0 if s.get('final') else min(args.ticks or 10 ** 6, s.get('ticks', 40)) for s in scenarios]
    first, form, every = {}, {}, {}
    for tick in range(max(length) + 1):
        if tick:
            both(Server.step)
        issue(tick)
        a, b = both(Server.snapshot)
        seen = both(Server.raids) if raids else ({}, {})
        for i in range(len(scenarios)):
            if tick <= length[i] and (args.all or i not in first) and not scenarios[i].get('final'):
                if 'raid' in scenarios[i]:
                    x, y = (area(side, sites[i], 80) for side in (a, b))
                    diff = check_raid(scenarios[i], x, y, *(side.get(i + 1) for side in seen))
                else:
                    diff = check(scenarios[i], a, b, sites[i])
                rough = [d for d in diff if is_format(*d)]
                for d in rough:
                    form.setdefault(i, {}).setdefault((d[0], re.sub(r'^\S+#\d+ |^\(.*?\) ?|\[\d+\]', '', d[1])), (tick, *d))
                # Нулевой тик — мир до первого шага: события блоков (поршни)
                # ваниль при заморозке откладывает до него.
                diff = [d for d in diff if d not in rough]
                if diff and i not in first and (tick or args.zero):
                    first[i] = (tick, diff)
                if args.all and i in first:
                    fields = every.setdefault(i, {})
                    for d in diff:
                        fields.setdefault(d[:2], (d[0], f'{d[1]} @{tick}', *d[2:]))
    late = [i for i, s in enumerate(scenarios) if s.get('final')]
    if late:
        issue(0, True)
        both(lambda s: s.packet(f'gamerule random_tick_speed {RANDOM_TICKS}'))
        ticks = max(scenarios[i]['ticks'] for i in late)
        for tick in range(1, ticks + 1):
            both(Server.step)
        a, b = both(Server.snapshot)
        for i in late:
            if diff := [d for d in check(scenarios[i], a, b, sites[i]) if not is_format(*d)]:
                first[i] = (ticks, diff)
    for i, fields in every.items():
        first[i] = (first[i][0], list(fields.values()))
    formats = {}
    report = []
    for found in form.values():
        for key, row in found.items():
            formats.setdefault(key, []).append(row)
    for i, s in enumerate(scenarios):
        tick, diff = first.get(i, (None, []))
        diff = replies.get(i, []) + diff
        status = 'ok' if not diff else 'известно' if s.get('known') else 'ОТЛИЧИЕ'
        report.append(dict(name=s['name'], status=status, tick=tick, known=s.get('known'),
                           diff=[list(map(repr, d)) for d in diff], form=[list(map(repr, d)) for d in form.get(i, {}).values()]))
        print(f"{status:9} {s['name']}" + (f' — тик {tick}' if tick is not None else ''))
        if status == 'ОТЛИЧИЕ':
            for kind, at, x, y in diff[:args.limit]:
                print(f'    {kind} {at}: ваниль {str(x)[:150]} | наше {str(y)[:150]}')
            if len(diff) > args.limit:
                print(f'    … ещё {len(diff) - args.limit}')
    if args.format:
        print('Разница записи (сценариев: где, ваниль | наше):')
        for (kind, path), rows in sorted(formats.items(), key=lambda v: -len(v[1])):
            print(f'  {len(rows):3} {kind} {path}: {str(rows[0][3])[:70]} | {str(rows[0][4])[:70]}')
    return report


if __name__ == '__main__':
    main()
