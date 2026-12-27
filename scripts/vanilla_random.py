"""Стенд распределений: случайное у ванили и Chunkwake сравнивается по частотам.

Тик в тик случайное не сверить: у серверов разные генераторы. Поэтому оба
делают одно и то же сотни раз, а стенд проверяет, что исходы выпадают
одинаково часто: дискретные — критерием хи-квадрат, непрерывные —
Колмогорова — Смирнова. Отличием считается вероятность совпадения ниже
`--alpha`; проверок тысячи, поэтому порог строгий.

    py -3.10 scripts/vanilla_random.py --accept-vanilla-eula [--only mobs/zombie] [--samples 256]

Код возврата 1 — есть распределения, которые расходятся.
"""

import argparse
import json
import math
import os
import re
import shutil
import sys
import tempfile
import time
from collections import Counter, defaultdict
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import vanilla_stand as stand
from vanilla_stand import GENERATED, JAR, ROOT, VERSION, Regions, Server

SIDE = 16        # чанков в стороне квадрата `forceload`
Y = -60
FLOATS = 40      # столько разных чисел — уже непрерывная величина
KNOWN = json.loads(Path(__file__).with_name('vanilla_random_known.json').read_text(encoding='utf8'))


# --- Статистика --------------------------------------------------------------

def gamma_tail(a, x):
    """Верхняя неполная гамма-функция, делённая на гамму."""
    if x <= 0:
        return 1.0
    front = math.exp(a * math.log(x) - x - math.lgamma(a))
    if x < a + 1:
        term = total = 1 / a
        n = a
        while term > total * 1e-12:
            n += 1
            term *= x / n
            total += term
        return max(0.0, 1 - total * front)
    b = x + 1 - a
    c, d = 1e300, 1 / b
    h = d
    for i in range(1, 400):
        an = -i * (i - a)
        b += 2
        d = 1 / (an * d + b or 1e-300)
        c = b + an / c or 1e-300
        h *= d * c
        if abs(d * c - 1) < 1e-12:
            break
    return front * h


def chi_square(a, b):
    """Вероятность, что два набора частот — из одного распределения."""
    na, nb = sum(a.values()), sum(b.values())
    if not na or not nb:
        return 1.0 if na == nb else 0.0
    # Редкие исходы складываются вместе: хи-квадрат не любит малых ожиданий.
    cells, rare = [], [0, 0]
    for key in a.keys() | b.keys():
        x, y = a.get(key, 0), b.get(key, 0)
        if (x + y) * min(na, nb) / (na + nb) < 5:
            rare[0] += x
            rare[1] += y
        else:
            cells.append((x, y))
    if sum(rare):
        cells.append(tuple(rare))
    if len(cells) < 2:
        return 1.0
    total = 0.0
    for x, y in cells:
        ea, eb = (x + y) * na / (na + nb), (x + y) * nb / (na + nb)
        total += (x - ea) ** 2 / ea + (y - eb) ** 2 / eb
    return gamma_tail((len(cells) - 1) / 2, total / 2)


def kolmogorov(a, b):
    a, b = sorted(a), sorted(b)
    i = j = 0
    gap = 0.0
    while i < len(a) and j < len(b):
        v = min(a[i], b[j])
        while i < len(a) and a[i] == v:
            i += 1
        while j < len(b) and b[j] == v:
            j += 1
        gap = max(gap, abs(i / len(a) - j / len(b)))
    n = math.sqrt(len(a) * len(b) / (len(a) + len(b)))
    x = (n + 0.12 + 0.11 / n) * gap
    if x < 0.3:
        return 1.0
    return min(1.0, max(0.0, 2 * sum((-1) ** (k - 1) * math.exp(-2 * k * k * x * x) for k in range(1, 60))))


MISSING = '—'


def judge(a, b):
    """Сравнить выборки одного поля: `(вероятность, ваниль, наше)`."""
    numbers = [v for v in a + b if isinstance(v, (int, float))]
    if len(set(numbers)) > FLOATS:
        x, y = ([v for v in side if isinstance(v, (int, float))] for side in (a, b))
        p = kolmogorov(x, y) if x and y else 0.0
        show = lambda s: f'[{min(s):.4g}…{max(s):.4g}] среднее {sum(s) / len(s):.4g}' if s else MISSING
        best = (p, show(x), show(y))
        kinds = [Counter('число' if isinstance(v, (int, float)) else str(v) for v in side) for side in (a, b)]
        if len(kinds[0].keys() | kinds[1].keys()) == 1:
            return best
    else:
        best = (1.1, '', '')
        kinds = [Counter(str(v) for v in side) for side in (a, b)]
    p = chi_square(*kinds)
    if p < best[0]:
        def show(count, other):
            n = sum(count.values()) or 1
            order = sorted(count.keys() | other.keys(), key=lambda k: -abs(count.get(k, 0) / n - other.get(k, 0) / (sum(other.values()) or 1)))
            return ', '.join(f'{k[:90]}: {count.get(k, 0) / n:.1%}' for k in order[:4])
        best = (p, show(*kinds), show(*reversed(kinds)))
    return best


# --- Выборки -----------------------------------------------------------------

SKIP = {'UUID', 'Pos', 'Paper.Origin', 'Paper.OriginWorld', 'Paper.SpawnReason', 'Bukkit.updateLevel', 'Spigot.ticksLived',
        # Место и движение: после тика мобы расталкивают друг друга.
        'Motion', 'Rotation', 'OnGround', 'fall_distance', 'LastPoseTick', 'wasOnGround', 'home_pos', 'anchor_pos', 'bound_pos', 'DataVersion',
        # Решает ход первого тика, а не появление.
        'NoGravity', 'SpellTicks', 'angry_at', 'TicksFrozen', 'gaze_cooldown_ticks', 'hide_tooltip', 'Passengers', 'EatingHaystack', 'home_radius',
        'show_particles', 'show_icon', 'ambient',
        'WorldUUIDLeast', 'WorldUUIDMost', 'Owner', 'Thrower', 'leash', 'anger_end_time', 'x', 'y', 'z', 'keepPacked'}


def flatten(value, path='', out=None):
    """Лист NBT → значение; списки со своим `id` раскладываются по нему."""
    out = {} if out is None else out
    if isinstance(value, dict):
        for k, v in value.items():
            if k.removeprefix('minecraft:') not in SKIP:
                flatten(v, f'{path}.{k}' if path else k, out)
    elif isinstance(value, list) and value and isinstance(value[0], (dict, list)):
        out[f'{path}#'] = str(len(value))
        for i, v in enumerate(value):
            flatten(v, f"{path}[{v['id'] if isinstance(v, dict) and 'attrib' in path else i}]", out)
    elif isinstance(value, (list, tuple)):
        if len(value) <= 4:
            for i, v in enumerate(value):
                out[f'{path}[{i}]'] = v
        else:
            out[path] = str(value)
    else:
        out[path] = value
    return out


EMPTY = {'0', '0.0', '-1', '', '1', '1.0', '[]', '{}', '#'}


def simplify(entity):
    """Моб без того, что две записи одного и того же пишут по-разному."""
    out = dict(entity)
    if isinstance(out.get('variant'), str):
        out['variant'] = out['variant'].removeprefix('minecraft:')
    if entity['id'] == 'minecraft:armor_stand':
        out = {}
    attributes = {}
    for a in entity.get('attributes', []):
        name = a['id'].removeprefix('minecraft:')
        mods = {m['id'].removeprefix('minecraft:'): m['amount'] for m in a.get('modifiers', [])}
        attributes[name] = {'base': a.get('base'), **mods}
    if attributes:
        out['attributes'] = attributes
    if isinstance(out.get('Offers'), dict):
        out['Offers'] = {'Recipes': sorted(f"{r['buy']['id']}×{r['buy'].get('count', 1)}→{r['sell']['id']}" for r in out['Offers'].get('Recipes', []))}
    return out


def fill(side, other):
    """Пропущенный ключ — то же, что ноль, если другая сторона пишет его всегда."""
    if MISSING in side and MISSING not in other:
        zero = next((v for v in other if v == 0), None)
        if zero is not None:
            return [zero if v == MISSING else v for v in side]
    return side


def is_format(path, a, b):
    """Одна сторона всегда пишет значение по умолчанию, другая его опускает."""
    # База атрибута: ваниль пишет тронутую, мы выводим её из вида и возраста.
    if path.endswith('.base') and set(b) == {MISSING} and path.split('.')[1] not in ('spawn_reinforcements', 'jump_strength'):
        return True
    a, b = set(map(str, a)), set(map(str, b))
    if a == {MISSING}:
        a, b = b, a
    return b == {MISSING} and len(a) == 1 and a <= EMPTY


def compare_samples(vanilla, ours, samples=0, loose=False):
    """Списки словарей «поле → значение»: по каждому полю своя проверка."""
    out = []
    n, m = len(vanilla), len(ours)
    if n != m:
        # Число само случайно (седоки, добыча), только если с ним не совпал заказ.
        sure = samples in (n, m) and not loose or not n or not m
        out.append(('число', 0.0 if sure else math.erfc(abs(n - m) / math.sqrt(2 * (n + m))), str(n), str(m)))
    for path in sorted({k for s in vanilla + ours for k in s}):
        a, b = ([s.get(path, MISSING) for s in side] for side in (vanilla, ours))
        if a and b:
            a, b = fill(a, b), fill(b, a)
        if a and b and not is_format(path, a, b):
            out.append((path, *judge(a, b)))
    return out


# --- Группы ------------------------------------------------------------------

class Group:
    """Одна площадка: чанк со своей функцией и выборкой."""
    name = ''
    setup = []      # команды мира
    ticks = 0
    loose = False   # число находок само случайно, даже если совпало с заказом

    def __init__(self, args):
        self.args = args

    def cases(self):
        """`{имя: [строки функции]}`; `{x}`/`{z}` — угол чанка случая."""
        raise NotImplementedError

    def read(self, server, case, spot):
        raise NotImplementedError


class Mobs(Group):
    """`summon` без NBT проходит `finalizeSpawn`: снаряжение, варианты, размеры."""
    name = 'mobs'
    # Поздний день: полная сложность даёт снаряжение и чары чаще.
    setup = ['difficulty hard', 'time set 1600000t', 'gamerule max_entity_cramming 0']
    ticks = 1
    skip = {'player', 'ender_dragon'}

    def cases(self):
        rows = [r.split(';') for r in (self.args.generated / VERSION / 'reports/entities.csv').read_text(encoding='utf8').splitlines()] \
            if (self.args.generated / VERSION / 'reports/entities.csv').exists() else []
        kinds = sorted(r[0][10:] for r in rows if len(r) > 9 and r[8] and r[0][10:] not in self.skip)
        return {k: [f'summon minecraft:{k} {{x}}.5 {Y} {{z}}.5'] * self.args.samples for k in kinds}

    def read(self, server, case, spot):
        roots, queue = [], list(server.entities.get(spot, []))
        while queue:
            e = queue.pop()
            roots.append(e)
            queue += e.get('Passengers', [])
        return [flatten(simplify(e)) for e in roots if e['id'] == f'minecraft:{case}']


class Loot(Group):
    """Таблицы добычи: каждый бросок — в свою бочку, сверяются целые броски."""
    name = 'loot'
    folders = ('archaeology', 'charged_creeper', 'chests', 'dispensers', 'equipment', 'gameplay', 'pots', 'shearing', 'spawners', 'barrels')
    source = 'loot minecraft:{table}'
    prepare = []

    def tables(self):
        root = self.args.generated / VERSION / 'data/minecraft/loot_table'
        return [p.relative_to(root).with_suffix('').as_posix() for f in self.folders for p in sorted((root / f).rglob('*.json'))]

    def cell(self, n):
        return n % 16 - 8, Y + n // 256, n // 16 % 16 - 8

    def lines(self, table, source, prepare=(), wipe=()):
        top = Y + (self.args.samples - 1) // 256
        out = [f'fill {{x-8}} {Y} {{z-8}} {{x+7}} {top} {{z+7}} barrel', *prepare]
        for n in range(self.args.samples):
            x, y, z = self.cell(n)
            out.append(f'loot replace block {{x{x:+d}}} {y} {{z{z:+d}}} container.0 27 {source}')
        return out + list(wipe)

    def cases(self):
        return {t: self.lines(t, self.source.replace('{table}', t)) for t in self.tables()}

    def read(self, server, case, spot):
        out = []
        for tile in server.chunks.get(spot, {}).get('block_entities', []):
            if tile['id'] != 'minecraft:barrel':
                continue
            row = Counter()
            for item in tile.get('Items', []):
                name = item['id'].removeprefix('minecraft:')
                row[name] += item.get('count', 1)
                if name == 'goat_horn':
                    item.setdefault('components', {}).setdefault('minecraft:instrument', 'minecraft:ponder_goat_horn')
                for effect in item.get('components', {}).get('minecraft:suspicious_stew_effects', []):
                    effect.setdefault('duration', 160)
                for key, value in flatten(item.get('components', {})).items():
                    row[f'{name} {key.replace("minecraft:", "")}'] = value if not isinstance(value, str) else value[:80]
            out.append(row)
        # Бочек больше, чем бросков: лишние всегда пусты.
        out.sort(key=lambda r: not r)
        return out[:self.args.samples]


class Kills(Loot):
    """Добыча с мобов: `loot … kill`."""
    name = 'kills'
    setup = Mobs.setup[:1]

    def cases(self):
        out = {}
        for kind in Mobs(self.args).cases():
            top = Y + 1 + (self.args.samples - 1) // 256
            out[kind] = self.lines(kind, f'kill @e[type={kind},x={{x-8}},y={top + 1},z={{z-8}},dx=15,dy=9,dz=15,limit=1]',
                                   [f'summon {kind} {{x}} {top + 2} {{z}} {{NoAI:1b,NoGravity:1b,PersistenceRequired:1b,Age:0}}'])
        return out


class Digs(Loot):
    """Добыча с блоков, где есть случай: `loot … mine` без чар и с «Удачей III»."""
    name = 'digs'
    luck = re.compile('random_chance|table_bonus|apply_bonus|uniform|binomial|"weight"')
    tools = {'': 'diamond_pickaxe', '+fortune': 'diamond_pickaxe[enchantments={fortune:3}]', '+shears': 'shears'}

    def cases(self):
        report = json.loads((self.args.generated / VERSION / 'reports/blocks.json').read_text(encoding='utf8'))
        root = self.args.generated / VERSION / 'data/minecraft/loot_table/blocks'
        out = {}
        for path in sorted(root.glob('*.json')):
            block = path.stem
            if not self.luck.search(path.read_text(encoding='utf8')) or f'minecraft:{block}' not in report:
                continue
            props = report[f'minecraft:{block}'].get('properties', {})
            state = f'[age={props["age"][-1]}]' if 'age' in props else ''
            y = Y + 20
            for suffix, tool in self.tools.items():
                out[block + suffix] = self.lines(block, f'mine {{x}} {y} {{z}} {tool}',
                                                 [f'setblock {{x}} {y} {{z}} {block}{state} strict'], [f'setblock {{x}} {y} {{z}} air strict'])
        return out


class Trades(Group):
    """Сделки жителя: ваниль набирает их, только когда они нужны, — здесь при
    обращении в зомби, который уносит их с собой."""
    name = 'trades'
    setup = ['difficulty hard', 'gamerule max_entity_cramming 0']
    jobs = ('armorer', 'butcher', 'cartographer', 'cleric', 'farmer', 'fisherman', 'fletcher', 'leatherworker', 'librarian', 'mason', 'shepherd', 'toolsmith', 'weaponsmith')
    lands = ('desert', 'jungle', 'savanna', 'snow', 'swamp', 'taiga')

    def cases(self):
        sets = [(j, n, 'plains') for j in self.jobs for n in range(1, 6)] + [('fisherman', 5, t) for t in self.lands] + [('librarian', n, t) for t in self.lands for n in (1, 5)]
        near = f'x={{x-8}},y=-64,z={{z-8}},dx=15,dy=99,dz=15'
        bite = [f'summon zombie {{x}}.5 {Y} {{z}}.5 {{NoAI:1b}}',
                f'execute as @e[type=villager,{near}] run damage @s 1000 minecraft:mob_attack by @e[type=zombie,{near},limit=1]']
        return {f'{j}/{n}/{t}': [f'summon villager {{x}}.5 {Y} {{z}}.5 {{NoAI:1b,VillagerData:{{profession:{j},level:{n},type:{t}}}}}'] * self.args.samples + bite
                for j, n, t in sets}

    def read(self, server, case, spot):
        out = []
        for e in server.entities.get(spot, []):
            if e['id'] != 'minecraft:zombie_villager':
                continue
            row = {}
            for r in (e.get('Offers') or {}).get('Recipes', []):
                key = f"{r['buy']['id'][10:]}→{r['sell']['id'][10:]}"
                row[key] = 1
                for part in ('buy', 'buyB', 'sell'):
                    item = r.get(part) or {}
                    for effect in (item.get('components') or {}).get('minecraft:suspicious_stew_effects', []):
                        effect.setdefault('duration', 160)
                    row[f'{key} {part}'] = f"{item.get('id', '')[10:]}×{item.get('count', 1)}"
                    for k, v in flatten(item.get('components', {})).items():
                        row[f'{key} {part} {k}'.replace('minecraft:', '')] = v
                for k, zero in (('maxUses', 4), ('xp', 1), ('priceMultiplier', 0.0), ('specialPrice', 0), ('demand', 0), ('rewardExp', 1)):
                    row[f'{key} {k}'] = str(round(r.get(k, zero), 3))
            row['сделок'] = str(len((e.get('Offers') or {}).get('Recipes', [])))
            out.append(row)
        return out


class Deaths(Group):
    """Настоящая смерть (`/kill`): предметы на земле и их разлёт."""
    name = 'deaths'
    loose = True
    setup = Mobs.setup

    def cases(self):
        return {k: [f'summon {k} {{x}}.5 {Y} {{z}}.5 {{NoAI:1b,Age:0}}', f'kill @e[type={k},x={{x-8}},y=-64,z={{z-8}},dx=15,dy=99,dz=15]'] * self.args.samples
                for k in Mobs(self.args).cases()}

    def read(self, server, case, spot):
        out = []
        for e in server.entities.get(spot, []):
            if e['id'] == 'minecraft:item':
                name = e['Item']['id'][10:]
                row = {'предмет': name, f'{name}: штук': str(e['Item'].get('count', 1)), 'задержка': str(e.get('PickupDelay', 0))}
                row |= {f'скорость {a}': v for a, v in zip('xyz', e['Motion'])} | {f'место {a}': v % 1 for a, v in zip('xyz', e['Pos'])}
                row |= {f'{name} {k}'.replace('minecraft:', ''): v for k, v in flatten(e['Item'].get('components', {})).items()}
                out.append(row)
            elif e['id'][10:] != case:
                out.append({'предмет': e['id']})
        return out


class Drops(Deaths):
    """Слом блока командой: разлёт предмета."""
    name = 'drops'
    setup = []

    def cases(self):
        return {b: [f'setblock {{x}} {Y} {{z}} {b}', f'setblock {{x}} {Y} {{z}} air destroy'] * self.args.samples
                for b in ('dirt', 'oak_slab', 'chest', 'torch', 'white_carpet', 'oak_sapling')}


class Shots(Deaths):
    """Раздатчик и выбрасыватель: место и скорость вылета."""
    name = 'shots'
    setup = []
    ticks = 5
    things = ('stone', 'arrow', 'snowball', 'egg', 'fire_charge', 'experience_bottle', 'splash_potion', 'firework_rocket', 'wind_charge', 'tnt', 'cow_spawn_egg')

    def cases(self):
        out = {}
        for block, facing, things in (('dispenser', 'up', self.things), ('dispenser', 'south', self.things[:3]), ('dropper', 'up', self.things[:1])):
            for thing in things:
                lines = []
                for x in range(-7, 8, 2):
                    for z in range(-7, 8, 2 if facing == 'up' else 4):
                        lines += [f'setblock {{x{x:+d}}} {Y} {{z{z:+d}}} {block}[facing={facing}]{{Items:[{{Slot:0b,id:"{thing}",count:1}}]}}',
                                  f'setblock {{x{x:+d}}} {Y - 1} {{z{z:+d}}} redstone_block']
                out[f'{block}/{facing}/{thing}'] = lines
        return out

    def read(self, server, case, spot):
        out = []
        for e in server.entities.get(spot, []):
            row = {'сущность': e['id'], **{k: v for k, v in e.items() if k in ('Life', 'LifeTime', 'fuse', 'PickupDelay')}}
            row |= {f'скорость {a}': v for a, v in zip('xyz', e['Motion'])}
            row |= {f'место {a}': v % 2 if a != 'z' else v % 4 for a, v in zip('xyz', e['Pos'])}
            out.append(row)
        return out


class Slots(Group):
    """Какой из девяти слотов выберет раздатчик."""
    name = 'slots'
    ticks = 5

    def cases(self):
        items = ','.join(f'{{Slot:{i}b,id:"{n}_wool",count:1}}' for i, n in enumerate(('red', 'blue', 'green', 'lime', 'pink', 'cyan', 'gray', 'black', 'white')))
        out = {}
        for block in ('dispenser', 'dropper'):
            out[block] = [line for x in range(-8, 8) for z in range(-8, 8) for line in (
                f'setblock {{x{x:+d}}} {Y} {{z{z:+d}}} {block}[facing=up]{{Items:[{items}]}}', f'setblock {{x{x:+d}}} {Y - 1} {{z{z:+d}}} redstone_block')]
        return out

    def read(self, server, case, spot):
        return [{'пусто': str(set(range(9)) - {i['Slot'] for i in t.get('Items', [])})} for t in server.chunks[spot]['block_entities']]


class Growth(Group):
    """Случайные тики: каждая клетка поля — свой повтор."""
    name = 'growth'
    ticks = 40
    setup = ['time set 6000t', 'gamerule random_tick_speed 512']
    # растение: (почва, шаг посадки, высота столба, чем посажено)
    plants = {**{c: ('farmland[moisture=7]', 1, 1) for c in ('wheat', 'carrots', 'potatoes', 'beetroots', 'torchflower_crop')},
              'melon_stem': ('farmland[moisture=7]', 3, 1), 'pumpkin_stem': ('farmland[moisture=7]', 3, 1),
              'nether_wart': ('soul_sand', 1, 1), 'sweet_berry_bush': ('grass_block', 1, 1), 'cactus': ('sand', 2, 5), 'bamboo': ('grass_block', 2, 14),
              'bamboo_sapling': ('grass_block', 2, 10), 'twisting_vines': ('warped_nylium', 1, 12), 'chorus_flower': ('end_stone', 7, 8),
              'brown_mushroom': ('mycelium', 5, 1), 'open_eyeblossom': ('grass_block', 1, 1), 'leaf_litter': ('grass_block', 1, 1),
              'copper_block': ('stone', 1, 1), 'exposed_copper': ('stone', 3, 1), 'copper_block/apart': ('stone', 5, 1), 'budding_amethyst': ('stone', 3, 2),
              'oak_leaves[distance=7]': ('stone', 1, 1), 'ice': ('glowstone', 1, 1), 'snow[layers=3]': ('glowstone', 1, 1),
              'farmland[moisture=7]': ('stone', 1, 1), 'redstone_ore[lit=true]': ('stone', 1, 1), 'tube_coral_block': ('stone', 1, 1),
              'fire': ('oak_planks', 3, 1), 'turtle_egg': ('sand', 1, 1), 'mangrove_propagule': ('stone', 2, 1), 'crimson_nylium': ('stone', 1, 1),
              'sugar_cane': ('grass_block', 1, 4), 'grass_block': ('dirt', 1, 1), 'pitcher_crop': ('farmland[moisture=7]', 1, 2),
              'potted_open_eyeblossom': ('stone', 1, 1), 'pumpkin_stem[age=7]': ('farmland[moisture=7]', 3, 1), 'red_mushroom': ('mycelium', 5, 1),
              'oak_sapling': ('dirt', 7, 1), 'mangrove_propagule[hanging=true]': ('stone', 1, 1)}

    def cases(self):
        out = {}
        for name, (soil, step, _) in self.plants.items():
            block = name.split('/')[0]
            lines = [f'fill {{x-8}} {Y - 1} {{z-8}} {{x+7}} {Y - 1} {{z+7}} {soil}']
            if name == 'sugar_cane':
                lines += [f'fill {{x-8}} {Y - 1} {{z{z:+d}}} {{x+7}} {Y - 1} {{z{z:+d}}} water' for z in range(-7, 8, 3)]
            if name == 'crimson_nylium':
                lines += [f'fill {{x-8}} {Y + 1} {{z-8}} {{x+7}} {Y + 1} {{z+7}} stone']
            if 'ice' in name:
                lines += [f'fill {{x-8}} {Y} {{z-8}} {{x+7}} {Y} {{z+7}} glass', f'fill {{x-7}} {Y} {{z-7}} {{x+6}} {Y} {{z+6}} air']
            if name == 'frosted_ice':
                # Заливка разом: лёд, поставленный по клетке, тает от соседей.
                lines += [f'fill {{x-7}} {Y} {{z-7}} {{x+6}} {Y} {{z+6}} frosted_ice']
            level = Y - 1 if name == 'grass_block' else Y
            if name == 'grass_block':
                step = 5
            for x in range(-7, 7, step):
                for z in range(-7, 7, step):
                    if name != 'frosted_ice' and (name != 'sugar_cane' or (z + 7) % 3):
                        lines.append(f'setblock {{x{x:+d}}} {level} {{z{z:+d}}} {block}')
            out[name] = lines
        for vine in ('cave_vines', 'weeping_vines'):
            out[vine] = [f'fill {{x-8}} {Y + 20} {{z-8}} {{x+7}} {Y + 20} {{z+7}} netherrack', f'fill {{x-7}} {Y + 19} {{z-7}} {{x+6}} {Y + 19} {{z+6}} {vine}']
        return out

    def read(self, server, case, spot):
        cells = stand.Blocks('', 0, 0).parse(server.chunks[spot])[0]
        soil, step, high = self.plants.get(case, ('', 1, 0))
        if case == 'grass_block':
            step = 1
        x0, z0 = spot[0] * 16 + 1, spot[1] * 16 + 1
        out = []
        for x in range(0, 14, step):
            for z in range(0, 14, step):
                if case == 'sugar_cane' and z % 3 == 0:
                    continue
                at = lambda y: cells.get((x0 + x, y, z0 + z), '' if y >= Y else 'grass')
                if high:
                    column = [at(y) for y in range(Y, Y + high)]
                else:
                    column = [at(y) for y in range(Y + 19, Y - 1, -1)]
                out.append({'почва': at(Y - 1), 'низ': column[0], 'высота': str(sum(map(bool, column))), 'верх': next((b for b in reversed(column) if b), '')})
        return out


class Night(Growth):
    """То же ночью: черепашьи яйца, цветки-глазки."""
    name = 'night'
    setup = ['time set 21500t', 'gamerule random_tick_speed 512']
    plants = {k: Growth.plants[k] for k in ('turtle_egg', 'open_eyeblossom', 'wheat', 'grass_block', 'brown_mushroom', 'oak_sapling')}


class Frost(Growth):
    """Ледоступный лёд живёт по тикам, а не по случайным."""
    name = 'frost'
    ticks = 150
    setup = ['time set 6000t', 'gamerule random_tick_speed 0']
    plants = {'frosted_ice': ('stone', 1, 1)}


class Meal(Group):
    """Костная мука из раздатчика."""
    name = 'meal'
    ticks = 6
    plants = {**{c: 'farmland[moisture=7]' for c in ('wheat', 'carrots', 'potatoes', 'beetroots', 'melon_stem', 'torchflower_crop')},
              'sweet_berry_bush': 'grass_block', 'oak_sapling': 'grass_block', 'bamboo': 'grass_block', 'sea_pickle': 'stone', 'crimson_fungus': 'crimson_nylium',
              'brown_mushroom': 'mycelium', 'cherry_sapling': 'grass_block', 'pink_petals': 'grass_block', 'azalea': 'grass_block',
              **{c: 'grass_block' for c in ('short_grass', 'fern', 'bush', 'firefly_bush', 'wildflowers[flower_amount=2]', 'bamboo_sapling', 'spruce_sapling',
                                            'birch_sapling', 'dark_oak_sapling', 'sunflower', 'mangrove_propagule')},
              'pumpkin_stem[age=5]': 'farmland[moisture=7]', 'pitcher_crop[age=1]': 'farmland[moisture=7]', 'pitcher_crop[age=2]': 'farmland[moisture=7]',
              'red_mushroom': 'mycelium', 'warped_fungus': 'warped_nylium', 'short_dry_grass': 'sand', 'tall_dry_grass': 'sand', 'netherrack': 'crimson_nylium',
              'twisting_vines': 'stone', 'big_dripleaf': 'clay', 'small_dripleaf': 'clay', 'rooted_dirt': 'air', 'mangrove_leaves': 'air',
              'glow_lichen[down=true]': 'stone', 'pale_moss_carpet': 'stone', 'shelf_mushroom': 'stone'}

    def spots(self):
        return [(x, y, z) for y in range(0, 60, 12) for x in range(-7, 7, 3) for z in range(-8, 8, 2)]

    def cases(self):
        out = {}
        for plant, soil in self.plants.items():
            out[plant] = [line for x, y, z in self.spots() for line in (
                f'setblock {{x{x + 1:+d}}} {Y + y - 1} {{z{z:+d}}} {soil}', f'setblock {{x{x + 1:+d}}} {Y + y} {{z{z:+d}}} {plant}',
                f'setblock {{x{x + 1:+d}}} {Y + y + 3} {{z{z:+d}}} stone',
                *([f'setblock {{x{x + 1:+d}}} {Y + y + 1} {{z{z:+d}}} {plant}[half=upper]'] if plant in ('sunflower', 'small_dripleaf') else []),
                *([f'setblock {{x{x + 1:+d}}} {Y + y} {{z{z + 1:+d}}} stone'] if plant == 'shelf_mushroom' else []),
                f'setblock {{x{x:+d}}} {Y + y} {{z{z:+d}}} dispenser[facing=east]{{Items:[{{Slot:0b,id:"bone_meal",count:1}}]}}',
                f'setblock {{x{x:+d}}} {Y + y + 1} {{z{z:+d}}} redstone_block')]
        return out

    def read(self, server, case, spot):
        cells, tiles, _ = stand.Blocks('', 0, 0).parse(server.chunks[spot])
        x0, z0 = spot[0] * 16 + 8, spot[1] * 16 + 8
        return [{**{n: cells.get((x0 + x + 1, Y + y + dy, z0 + z), '') for n, dy in (('растение', 0), ('выше', 1), ('ещё выше', 2), ('ниже', -1))},
                 'мука': str(len((tiles.get((x0 + x, Y + y, z0 + z)) or {}).get('Items', [])))} for x, y, z in self.spots()]


class Fields(Group):
    """Мука там, где рост расходится: по этажу на повтор, сверяется счёт блоков."""
    name = 'fields'
    ticks = 6
    step = 8
    # что под мукой: (чем залит этаж, чем накрыт)
    lands = {'grass_block': ('grass_block', 'air'), 'moss_block': ('stone', 'air'), 'pale_moss_block': ('stone', 'air'), 'crimson_nylium': ('crimson_nylium', 'air'),
             'warped_nylium': ('warped_nylium', 'air'), 'water': ('stone', 'water'), 'sea_pickle[waterlogged=true]': ('tube_coral_block', 'water'),
             'seagrass': ('stone', 'water')}

    def floors(self):
        return range(0, 336, self.step)

    def cases(self):
        out = {}
        for plant, (land, over) in self.lands.items():
            lines = []
            wet = over == 'water'
            for y in self.floors():
                y += Y
                if wet:
                    lines += [f'fill {{x-8}} {y - 1} {{z-8}} {{x+7}} {y + 2} {{z+7}} glass', f'fill {{x-7}} {y} {{z-7}} {{x+6}} {y + 1} {{z+6}} water']
                lines += [f'fill {{x-7}} {y - wet} {{z-7}} {{x+6}} {y - wet} {{z+6}} {land}', f'setblock {{x}} {y} {{z}} {plant}',
                          f'setblock {{x-1}} {y} {{z}} dispenser[facing=east]{{Items:[{{Slot:0b,id:"bone_meal",count:1}}]}}',
                          f'setblock {{x-1}} {y + 1} {{z}} redstone_block']
            out[plant] = lines
        return out

    def read(self, server, case, spot):
        cells = stand.Blocks('', 0, 0).parse(server.chunks[spot])[0]
        floors = [Counter() for _ in self.floors()]
        for (_, y, _), block in cells.items():
            i = (y - Y + 1) // self.step
            if y >= Y - 1 and i < len(floors):
                floors[i][block] += 1
        kinds = sorted({b for f in floors for b in f})
        return [{b: float(f[b]) for b in kinds} for f in floors]


GROUPS = [Mobs, Loot, Kills, Digs, Trades, Deaths, Drops, Shots, Slots, Growth, Night, Frost, Meal, Fields]


# --- Прогон ------------------------------------------------------------------

def write_pack(work, functions):
    pack = work / 'world/datapacks/random'
    folder = pack / 'data/r/function'
    folder.mkdir(parents=True, exist_ok=True)
    (pack / 'pack.mcmeta').write_text(json.dumps(
        {'pack': {'description': 'random', 'pack_format': 121, 'min_format': 121, 'max_format': 121}}))
    for name, lines in functions.items():
        (folder / f'{name}.mcfunction').write_text('\n'.join(lines) + '\n', encoding='utf8')


class Raw(Regions):
    def parse(self, nbt):
        return nbt


def start(work, args):
    exe = work / 'ours' / args.exe.name
    shutil.copy2(args.exe, exe)
    (work / 'vanilla/eula.txt').write_text('eula=true\n')
    return [Server('ваниль', [args.java, '-XX:ActiveProcessorCount=2', '-Xmx2G', f'-Djdk.net.unixdomain.tmpdir={work}',
                              '-jar', str(args.jar.resolve()), 'nogui'], work / 'vanilla'),
            Server('chunkwake', [str(exe), 'run', '--dir', str(work / 'ours')], work / 'ours',
                   'metrics-port={metrics}\n' + f'generated-dir={args.generated.resolve().as_posix()}\n')]


def session(work, group, args):
    cases = {k: v for k, v in group.cases().items() if not args.only or any(o in f'{group.name}/{k}' for o in args.only)}
    if not cases:
        return []
    spots = {k: (i % SIDE, i // SIDE) for i, k in enumerate(cases)}
    functions = {f'c{i}': [re.sub(r'\{([xz])([+-]\d+)?\}', lambda m: str(spots[k]['xz'.index(m[1])] * 16 + 8 + int(m[2] or 0)), c) for c in lines]
                 for i, (k, lines) in enumerate(cases.items())}
    for name in ('vanilla', 'ours'):
        shutil.rmtree(work / name / 'world', ignore_errors=True)
        write_pack(work / name, functions)
    servers = []
    pool = ThreadPoolExecutor(2)

    def play(server):
        server.connect()
        rows = max(z for _, z in spots.values()) + 1
        rules = ['random_tick_speed 0', 'spawn_mobs false', 'advance_time false', 'advance_weather false', 'max_command_sequence_length 1000000']
        for c in ['tick freeze', 'tick rate 1000', *(f'gamerule {r}' for r in rules), 'weather clear',
                  *group.setup, f'forceload add 0 0 {SIDE * 16 - 1} {rows * 16 - 1}']:
            reply = server.packet(c)
            if 'nknown' in reply or 'ncorrect' in reply:
                print(f'! {server.name}: {c} → {reply}')
        end = time.monotonic() + 90
        for spot in spots.values():
            while 'passed' not in server.packet(f'execute if loaded {spot[0] * 16} 0 {spot[1] * 16}'):
                if time.monotonic() > end:
                    raise RuntimeError(f'{server.name}: чанк {spot} не загрузился')
                time.sleep(0.02)
        for i, case in enumerate(cases):
            reply = server.packet(f'function r:c{i}')
            if 'nknown' in reply or 'rror' in reply:
                print(f'! {server.name}: {group.name}/{case}: {reply[:200]}')
        for _ in range(group.ticks):
            server.step()
        reply = server.packet('save-all flush')
        if 'aved the' not in reply:
            raise RuntimeError(f'{server.name}: мир не сохранён: {reply}')
        world = server.world()
        server.entities = {k: v.get('Entities', []) for k, v in Raw(world / 'entities', SIDE, rows).load().items()}
        server.chunks = Raw(world / 'region', SIDE, rows).load()
        return {case: group.read(server, case, spot) for case, spot in spots.items()}

    try:
        servers = start(work, args)
        vanilla, ours = pool.map(play, servers)
    finally:
        with ThreadPoolExecutor() as stop:
            list(stop.map(Server.stop, servers))
    return [(f'{group.name}/{case}', compare_samples(vanilla[case], ours[case], args.samples, group.loose)) for case in cases]


def main():
    sys.stdout.reconfigure(encoding='utf8')
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument('--accept-vanilla-eula', action='store_true', required=True)
    p.add_argument('--jar', type=Path, default=JAR)
    p.add_argument('--exe', type=Path, default=ROOT / 'target/debug/chunkwake.exe')
    p.add_argument('--java', default=stand.java_25())
    p.add_argument('--generated', type=Path, default=GENERATED)
    p.add_argument('--only', action='append', help='часть имени `группа/случай`; можно несколько раз')
    p.add_argument('--samples', type=int, default=400, help='повторов на случай')
    p.add_argument('--alpha', type=float, default=1e-6, help='порог вероятности совпадения')
    p.add_argument('--limit', type=int, default=8, help='строк отличий на случай')
    p.add_argument('--work', type=Path, help='каталог серверов; без него временный')
    args = p.parse_args()
    stand.load_defaults(args.generated / VERSION / 'reports/blocks.json')
    work = args.work or Path(tempfile.mkdtemp(prefix='cw-random-'))
    for name in ('vanilla', 'ours'):
        (work / name).mkdir(parents=True, exist_ok=True)
    began = time.monotonic()
    bad = known = total = tests = 0
    try:
        for kind in GROUPS:
            if args.only and not any(kind.name in o or o in kind.name + '/' for o in args.only):
                continue
            for name, rows in session(work, kind(args), args):
                total += 1
                tests += len(rows)
                wrong = [r for r in rows if r[1] < args.alpha]
                fresh = [r for r in wrong if not any(re.search(k, f'{name} {r[0]}') for k in KNOWN)]
                known += len(wrong) - len(fresh)
                bad += bool(fresh)
                if fresh:
                    print(f'ОТЛИЧИЕ   {name}')
                    for path, chance, a, b in sorted(fresh, key=lambda r: r[1])[:args.limit]:
                        print(f'    {path} (p={chance:.0e}): ваниль {a} | наше {b}')
                    if len(fresh) > args.limit:
                        print(f'    … ещё {len(fresh) - args.limit}')
    finally:
        if not args.work:
            shutil.rmtree(work, ignore_errors=True)
    print(f'случаев {total}, проверок {tests}: расходится {bad}, известных отличий {known}, время {time.monotonic() - began:.0f} с')
    sys.exit(1 if bad else 0)


if __name__ == '__main__':
    main()
