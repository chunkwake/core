"""Сверка генерации мира с ванилью: каждый биом и каждая структура на нескольких сидах.

Настоящий `server.jar` генерирует мир, а Java-агент (`scripts/worldgen_agent`)
записывает, в каком порядке декорировались чанки. Фичи на стыках чанков зависят
от этого порядка, поэтому Chunkwake декорирует чанки в записанном порядке, и
любая разница клеток — настоящая. Мир заморожен (`tick freeze`), естественного
спавна нет. Окна ставятся на ответы `/locate` для всех биомов и структур трёх
измерений; заодно сверяются сами ответы.

    cargo build -p chunkwake-worldgen --example vanilla_windows
    py -3.10 scripts/vanilla_worldgen.py --accept-vanilla-eula --work target/worldgen --seed 1 --seed 2026

Готовые миры в `--work` повторно не генерируются. `--features` пишет ещё и каждый
вызов фичи ванили (`features.txt`, нужен новый мир): по нему видно, какая фича
разошлась первой. Код возврата 1 — есть отличия.
"""

import argparse
import json
import os
import re
import subprocess
import sys
import time
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import vanilla_stand as stand
from vanilla_stand import GENERATED, JAR, ROOT, VERSION, Server

DIMS = ('overworld', 'the_nether', 'the_end')
NETHER = {'fortress', 'bastion_remnant', 'nether_fossil', 'ruined_portal_nether'}
END = {'end_city'}
# Половина окна в чанках: крупные постройки не помещаются в обычное.
REACH = {'mansion': 4, 'monument': 3, 'stronghold': 4, 'ancient_city': 4, 'trial_chambers': 3, 'fortress': 4, 'bastion_remnant': 3,
         'end_city': 3, 'mineshaft': 3, 'mineshaft_mesa': 3, 'pillager_outpost': 2, 'buried_treasure': 0}


def places(generated):
    """`(измерение, вид, имя)` всех биомов и структур."""
    data = generated / VERSION / 'data/minecraft/worldgen'
    nether = {'nether_wastes', 'soul_sand_valley', 'crimson_forest', 'warped_forest', 'basalt_deltas'}
    end = {'the_end', 'end_highlands', 'end_midlands', 'small_end_islands', 'end_barrens'}
    for kind, special in (('biome', (nether, end)), ('structure', (NETHER, END))):
        for file in sorted((data / kind).glob('*.json')):
            name = file.stem
            if name in ('the_void',):
                continue
            yield ('the_nether' if name in special[0] else 'the_end' if name in special[1] else 'overworld'), kind, name


def locate(server, args):
    out = []
    for dim, kind, name in places(args.generated):
        answer = server.packet(f'execute in minecraft:{dim} positioned 0 64 0 run locate {kind} minecraft:{name}')
        hit = re.search(r'\[(-?\d+), (?:~|-?\d+), (-?\d+)\]', answer)
        if hit:
            out.append([dim, kind, name, int(hit[1]), int(hit[2])])
        else:
            print(f'  не найдено: {kind} {name}', flush=True)
    return out


def windows(found):
    out = [['overworld', 'spawn', -3, -3, 2, 2], ['the_nether', 'spawn', -3, -3, 2, 2], ['the_end', 'spawn', -4, -4, 3, 3]]
    for dim, kind, name, x, z in found:
        cx, cz = x >> 4, z >> 4
        if kind == 'biome':
            out.append([dim, f'biome/{name}', cx - 1, cz - 1, cx + 1, cz + 1])
        else:
            r = REACH.get(name, 1 if 'shipwreck' in name or 'portal' in name or 'ruin' in name else 2)
            out.append([dim, f'structure/{name}', cx - r, cz - r, cx + r, cz + r])
    return out


def agent(args):
    """Собранный jar агента."""
    source = ROOT / 'scripts/worldgen_agent'
    out = args.work / 'agent'
    jar = out / 'agent.jar'
    files = sorted(source.glob('*.java'))
    if jar.exists() and all(jar.stat().st_mtime > f.stat().st_mtime for f in files):
        return jar
    out.mkdir(parents=True, exist_ok=True)
    tools = Path(args.java).parent
    subprocess.run([str(tools / 'javac'), '-encoding', 'UTF-8', '-d', str(out / 'classes'), *map(str, files)], check=True)
    manifest = out / 'manifest.txt'
    manifest.write_text('Premain-Class: Agent\nBoot-Class-Path: agent.jar\n')
    subprocess.run([str(tools / 'jar'), 'cfm', str(jar), str(manifest), '-C', str(out / 'classes'), '.'], check=True)
    return jar


def generate(work, seed, args):
    """Мир ванили в `work` и порядок декорации в `order.txt`."""
    ready = work / 'ready'
    if ready.exists():
        return
    work.mkdir(parents=True, exist_ok=True)
    (work / 'eula.txt').write_text('eula=true\n')
    hook = f'-javaagent:{args.agent}={work}' + (',blocks' if args.blocks else ',features' if args.features else '')
    server = Server('ваниль', [args.java, '-Xmx3G', hook, f'-Djdk.net.unixdomain.tmpdir={work}',
                               f'-XX:ActiveProcessorCount={args.threads}', '-jar', str(args.jar), 'nogui'], work,
                    f'level-type=minecraft:normal\nlevel-seed={seed}\ngenerate-structures=true\n')
    try:
        server.connect()
        for line in ('tick freeze', 'gamerule random_tick_speed 0', 'gamerule spawn_mobs false', 'gamerule advance_time false'):
            server.packet(line)
        server.sock.settimeout(900)
        cache = work / 'located.json'
        if not cache.exists():
            start = time.monotonic()
            cache.write_text(json.dumps(locate(server, args)))
            print(f'сид {seed}: поиск {time.monotonic() - start:.0f} с', flush=True)
        start = time.monotonic()
        for dim, _, x0, z0, x1, z1 in windows(json.loads(cache.read_text())):
            run = f'execute in minecraft:{dim} '
            server.packet(f'{run}run forceload add {x0 * 16} {z0 * 16} {x1 * 16} {z1 * 16}')
            end = time.monotonic() + 240
            for x in range(x0, x1 + 1):
                for z in range(z0, z1 + 1):
                    while 'passed' not in server.packet(f'{run}if loaded {x * 16} 64 {z * 16}'):
                        if time.monotonic() > end:
                            raise RuntimeError(f'чанк {dim} {x} {z} не загрузился')
                        time.sleep(0.05)
        server.packet('save-all flush')
        print(f'сид {seed}: чанки {time.monotonic() - start:.0f} с', flush=True)
        try:
            server.packet('stop')
        except (RuntimeError, OSError):
            pass
        server.proc.wait(120)
    finally:
        if server.proc.poll() is None:
            server.proc.kill()
    if 'error' in (work / 'order.txt').read_text():
        raise RuntimeError(f'агент не записал порядок: {work / "order.txt"}')
    ready.write_text('')


def compare(base, seed, dim, args):
    todo = [w for w in windows(json.loads((base / 'located.json').read_text())) if w[0] == dim]
    if args.only:
        todo = [w for w in todo if any(o in f'{dim}/{w[1]}' for o in args.only)]
    if not todo:
        return []
    tag = f'{dim}-{os.getpid()}'
    listing, located = base / f'windows-{tag}.txt', base / f'located-{tag}.txt'
    listing.write_text('\n'.join(' '.join(map(str, w[1:])) for w in todo))
    located.write_text('\n'.join(' '.join(map(str, w[1:])) for w in json.loads((base / 'located.json').read_text()) if w[0] == dim))
    command = [str(args.tool), str(args.generated / VERSION), str(base), str(seed), dim, str(listing)]
    if not args.only:
        command.append(str(located))
    try:
        run = subprocess.run(command, capture_output=True, encoding='utf8', creationflags=stand.LOW_PRIORITY)
        if os.environ.get('CHUNKWAKE_DIFFS'):
            print(run.stderr)
    finally:
        listing.unlink()
        located.unlink()
    if run.returncode:
        raise RuntimeError(f'{dim}: {run.stderr[-2000:]}')
    return [json.loads(line) for line in run.stdout.splitlines() if line.startswith('{')]


def main():
    sys.stdout.reconfigure(encoding='utf8')
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument('--accept-vanilla-eula', action='store_true', required=True)
    p.add_argument('--jar', type=Path, default=JAR)
    p.add_argument('--java', default=stand.java_25())
    p.add_argument('--generated', type=Path, default=GENERATED)
    p.add_argument('--tool', type=Path, default=ROOT / 'target/debug/examples/vanilla_windows.exe')
    p.add_argument('--work', type=Path, required=True, help='каталог миров; готовые используются снова')
    p.add_argument('--seed', type=int, action='append', required=True)
    p.add_argument('--only', action='append', help='часть имени `измерение/окно`; можно несколько раз')
    p.add_argument('--features', action='store_true', help='записать каждый вызов фичи ванили')
    p.add_argument('--blocks', action='store_true', help='записать ещё и каждый блок (только для малых миров)')
    p.add_argument('--threads', type=int, default=3, help='потоков ванили')
    p.add_argument('--limit', type=int, default=6, help='строк отличий на окно')
    args = p.parse_args()
    args.work = args.work.resolve()
    args.agent = agent(args)
    total, pairs, tiles = Counter(), Counter(), Counter()
    for seed in args.seed:
        base = args.work / str(seed)
        generate(base, seed, args)
        with ThreadPoolExecutor(3) as pool:
            for dim, rows in zip(DIMS, pool.map(lambda d: compare(base, seed, d, args), DIMS)):
                for r in rows:
                    if 'locate' in r:
                        total['locate'] += r['locate']
                        total['locate_bad'] += len(r['wrong'])
                        for line in r['wrong']:
                            print(f'{seed} {dim} /locate {line}')
                        continue
                    for key in ('chunks', 'missing', 'flows', 'blocks', 'biomes', 'tiles_seen', 'mobs_seen'):
                        total[key] += r[key]
                    total['tiles'] += len(r['tiles'])
                    total['mobs'] += len(r['mobs'])
                    if not (r['blocks'] or r['biomes'] or r['tiles'] or r['mobs'] or r['missing']):
                        continue
                    print(f"{seed} {dim}/{r['window']}: блоков {r['blocks']}, биомов {r['biomes']}, блок-сущностей {len(r['tiles'])}, "
                          f"сущностей {len(r['mobs'])}, без чанков {r['missing']}")
                    for n, ours, theirs, at in r['pairs']:
                        pairs[re.sub(r'\[.*?\]', '', f'{ours} | {theirs}')] += n
                    for n, ours, theirs, at in r['pairs'][:args.limit] + r['biome_pairs'][:args.limit]:
                        print(f'    {n:>6}  наше {ours} | ваниль {theirs}  {at}')
                    for at, ours, theirs in r['tiles']:
                        tiles[f"{(ours or '-').split()[0]} | {(theirs or '-').split()[0]}"] += 1
                    for at, ours, theirs in r['tiles'][:args.limit]:
                        print(f'    {at}\n        наше   {str(ours)[:300]}\n        ваниль {str(theirs)[:300]}')
                    for line in r['mobs'][:args.limit]:
                        print(f'    {line}')
    print('--- пары по всем окнам')
    for key, n in pairs.most_common(25):
        print(f'{n:>7}  {key}')
    for key, n in tiles.most_common(25):
        print(f'{n:>7}  блок-сущности {key}')
    print(dict(total))
    return 1 if any(total[k] for k in ('blocks', 'biomes', 'tiles', 'mobs', 'locate_bad', 'missing')) else 0


if __name__ == '__main__':
    sys.exit(main())
