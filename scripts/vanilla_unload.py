"""Уход и возвращение игрока: что пережило выгрузку чанков у ванили и у Chunkwake.

Сцены из `vanilla_unload.json` строятся одинаковыми командами на обоих серверах.
Рядом висит бот-наблюдатель, он держит чанки. Мир сохраняется, бот уходит,
чанки выгружаются, бот возвращается, мир сохраняется ещё раз. Сравниваются
перемены между снимками: что сохранила ваниль, должно сохраниться и у нас.

    py -3.10 scripts/vanilla_unload.py --accept-vanilla-eula [--mode far] [--only boat]

Способы ухода: `far` — далеко, `nether` — в другое измерение, `logout` — выход с
сервера, `restart` — перезапуск сервера. Код возврата 1 — есть расхождения.
"""

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import vanilla_stand as stand
from vanilla_packets import BOT, offline
from vanilla_stand import GENERATED, JAR, LOW_PRIORITY, ROOT, VERSION, Regions, Server, full_id, state_text

SCENES = json.loads(Path(__file__).with_name('vanilla_unload.json').read_text('utf8'))
MODES = ('far', 'nether', 'logout', 'restart')
ORIGIN = 20           # чанк угла площадки
CHUNKS = 5            # площадка 5×5 чанков: обзор бота — два чанка
CELL, ROW = 10, 8     # клетка сцены и клеток в ряду
Y = -60
AWAY = 13             # секунд вдали: обе выгрузки успевают пройти
TIMER = 80            # на столько тиков могут разойтись счётчики двух серверов
# Служебное, случайное или то, чего касаются часы.
SKIP = {'UUID', 'UUIDLeast', 'UUIDMost', 'LootTableSeed', 'WorldUUIDLeast', 'WorldUUIDMost', 'Paper.Origin',
        'Paper.OriginWorld', 'Paper.SpawnReason', 'Bukkit.updateLevel', 'Spigot.ticksLived', 'keepPacked',
        'LastExecution', 'last_interacted_slot', 'seen_by_player', 'LastOutput', 'Paper.Range',
        'state_updating_resumes_at'}
# Шум ванили: лежащий предмет падает раз в четыре тика, снаряд копит высоту
# падения, животное в полной лодке сидит боком по чётности своего номера.
NOISE = [r'^item.*\bMotion\[', r'^cow\(item\).*(Motion|fall_distance)', r'Passengers\[\d\]\.(Rotation|Motion)', r'^(arrow|snowball|trident)\S*\.(LeftOwner|fall_distance)']


def flatten(value, path='', out=None):
    out = {} if out is None else out
    if isinstance(value, dict):
        if isinstance(value.get('attributes'), list):
            # Порядок атрибутов у ванили после перезапуска случаен.
            value = {**value, 'attributes': {full_id(a['id']): a for a in value['attributes']}}
        for k, v in value.items():
            k = k.removeprefix('minecraft:')
            if k not in SKIP:
                flatten(v, f'{path}.{k}' if path else k, out)
    elif isinstance(value, (list, tuple)) and len(value) <= 64:
        out[f'{path}#'] = len(value)
        for i, v in enumerate(value):
            flatten(v, f'{path}[{i}]', out)
    elif isinstance(value, bytes):
        out[path] = value.hex()
    else:
        out[path] = full_id(value)
    return out


def spot(i):
    base = ORIGIN * 16 + 3
    return base + i % ROW * CELL, base + i // ROW * CELL


def cell_of(x, z):
    base = ORIGIN * 16 + 3
    cx, cz = int((x - base + 2) // CELL), int((z - base + 2) // CELL)
    return cz * ROW + cx if 0 <= cx < ROW and 0 <= cz else -1


class Bot:
    """Бот, который просто стоит на сервере."""

    def __init__(self, server, probe):
        port = re.search(r'(?m)^server-port=(\d+)', (server.work / 'server.properties').read_text())[1]
        idle = server.work / 'idle.txt'
        idle.write_text('wait 3600000\n')
        self.log = (server.work / 'bot.log').open('ab')
        self.proc = subprocess.Popen(
            [probe, f'127.0.0.1:{port}', GENERATED / VERSION / 'reports/packets.json', BOT],
            env={**os.environ, 'CMD_FILE': str(idle)}, stdout=self.log, stderr=subprocess.STDOUT, creationflags=LOW_PRIORITY)
        until(server, f'execute if entity @a[name={BOT}]', 'бот не вошёл')

    def leave(self):
        self.proc.kill()
        self.proc.wait()
        self.log.close()


def until(server, command, what, timeout=60):
    end = time.monotonic() + timeout
    while 'passed' not in server.packet(command):
        if time.monotonic() > end:
            raise RuntimeError(f'{server.name}: {what}')
        time.sleep(0.05)


def snapshot(server):
    """Клетка → блоки с NBT, сущности и отложенные тики."""
    server.packet('tick freeze')
    time.sleep(0.15)
    reply = server.packet('save-all flush')
    if 'aved the' not in reply:
        raise RuntimeError(f'{server.name}: мир не сохранён: {reply}')
    side = ORIGIN + CHUNKS
    cells = {}
    at = lambda i: cells.setdefault(i, {'blocks': {}, 'tiles': {}, 'ticks': {}, 'mobs': []})
    folder = server.world()
    for (cx, cz), nbt in Regions(folder / 'region', side, side).load().items():
        if cx < ORIGIN or cz < ORIGIN:
            continue
        for section in nbt.get('sections', []):
            states = section.get('block_states')
            if not states or not states.get('data'):
                continue
            palette = [state_text(s) for s in states['palette']]
            bits = max(4, (len(palette) - 1).bit_length())
            per, mask = 64 // bits, (1 << bits) - 1
            for i in range(4096):
                y = section['Y'] * 16 + (i >> 8)
                name = palette[(states['data'][i // per] >> (i % per * bits)) & mask]
                if y >= Y and name != 'air':
                    x, z = cx * 16 + (i & 15), cz * 16 + (i >> 4 & 15)
                    n = cell_of(x, z)
                    at(n)['blocks'][local(n, x, y, z)] = name
        for tile in nbt.get('block_entities', []):
            n = cell_of(tile['x'], tile['z'])
            body = {k: v for k, v in tile.items() if k not in 'xyz'}
            at(n)['tiles'][local(n, tile['x'], tile['y'], tile['z'])] = flatten(body)
        for kind in ('block_ticks', 'fluid_ticks'):
            for t in nbt.get(kind, []):
                n = cell_of(t['x'], t['z'])
                at(n)['ticks'][(kind, *local(n, t['x'], t['y'], t['z']))] = full_id(t['i'])
    for (cx, cz), nbt in Regions(folder / 'entities', side, side).load().items():
        if cx < ORIGIN or cz < ORIGIN:
            continue
        for e in nbt.get('Entities', []):
            at(cell_of(e['Pos'][0], e['Pos'][2]))['mobs'].append(e)
    server.packet('tick unfreeze')
    return cells


def local(n, x, y, z):
    ox, oz = spot(n) if n >= 0 else (0, 0)
    return x - ox, y - Y, z - oz


def label(e):
    tags = ''.join(sorted(e.get('Tags', [])))
    inside = '+'.join(sorted(label(p) for p in e.get('Passengers', [])))
    return full_id(e.get('id', '?ссылка')) + (f'#{tags}' if tags else '') + (f'({inside})' if inside else '')


def named(mobs):
    """Сущности по имени с номером: одинаковые стоят в порядке места."""
    out = {}
    for e in sorted(mobs, key=lambda e: (label(e), [round(v, 1) for v in e['Pos']])):
        name, i = label(e), 1
        while (key := name if i == 1 else f'{name} №{i}') in out:
            i += 1
        out[key] = flatten(e)
    return out


def changes(before, after):
    return {k: (before.get(k), after.get(k)) for k in before.keys() | after.keys() if before.get(k) != after.get(k)}


def same_change(v, o):
    """Одинаковая ли перемена: у часов сравнивается ход, у остального — исход."""
    pairs = [p or (0, 0) for p in (v, o)]
    if all(isinstance(x, (int, float)) and not isinstance(x, bool) for p in pairs for x in p):
        moved = [p[1] - p[0] for p in pairs]
        floating = any(isinstance(x, float) for p in pairs for x in p)
        return abs(moved[0] - moved[1]) <= (0.05 if floating else TIMER)
    return False


def compare(scene, vanilla, ours):
    """Строки отличий: каждая сторона — пара снимков (до, после)."""
    empty = {'blocks': {}, 'tiles': {}, 'ticks': {}, 'mobs': []}
    v0, v1, o0, o1 = (s or empty for s in (*vanilla, *ours))
    out = []
    mobs = [named(s['mobs']) for s in (v0, v1, o0, o1)]
    names = [sorted(m) for m in mobs]
    if scene.get('final'):
        # Сцена снята на ходу: важно только то, чем всё кончилось.
        names[0] = names[2] = []
    if names[0] != names[2]:
        out.append(f'до ухода разное: ваниль {names[0]} | наше {names[2]}')
    if names[1] != names[3] or not scene.get('final') and (names[0] == names[1]) != (names[2] == names[3]):
        out.append(f'сущности: ваниль {names[0]} → {names[1]} | наше {names[2]} → {names[3]}')
    if scene.get('final'):
        v0, o0, mobs[0], mobs[2] = empty, empty, {n: {} for n in mobs[1]}, {n: {} for n in mobs[3]}
    parts = [('', *(m.get(n, {}) for m in mobs), n) for n in mobs[0] if all(n in m for m in mobs)]
    spots = v1['tiles'].keys() | o1['tiles'].keys() | v0['tiles'].keys() | o0['tiles'].keys()
    parts += [('блок ', *(s['tiles'].get(p, {}) for s in (v0, v1, o0, o1)), str(p)) for p in sorted(spots)]
    if not scene.get('moving'):
        parts.append(('', *(s['blocks'] for s in (v0, v1, o0, o1)), 'блоки'))
    for kind, a, b, c, d, name in parts:
        mine, theirs = changes(c, d), changes(a, b)
        for path in sorted(mine.keys() | theirs.keys(), key=str):
            v, o = theirs.get(path), mine.get(path)
            if scene.get('final') and name != 'блоки' and not (v and o):
                continue  # поле со значением по умолчанию пишет не каждый сервер
            if scene.get('final') and name != 'блоки' and same_change((0, v[1]), (0, o[1])):
                continue
            if v == o or same_change(v or (a.get(path) or 0,) * 2, o or (c.get(path) or 0,) * 2):
                continue
            if any(re.search(rule, f'{name}.{path}') for rule in scene.get('ignore', []) + NOISE):
                continue
            show = lambda change, was: f'{change[0]} → {change[1]}' if change else f'как было ({was.get(path)})'
            out.append(f'{kind}{name} {path}: ваниль {show(v, a)} | наше {show(o, c)}')
    if (bool(v1['ticks']), bool(v0['ticks'])) != (bool(o1['ticks']), bool(o0['ticks'])):
        out.append(f"отложенные тики: ваниль {len(v0['ticks'])} → {len(v1['ticks'])} | наше {len(o0['ticks'])} → {len(o1['ticks'])}")
    return out


def watch(server, scenes):
    """Ходит ли механизм: видели ли оба состояния проверяемого блока."""
    seen = {}
    end = time.monotonic() + 3
    while time.monotonic() < end:
        for i, s in enumerate(scenes):
            if test := s.get('watch'):
                x, z = spot(i)
                seen.setdefault(s['name'], set()).add('passed' in server.packet(f'execute positioned {x} {Y} {z} if block {test}'))
        if not seen:
            break
    return {k: len(v) == 2 for k, v in seen.items()}


def play(make, mode, scenes, probe):
    """Один сервер: построить, уйти, вернуться. Возвращает два снимка и ход механизмов."""
    server = make()
    bot = None
    middle = ORIGIN * 16 + CHUNKS * 8
    try:
        server.connect()
        for c in ('random_tick_speed 0', 'spawn_mobs false', 'advance_time false', 'advance_weather false', 'mob_griefing false', 'mob_drops false'):
            server.packet(f'gamerule {c}')
        server.packet('time set noon')
        bot = Bot(server, probe)
        server.packet(f'gamemode spectator {BOT}')

        def arrive():
            server.packet(f'execute in overworld run tp {BOT} {middle} -30 {middle}')
            for cx in range(ORIGIN, ORIGIN + CHUNKS):
                for cz in range(ORIGIN, ORIGIN + CHUNKS):
                    until(server, f'execute if loaded {cx * 16} 0 {cz * 16}', f'чанк {cx} {cz} не загрузился')

        arrive()
        time.sleep(1)
        for late in (False, True):
            for i, s in enumerate(scenes):
                x, z = spot(i)
                for c in s.get('late' if late else 'setup', []):
                    c = re.sub(r'\{([xz])([+-]\d+)?\}', lambda m: str((x if m[1] == 'x' else z) + int(m[2] or 0)), c)
                    reply = server.packet(f'execute positioned {x} {Y} {z} run {c}')
                    if re.search(r'nknown|ncorrect|xpected|rror|nvalid|<--', reply):
                        print(f"! {server.name}: {s['name']}: {c} → {reply[:160]}")
            # Событие блока (ход поршня) на диск не пишется: даём ему тик.
            time.sleep(0.06 if late else 2)
        before = snapshot(server)
        if mode == 'far':
            server.packet(f'tp {BOT} 3000 -30 3000')
        elif mode == 'nether':
            server.packet(f'execute in the_nether run tp {BOT} 0 100 0')
        elif mode == 'logout':
            bot.leave()
        else:
            bot.leave()
            server.stop()
            server = make()
            server.connect()
        if mode != 'restart':
            time.sleep(AWAY)
            if 'passed' in server.packet(f'execute if loaded {middle} 0 {middle}'):
                print(f'! {server.name}: {mode}: чанки не выгрузились')
        if mode in ('logout', 'restart'):
            bot = Bot(server, probe)
        arrive()
        time.sleep(1)
        walks = watch(server, scenes)
        return before, snapshot(server), walks
    finally:
        if bot and bot.proc.poll() is None:
            bot.leave()
        server.stop()


def run(mode, scenes, a, work):
    probe = work / a.probe.name
    if not probe.exists():
        shutil.copy2(a.probe, probe)
    makes = []
    for name in ('vanilla', 'ours'):
        home = work / mode / name
        shutil.rmtree(home, ignore_errors=True)
        home.mkdir(parents=True)
        (home / 'ops.json').write_text(json.dumps([{'uuid': offline(BOT), 'name': BOT, 'level': 4, 'bypassesPlayerLimit': True}]))
        if name == 'vanilla':
            (home / 'eula.txt').write_text('eula=true\n')
            command = [a.java, '-XX:ActiveProcessorCount=2', '-Xmx1G', f'-Djdk.net.unixdomain.tmpdir={work}',
                       '-jar', str(a.jar.resolve()), 'nogui']
            makes.append(lambda home=home, command=command: Server(f'ваниль/{mode}', command, home))
        else:
            exe = home / a.exe.name
            shutil.copy2(a.exe, exe)
            extra = 'metrics-port={metrics}\n' + f'generated-dir={GENERATED.resolve().as_posix()}\n'
            makes.append(lambda home=home, exe=exe: Server(f'chunkwake/{mode}', [str(exe), 'run', '--dir', str(home)], home, extra))
    with ThreadPoolExecutor(2) as pool:
        vanilla, ours = pool.map(lambda make: play(make, mode, scenes, probe), makes)
    rows = []
    for i, scene in enumerate(scenes):
        lines = compare(scene, [s.get(i) for s in vanilla[:2]], [s.get(i) for s in ours[:2]])
        name = scene['name']
        if vanilla[2].get(name) != ours[2].get(name):
            lines.append(f'механизм ходит: ваниль {vanilla[2].get(name)} | наше {ours[2].get(name)}')
        rows.append((f'{mode}/{name}', lines))
    return rows


def main():
    sys.stdout.reconfigure(encoding='utf8')
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument('--accept-vanilla-eula', action='store_true', required=True)
    p.add_argument('--jar', type=Path, default=JAR)
    p.add_argument('--exe', type=Path, default=ROOT / 'target/debug/chunkwake.exe')
    p.add_argument('--probe', type=Path, default=ROOT / 'target/debug/examples/opcmd_probe.exe')
    p.add_argument('--java', default=stand.java_25())
    p.add_argument('--mode', action='append', choices=MODES)
    p.add_argument('--only', action='append', help='часть имени сцены; можно несколько раз')
    p.add_argument('--limit', type=int, default=8, help='строк отличий на сцену')
    p.add_argument('--work', type=Path, help='каталог серверов; без него временный')
    a = p.parse_args()
    stand.load_defaults(GENERATED / VERSION / 'reports/blocks.json')
    scenes = [s for s in SCENES if not a.only or any(o in s['name'] for o in a.only)]
    assert len(scenes) <= ROW * ROW, 'сцены не помещаются на площадку'
    work = a.work or Path(tempfile.mkdtemp(prefix='cw-unload-'))
    work.mkdir(parents=True, exist_ok=True)
    began = time.monotonic()
    try:
        # По два способа сразу: четыре сервера, больше машине не надо.
        with ThreadPoolExecutor(2) as pool:
            rows = [r for part in pool.map(lambda m: run(m, scenes, a, work), a.mode or MODES) for r in part]
    finally:
        if not a.work:
            shutil.rmtree(work, ignore_errors=True)
    bad = 0
    for name, lines in rows:
        if lines:
            bad += 1
            print(f'ОТЛИЧИЕ   {name}')
            for line in lines[:a.limit]:
                print(f'    {line[:400]}')
            if len(lines) > a.limit:
                print(f'    … ещё {len(lines) - a.limit}')
    print(f'сцен {len(rows)}: отличается {bad}, время {time.monotonic() - began:.0f} с')
    sys.exit(1 if bad else 0)


if __name__ == '__main__':
    main()
