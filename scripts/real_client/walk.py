"""Записывает, как ходит настоящий клиент: эталон для физики ботов.

Ванильный сервер строит полосу, клиент проходит её по заданным клавишам, агент
пишет место и скорость игрока каждый тик. Записи лежат в crates/bots/tests/walks,
тест `walks` повторяет их физикой бота и сравнивает тик за тиком.

    py -3.10 scripts/real_client/walk.py --work E:/tmp/rc --accept-vanilla-eula
    py -3.10 scripts/real_client/walk.py --work E:/tmp/rc --accept-vanilla-eula --only ladder
"""
import argparse
import sys
import time
from pathlib import Path

from check import ROOT, Client, Run, start

# Что видит тест: полоса и запас вокруг неё.
AREA = (0, -63, 0, 24, -46, 44)
STILL = '10 - 0 0'

# Имя: что строится, откуда игрок идёт и маршрут «тиков клавиши поворот наклон».
WALKS = {
    'walk': ((), '12.5 -60 3.5', '30 up 30 0;10 - 30 0;15 up,left 30 0;15 right 30 0;15 down 30 0;15 - 30 0'),
    'sprint_jump': ((), '12.5 -60 3.5', '20 up,sprint 0 0;45 up,sprint,jump 15 0;5 up 200 0;15 up,jump,left 200 0;15 - 200 0'),
    'sneak_edge': (('fill 8 -60 6 16 -59 14 stone',), '12.5 -58 8.5',
                   '30 up,shift 20 0;20 up,left,shift 20 0;25 up,shift 250 0;10 shift 250 0;30 up 250 0;10 - 250 0'),
    'steps': (('setblock 12 -60 6 stone_slab', 'setblock 12 -60 8 oak_stairs[facing=south]', 'setblock 12 -59 9 stone_slab', 'setblock 12 -60 9 stone',
               'setblock 12 -60 12 snow[layers=5]', 'setblock 12 -60 14 dirt_path', 'setblock 12 -60 16 white_carpet', 'setblock 12 -60 18 farmland',
               'setblock 12 -60 20 oak_trapdoor[half=bottom]', 'setblock 12 -60 22 daylight_detector', 'setblock 12 -60 24 stone', 'setblock 12 -60 27 oak_fence'),
              '12.5 -60 3.5', '65 up 0 0;30 up,jump 0 0;25 up,sprint 0 0;12 up,sprint,jump 0 0;10 - 0 0'),
    'stairs_sprint': (tuple(f'fill 11 {-60 + i} {6 + i} 13 {-60 + i} {6 + i} oak_stairs[facing=south]' for i in range(7)) + ('fill 11 -54 13 13 -54 20 stone',),
                      '12.5 -60 3.5', '45 up,sprint 0 0;30 up,sprint 180 0;10 - 180 0'),
    'walls': (('fill 8 -60 8 16 -58 8 stone', 'fill 16 -60 8 16 -58 20 stone', 'setblock 13 -60 12 cobblestone_wall', 'setblock 15 -60 16 iron_bars'),
              '12.5 -60 4.5', '30 up,sprint 20 0;20 up,sprint 60 0;25 up -90 0;15 up,sprint 0 0;30 up,sprint,jump -60 0;30 up,left -30 0;10 - 0 0'),
    'ladder': (('fill 10 -60 8 14 -53 8 stone', 'fill 12 -60 7 12 -54 7 ladder[facing=north]'), '12.5 -60 5.5',
               '50 up 0 0;15 shift 0 0;15 - 0 0;20 jump 0 0;25 down,shift 0 0;60 up 0 0;10 - 0 0'),
    'vine_scaffold': (('fill 10 -60 8 14 -55 8 stone', 'fill 12 -60 7 12 -55 7 vine[south=true]', 'fill 6 -60 5 6 -56 5 scaffolding[distance=0]'), '6.5 -60 3.5',
                      '12 up 0 0;30 jump 0 0;10 - 0 0;25 shift 0 0;30 up,jump 0 0;20 up 180 0;15 - 180 0'),
    'ice': (('fill 8 -61 6 16 -61 16 ice', 'fill 8 -61 17 16 -61 28 blue_ice'), '12.5 -60 3.5', '40 up,sprint 0 0;20 - 0 0;25 right 0 0;25 up,sprint,jump 90 0;20 - 0 0'),
    'slime': (('fill 8 -61 6 16 -61 12 slime_block', 'setblock 12 -60 18 white_bed[part=foot,facing=south]', 'setblock 12 -60 19 white_bed[part=head,facing=south]'), '12.5 -54 8.5',
              '50 - 0 0;20 up 0 0;10 up,jump 0 0;40 up,jump 0 0;25 up 0 0;10 - 0 0'),
    'sticky_ground': (('fill 8 -61 6 16 -61 9 soul_sand', 'fill 8 -61 12 16 -61 15 honey_block', 'fill 11 -60 18 13 -54 18 honey_block', 'fill 11 -53 18 13 -53 26 stone'), '12.5 -60 3.5',
                      '40 up,sprint 0 0;25 up,jump 0 0;20 up,sprint 0 0;25 up,sprint,jump 0 0;10 - 0 0'),
    'honey_wall': (('fill 9 -60 8 9 -48 12 honey_block', 'fill 10 -61 6 14 -61 14 stone'), '10.31 -49 10.5', '35 up 90 0;15 up,left 90 0;30 left 90 0;10 - 90 0'),
    'swim': (('fill 4 -62 5 20 -62 36 stone', 'fill 4 -61 5 20 -61 36 water', 'fill 4 -60 5 20 -55 36 stone', 'fill 5 -61 6 19 -55 35 water'), '12.5 -54 8.5',
             '20 - 0 0;25 up 0 20;40 up,sprint 0 25;30 up,sprint 10 -35;15 shift 10 0;20 jump 10 0;30 up,jump 10 0;25 up,sprint,jump 0 0;10 - 0 0'),
    'shallow': (('fill 6 -61 8 18 -61 18 water', 'fill 6 -61 19 18 -61 24 oak_slab[waterlogged=true]'), '12.5 -60 4.5', '50 up,sprint 0 0;30 up,jump 0 0;20 up 180 0;20 - 0 0'),
    'current': (('fill 6 -60 6 18 -58 30 stone', 'fill 11 -60 7 13 -58 29 air', 'fill 11 -60 7 13 -60 7 water'), '12.5 -60 9.5', '40 - 0 0;30 up 180 0;20 right 180 0;25 jump 180 0;10 - 0 0'),
    'bubbles': (('fill 6 -60 6 18 -53 12 stone', 'fill 8 -60 8 9 -53 10 water', 'fill 14 -60 8 15 -53 10 water', 'fill 8 -61 8 9 -61 10 soul_sand', 'fill 14 -61 8 15 -61 10 magma_block'),
                '9 -59.5 9.5', '50 - 0 0;30 up -90 0;25 up,sprint,jump -90 0;60 - 0 0;40 jump 0 0;10 - 0 0'),
    'lava': (('fill 6 -61 6 18 -61 20 lava', 'fill 6 -62 6 18 -62 20 stone', 'effect give Ada fire_resistance infinite 0 true'), '12.5 -60 4.5',
             '40 up,sprint 0 0;30 up,jump 0 0;20 - 0 0;30 up,jump 0 0;10 - 0 0'),
    'stuck': (('fill 11 -60 6 13 -59 7 cobweb', 'fill 11 -61 11 13 -61 12 dirt', 'fill 11 -60 11 13 -60 12 sweet_berry_bush[age=0]', 'fill 11 -61 16 13 -60 18 powder_snow', 'fill 11 -62 16 13 -62 18 stone',
               # В кожаном шлеме игрок не мёрзнет, иначе сервер на ходу меняет скорость.
               'item replace entity Ada armor.head with leather_helmet'), '12.5 -60 4.5',
              '70 up 0 0;60 up,sprint 0 0;20 up,jump 0 0;50 up,sprint 0 0;20 up,jump 0 0;15 - 0 0'),
    'snow_boots': (('fill 11 -60 6 13 -58 9 powder_snow', 'item replace entity Ada armor.feet with leather_boots'), '12.5 -57 7.5', '15 - 0 0;12 up 0 0;25 up 180 0;20 up,jump 180 0;25 shift 180 0;15 - 0 0'),
    'low_ceiling': (('fill 10 -59 6 14 -58 12 stone', 'fill 10 -60 6 14 -60 12 stone_slab[type=bottom]', 'fill 10 -60 14 14 -58 20 stone', 'fill 12 -60 14 12 -59 20 air', 'fill 12 -59 16 12 -59 20 stone_slab[type=top]',
                     'fill 10 -60 24 14 -58 30 stone', 'fill 12 -60 24 12 -60 30 water', 'setblock 12 -60 30 stone'),
                    '12.5 -60 13.2', '15 up 0 0;25 up,shift 0 0;20 up 0 0;30 up,sprint 0 0;25 up,sprint 0 40;30 up,sprint 0 0;20 down 0 0;10 - 0 0'),
    'jump_boost': (('effect give Ada jump_boost infinite 2 true', 'effect give Ada speed infinite 1 true', 'fill 8 -60 14 16 -59 14 stone'), '12.5 -60 3.5', '15 up 0 0;40 up,sprint,jump 0 0;10 - 0 0'),
    'slow_falling': (('effect give Ada slow_falling infinite 0 true', 'fill 11 -60 3 13 -55 5 stone'), '12.5 -54 4.5', '60 up 0 0;20 up,jump 0 0;10 - 0 0'),
    'levitation': (('effect give Ada levitation infinite 1 true', 'fill 8 -52 3 16 -52 12 stone'), '12.5 -60 4.5', '60 up 0 0;20 up,sprint 180 0;10 - 0 0'),
    'water_gear': (('fill 4 -62 5 20 -62 36 stone', 'fill 4 -61 5 20 -56 36 stone', 'fill 5 -61 6 19 -56 35 water', 'effect give Ada dolphins_grace infinite 0 true',
                    'item replace entity Ada armor.feet with diamond_boots[enchantments={depth_strider:3}]'), '12.5 -55 8.5', '40 up 0 10;30 up,sprint 0 15;25 up 180 0;10 - 0 0'),
    'creative_flight': (('gamemode creative Ada', 'fill 8 -60 24 16 -57 24 stone'), '12.5 -60 4.5',
                        '2 jump 0 0;2 - 0 0;2 jump 0 0;15 jump 0 0;25 up 0 0;25 up,sprint 0 0;15 - 0 0;30 shift 0 0;20 up,sprint 180 0;10 - 0 0'),
}


def record(run, name):
    build, at, script = WALKS[name]
    ada = run.ada
    x0, y0, z0, x1, y1, z1 = AREA
    run.do('gamemode survival Ada', 'effect clear Ada', 'clear Ada', 'tp Ada 12.5 -40 60.5 0 0', f'fill {x0} -60 {z0} {x1} {y1} {z1} air',
           f'fill {x0} -63 {z0} {x1} -61 {z1} stone', 'kill @e[type=item]')
    if name != 'levitation':
        run.do('effect give Ada saturation 1 5 true')
    if build:
        run.do(*build)
    time.sleep(2.2 if 'water' in str(build) or 'lava' in str(build) else .3)
    run.do(f'tp Ada {at} 0 0')
    if name in ('honey_wall', 'slime', 'bubbles'):
        time.sleep(.1)
    else:
        time.sleep(1)
    script = STILL + ';' + script
    own = ada('attributes')
    ada('walk ' + script)
    ticks = sum(int(leg.split()[0]) for leg in script.split(';'))
    end, rows = time.time() + ticks / 20 + 15, ''
    time.sleep(ticks / 20)
    while not rows and time.time() < end:
        time.sleep(.2)
        rows = ada('walked')
    if not rows:
        raise RuntimeError(f'{name}: маршрут не закончен')
    rows = rows.rstrip('|').split('|')
    lines = [f'# {name}: записано с клиента {VERSION_NOTE}', *(f'build {b}' for b in build), 'start ' + at, 'route ' + script, 'area ' + ' '.join(map(str, AREA))]
    lines += ['cell ' + c for c in ada('cells ' + ' '.join(map(str, AREA))).split('|')]
    for item in own.rstrip('|').split('|'):
        lines.append(item if item.startswith('effect ') else 'attribute ' + item)
    if name == 'snow_boots':
        lines.append('leather_boots')
    return lines + ['at ' + row for row in rows]


VERSION_NOTE = '26.4.1'


def main():
    sys.stdout.reconfigure(encoding='utf8', line_buffering=True)
    args = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    args.add_argument('--work', type=Path, required=True)
    args.add_argument('--accept-vanilla-eula', action='store_true', required=True)
    args.add_argument('--only', choices=WALKS, action='append')
    args.add_argument('--out', type=Path, default=ROOT / 'crates/bots/tests/walks')
    args = args.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    work, clients = args.work.resolve(), []
    server = start(work, 'walk-' + (args.only or ['all'])[0], True, None)
    try:
        for rule in ('spawn_mobs false', 'advance_time false', 'advance_weather false', 'fall_damage false', 'fire_damage false', 'random_tick_speed 0', 'block_drops false'):
            server.packet('gamerule ' + rule)
        # Датчик света должен показывать одно и то же.
        server.packet('time set noon')
        server.packet('forceload add -16 -16 40 80')
        clients.append(Client(work, 'walk-' + (args.only or ['all'])[0], 'Ada', server.port))
        clients[0].ready()
        run = Run(server, clients[0], None)
        for name in args.only or WALKS:
            lines = record(run, name)
            (args.out / f'{name}.txt').write_text('\n'.join(lines) + '\n', 'utf8', newline='\n')
            first, last = (next(o).split()[1:4] for o in (iter([l for l in lines if l.startswith('at ')]), iter([lines[-1]])))
            print(f'{name}: тиков {sum(l.startswith("at ") for l in lines)}, {" ".join(first)} → {" ".join(last)}')
    finally:
        for client in clients:
            client.stop()
        server.stop()


if __name__ == '__main__':
    main()
