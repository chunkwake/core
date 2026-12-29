"""Как мобы ведут себя в воде: одни и те же бассейны на server.jar и у нас.

Каждому виду — свой стеклянный бассейн. Минуту снимается положение каждого моба,
затем сравнивается, на какой высоте он держится, как быстро плывёт вдоль и
вверх-вниз, какую долю времени стоит и бывает ли вне воды. Случайность у каждого
сервера своя, поэтому сравниваются средние, а не путь.

    py -3.10 scripts/vanilla_pool.py --accept-vanilla-eula [--only cod] [--seconds 60]
"""

import argparse
import json
import os
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from vanilla_packets import offline
from vanilla_stand import GENERATED, JAR, LOW_PRIORITY, ROOT, VERSION, Server, java_25

SPECIES = ['cod', 'salmon', 'tropical_fish', 'pufferfish', 'tadpole', 'squid', 'glow_squid', 'dolphin', 'axolotl',
           'turtle', 'frog', 'guardian', 'nautilus', 'drowned', 'zombie', 'skeleton', 'slime', 'magma_cube',
           'sulfur_cube', 'cow', 'pig', 'sheep', 'chicken', 'horse', 'wolf', 'polar_bear', 'spider', 'creeper',
           'enderman', 'iron_golem', 'villager', 'rabbit', 'camel', 'skeleton_horse', 'strider', 'armadillo']
FLOOR, DEPTH, SIZE, ROW = -60, 10, 9, 6
ROOF = FLOOR + DEPTH + 8
NAMES = ['pool0', 'pool1', 'pool2', 'pool3']
POINT = re.compile(r'\[(-?[\d.]+(?:E-?\d+)?)d, (-?[\d.]+(?:E-?\d+)?)d, (-?[\d.]+(?:E-?\d+)?)d\]')


def corner(i):
    return i % ROW * (SIZE + 1), i // ROW * (SIZE + 1)


def watch(server, species, count, seconds, probe):
    server.connect()
    say = server.packet
    for rule in ('gamerule spawn_mobs false', 'gamerule mob_griefing false', 'gamerule random_tick_speed 0',
                 'time set midnight', 'gamerule advance_time false', 'difficulty normal', 'forceload add 0 0 63 63'):
        say(rule)
    port = re.search(r'(?m)^server-port=(\d+)', (server.work / 'server.properties').read_text())[1]
    # Дальше 32 блоков от игрока мобы не бродят: своему боту — квадрат 3×3 бассейна.
    bots, stands = [], sorted({(i % ROW // 3, i // ROW // 3) for i in range(len(species))})
    for n, (x, z) in enumerate(stands):
        x, z = (c * 3 * (SIZE + 1) + 1.5 * (SIZE + 1) for c in (x, z))
        say(f'fill {x - 1:.0f} {ROOF} {z - 1:.0f} {x + 1:.0f} {ROOF} {z + 1:.0f} barrier')
        bots.append(subprocess.Popen([probe, f'127.0.0.1:{port}', GENERATED / VERSION / 'reports/packets.json', NAMES[n],
                                      'gamemode creative', f'tp @s {x} {ROOF + 1} {z}'],
                                     env={**os.environ, 'HOLD_MS': str((seconds + 60) * 1000)}, stdout=subprocess.DEVNULL,
                                     stderr=subprocess.STDOUT, creationflags=LOW_PRIORITY))
    try:
        time.sleep(4)
        for i in range(len(species)):
            x, z = corner(i)
            say(f'fill {x} {FLOOR} {z} {x + SIZE + 1} {FLOOR + DEPTH + 3} {z + SIZE + 1} glass outline')
        for i in range(len(species)):
            x, z = corner(i)
            box = f'{x + 1} {FLOOR + 1} {z + 1} {x + SIZE}'
            say(f'fill {box} {FLOOR + DEPTH} {z + SIZE} water')
        time.sleep(1)
        for i, kind in enumerate(species):
            x, z = corner(i)
            for n in range(count):
                say(f'summon {kind} {x + 3 + n % 2 * 4}.5 {FLOOR + DEPTH // 2} {z + 3 + n // 2 * 4}.5 {{Tags:["{kind}{n}"],PersistenceRequired:1b}}')
        time.sleep(5)
        paths = {}
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            now = time.monotonic()
            for kind in species:
                for n in range(count):
                    if m := POINT.search(say(f'data get entity @e[tag={kind}{n},limit=1] Pos')):
                        paths.setdefault(kind, {}).setdefault(n, []).append((time.monotonic(), *map(float, m.groups())))
            time.sleep(max(0, 0.5 - (time.monotonic() - now)))
        return paths
    finally:
        for bot in bots:
            bot.kill()
            bot.wait()


def traits(path_list):
    """Что видно со стороны, по всем мобам вида."""
    high, flat, lift, still = [], [], [], []
    for path in path_list:
        for a, b in zip(path, path[1:]):
            dt = b[0] - a[0]
            step = ((b[1] - a[1]) ** 2 + (b[3] - a[3]) ** 2) ** 0.5 / dt
            high.append(b[2] - FLOOR - 1)
            flat.append(step)
            lift.append(abs(b[2] - a[2]) / dt)
            still.append(step < 0.05)
    if not high:
        return None
    return {'высота': statistics.mean(high), 'разброс': statistics.pstdev(high), 'вдоль': statistics.mean(flat),
            'вверх-вниз': statistics.mean(lift), 'стоит': statistics.mean(still), 'мобов': len(path_list)}


def main():
    sys.stdout.reconfigure(encoding='utf8')
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument('--accept-vanilla-eula', action='store_true', required=True)
    p.add_argument('--jar', type=Path, default=JAR)
    p.add_argument('--exe', type=Path, default=ROOT / 'target/debug/chunkwake.exe')
    p.add_argument('--probe', type=Path, default=ROOT / 'target/debug/examples/opcmd_probe.exe')
    p.add_argument('--java', default=java_25())
    p.add_argument('--only', action='append')
    p.add_argument('--seconds', type=int, default=60)
    p.add_argument('--count', type=int, default=4)
    p.add_argument('--work', type=Path, help='где завести временный каталог; ванили нужен путь покороче')
    p.add_argument('--vanilla', type=Path, help='готовый замер ванили: файл пишется, если его нет')
    a = p.parse_args()
    species = a.only or SPECIES
    work = Path(tempfile.mkdtemp(prefix='cw-pool-', dir=a.work))
    saved = json.loads(a.vanilla.read_text()) if a.vanilla and a.vanilla.exists() else None
    servers = []
    try:
        for name in ('vanilla', 'ours'):
            (work / name).mkdir()
            (work / name / 'ops.json').write_text(json.dumps(
                [{'uuid': offline(n), 'name': n, 'level': 4, 'bypassesPlayerLimit': True} for n in NAMES]))
        (work / 'vanilla/eula.txt').write_text('eula=true\n')
        exe = work / 'ours' / a.exe.name
        shutil.copy2(a.exe, exe)
        if not saved:
            servers.append(Server('ваниль', [a.java, '-XX:ActiveProcessorCount=2', '-Xmx1G',
                                             f'-Djdk.net.unixdomain.tmpdir={work}', '-jar', str(a.jar.resolve()), 'nogui'],
                                  work / 'vanilla'))
        servers.append(Server('chunkwake', [str(exe), 'run', '--dir', str(work / 'ours')], work / 'ours',
                              'metrics-port={metrics}\n' + f'generated-dir={GENERATED.resolve().as_posix()}\n'))
        with ThreadPoolExecutor() as pool:
            found = list(pool.map(lambda s: watch(s, species, a.count, a.seconds, a.probe), servers))
    finally:
        with ThreadPoolExecutor() as pool:
            list(pool.map(Server.stop, servers))
        shutil.rmtree(work, ignore_errors=True)
    tables = [{k: traits(list(v.values())) for k, v in side.items()} for side in found]
    vanilla = saved or tables[0]
    if a.vanilla and not saved:
        a.vanilla.write_text(json.dumps(vanilla))
    names = ['высота', 'разброс', 'вдоль', 'вверх-вниз', 'стоит', 'мобов']
    print(f"{'вид':16}" + ''.join(f'{n:>15}' for n in names) + '   (ваниль / наше)')
    for kind in species:
        v, o = vanilla.get(kind), tables[-1].get(kind)
        if v and o:
            print(f'{kind:16}' + ''.join(f'{v[n]:>8.2f}/{o[n]:<6.2f}' for n in names))
        else:
            print(f"{kind:16} ваниль {'есть' if v else 'нет'}, наше {'есть' if o else 'нет'}")


if __name__ == '__main__':
    main()
