"""Одни и те же команды — бот на server.jar и на Chunkwake, пакеты сравниваются.

Команды из `vanilla_packets/commands.txt` бот шлёт обоим серверам. Перед каждой
идёт метка, поэтому видно, какая команда вызвала какие пакеты. Обе записи
разбирает `PacketCheck.java` классами самой игры и печатает содержимое пакетов:
номера сущностей заменены видами, UUID и случайные числа убраны.

    py -3.10 scripts/vanilla_packets.py --accept-vanilla-eula [--only particle]
    py -3.10 scripts/vanilla_packets.py --accept-vanilla-eula --blocks [--part 1/3]

`--blocks` вместо команд трогает блоки руками: сцены из `blocks.txt` и по сцене
на каждое семейство блоков реестра.

Код возврата 1 — есть расхождения, которых нет в `vanilla_packets/known.json`.
"""

import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
import uuid
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import packet_check
from vanilla_stand import GENERATED, JAR, LOW_PRIORITY, ROOT, VERSION, Server, java_25

HERE = Path(__file__).with_name('vanilla_packets')
BOT = 'probe'
RULES = ['random_tick_speed 0', 'spawn_mobs false', 'advance_time false', 'advance_weather false']
# Неживое и то, что меняет мир сильнее, чем проверяет пакет.
SKIP_ENTITY = {'player', 'fishing_bobber', 'lightning_bolt', 'tnt', 'ender_dragon', 'wither', 'end_crystal'}


def snbt(v):
    if isinstance(v, bool):
        return 'true' if v else 'false'
    if isinstance(v, dict):
        return '{' + ','.join(f'{json.dumps(k)}:{snbt(x)}' for k, x in v.items()) + '}'
    if isinstance(v, list):
        return '[' + ','.join(map(snbt, v)) + ']'
    return json.dumps(v, ensure_ascii=False)


def commands(only, section=None):
    reports = GENERATED / VERSION / 'reports'
    best = {}
    for path in sorted((reports / 'minecraft/components/item').glob('*.json')):
        for key, value in json.loads(path.read_text('utf8')).get('components', {}).items():
            size = len(snbt(value))
            if size < 200 and size > len(snbt(best.get(key, ''))) or key not in best and size < 600:
                best[key] = value
    # `max_damage` требует `max_stack_size` 1, и наоборот не бывает.
    components = [f'item replace entity @s hotbar.0 with stick[{"max_stack_size=1," if k == "minecraft:max_damage" else ""}'
                  f'{k[10:]}={snbt(v)}]' for k, v in sorted(best.items())]
    registry = json.loads((reports / 'registries.json').read_text('utf8'))
    entities = []
    for kind in sorted(registry['minecraft:entity_type']['entries']):
        if kind[10:] not in SKIP_ENTITY:
            entities += [f'summon {kind[10:]} 2.5 -60 2.5 {{NoAI:1b,NoGravity:1b,Silent:1b}}', f'kill @e[type={kind[10:]}]']
    out, title = [], ''
    for line in (HERE / 'commands.txt').read_text('utf8').splitlines():
        line = line.strip()
        if line.startswith('# ---'):
            title = line
        elif line and not line.startswith('#') and (not section or section in title or line == 'gamemode creative' and not out):
            out += {'{C}': components, '{E}': entities}.get(line, [line])
    # Без фильтра порядок важен: команды готовят почву следующим.
    if not only:
        return out
    kept, last = [], False
    for c in out:
        # Пауза нужна той команде, за которой стоит.
        last = last if c.startswith('wait ') else c == 'gamemode creative' or any(o in c for o in only)
        if last:
            kept.append(c)
    return kept


CELLS = {'P': '4 -60 4', 'U': '4 -59 4', 'D': '4 -61 4', 'N': '4 -60 3', 'W': '3 -60 4'}
# Семейства различаются только видом: сцена нужна одному представителю.
COPIES = re.compile(r'^(white|orange|magenta|light_blue|yellow|lime|pink|gray|light_gray|cyan|purple|blue|brown|green|black)_'
                    r'(?!orchid)|^(spruce|birch|jungle|acacia|cherry|dark_oak|pale_oak|mangrove|bamboo|poplar|warped|crimson)_'
                    r'|^(waxed|exposed|weathered|oxidized|infested|potted|polished|chiseled|cracked|smooth|cut|mossy|stripped)_(?!bookshelf)'
                    r'|(?<!^oak)(?<!^cobblestone)(?<!^stone)_(stairs|slab|wall)$|_ore$|_bricks$|_tiles$|_coral|_froglight$|_tulip$')
USUAL = '.use {P};.use {P};setblock {W} redstone_block;setblock {W} air;' \
        'summon arrow 4.5 -57.5 4.5 {Motion:[0.0,-1.5,0.0]};wait 200;.walk 4.5 -60 3.2;.walk 4.5 -60 2.5;.dig {P};wait 100'


# Предметы, что различаются только материалом, рисунком или видом моба.
SAME_ITEM = re.compile(r'^(?!iron|leather)\w+_(axe|hoe|pickaxe|shovel|sword|spear|helmet|chestplate|leggings|boots|horse_armor|nautilus_armor)$'
                       r'|_(spawn_egg|pottery_sherd|armor_trim_smithing_template|banner_pattern)$|^music_disc_(?!cat$)'
                       r'|(_village|_pyramid|_ruins|_hut|_mansion|_monument|_city|_mineshaft|_chambers|_camp|_treasure)_map$')
# Не мобы, хотя их и можно вызвать; `player` и боссы — отдельно.
MOB_SKIP = {'ender_dragon', 'wither', 'warden', 'elder_guardian'}


# Установка: на землю, на стену, под потолок, в воду — и каждый раз с новым поворотом.
PLACE = '.use {D};wait 50;!fill 3 -60 3 5 -58 5 air;!setblock 4 -60 5 stone;!tp @s 4.5 -60 2.5 -30 40;.use 4 -60 5 2;wait 50;' \
        '!fill 3 -60 3 5 -58 5 air;!setblock {U} stone;!tp @s 4.5 -60 2.5 60 -40;.use {U} 0;wait 50;' \
        '!fill 3 -60 3 5 -58 5 air;!setblock {P} water;!tp @s 4.5 -60 2.5 170 0;.use {D};wait 50'


def read_scenes(name, usual):
    """Файл сцен: `@ заголовок` начинает сцену, `= имя` убирает её из общих."""
    skip, listed, now = set(), [], None
    for line in (HERE / name).read_text('utf8').splitlines():
        line = line.strip()
        if line.startswith('= '):
            skip.add(line[2:])
        elif line.startswith('@ '):
            now = []
            listed.append((line[2:], now))
        elif line and not line.startswith('#'):
            now += usual.split(';') if line == '*' else [line]
    return skip, listed


def block_scenes():
    skip, listed = read_scenes('blocks.txt', USUAL)
    listed = [(state, [f'setblock {{P}} {state}'] + lines) for state, lines in listed]
    registry = json.loads((GENERATED / VERSION / 'reports/registries.json').read_text('utf8'))
    for name in sorted(registry['minecraft:block']['entries']):
        if name[10:] not in skip and not COPIES.search(name[10:]):
            listed.append((name[10:], [f'setblock {{P}} {name[10:]}'] + USUAL.split(';')))
    return listed


def item_scenes():
    """Каждый предмет: в воздух, на землю, а съедобное — до конца."""
    skip, listed = read_scenes('items.txt', '')
    registry = json.loads((GENERATED / VERSION / 'reports/registries.json').read_text('utf8'))
    for name in sorted(registry['minecraft:item']['entries']):
        name = name[10:]
        if name in skip or COPIES.search(name) or SAME_ITEM.search(name):
            continue
        give = f'item replace entity @s hotbar.0 with {name}'
        parts = json.loads((GENERATED / VERSION / f'reports/minecraft/components/item/{name}.json').read_text('utf8'))
        eaten = parts.get('components', {}).get('minecraft:consumable')
        if eaten is not None:
            pause = int(eaten.get('consume_seconds', 1.6) * 1000) + 300
            listed.append((name, ['effect give @s hunger 1 255', 'wait 1300', give, '.item', f'wait {pause}']))
        elif 'minecraft:' + name in registry['minecraft:block']['entries']:
            listed.append((name, [give, *PLACE.split(';')]))
        else:
            listed.append((name, [give, '.item 0 40', 'wait 200', '.release', 'wait 200', '.use {D}', 'wait 200']))
    return listed


def mob_scenes():
    """Каждый моб: пустая рука, корм, ножницы, бирка, поводок, седло, меч."""
    skip, listed = read_scenes('mobs.txt', '')
    registry = json.loads((GENERATED / VERSION / 'reports/registries.json').read_text('utf8'))
    for egg in sorted(registry['minecraft:item']['entries']):
        name = egg[10:].removesuffix('_spawn_egg')
        if name == egg[10:] or name in skip | MOB_SKIP:
            continue
        tag = GENERATED / VERSION / f'data/minecraft/tags/item/{name}_food.json'
        food = next((v for v in json.loads(tag.read_text('utf8'))['values'] if v[0] != '#'), None) if tag.exists() else None
        lines = ['gamerule mob_drops false', f'summon {name} 4.5 -60 4.5 {{NoAI:1b,PersistenceRequired:1b}}', f'.touch {name}', '.close']
        for item in [food, 'shears', 'name_tag[custom_name="Боб"]', 'lead', 'saddle', 'bucket', 'water_bucket']:
            if item:
                lines += [f'item replace entity @s hotbar.0 with {item}', f'.touch {name}', '.close']
        lines += ['item replace entity @s hotbar.0 with iron_sword', 'wait 700', f'.hit {name}', 'wait 700', f'.hit {name}',
                  f'kill @e[type={name}]', 'wait 1200']
        listed.append((name, lines))
    return listed


def scenes(listed, only, part):
    """Сцены подряд: команды, номер сцены у каждой и заголовки."""
    # Уходит без добычи и опыта, а тело лежит ещё секунду.
    night = ['time set midnight'] if any(t == 'zombie' for t, _ in listed) else []
    quiet = ['gamerule mob_drops false', 'kill @e[type=!player]', 'gamerule mob_drops true']
    listed = [s for s in listed if not only or any(o in s[0] for o in only)]
    if part:
        i, n = map(int, part.split('/'))
        listed = listed[i - 1::n]
    out = ['gamemode survival', 'attribute @s max_health base set 1024', 'attribute @s block_break_speed base set 1024',
           'gamerule spawn_mobs false', 'gamerule natural_health_regeneration false'] + night
    owner = [0] * len(out)
    for i, (_, lines) in enumerate(listed, 1):
        alive = i > 1 and any(c.startswith('summon ') and 'arrow' not in c for c in listed[i - 2][1])
        clean = quiet + ['fill 1 -60 2 7 -50 7 air', 'fill 1 -61 1 7 -61 7 grass_block', '.close', '.slot 0',
                 'clear @s', 'effect clear @s', 'effect give @s instant_health 1 10', 'tp @s 4.5 -60 2.5 0 0']
        scene = ['!' + c for c in clean] + ['wait 1100' if alive else 'wait 100'] + lines
        for name, cell in CELLS.items():
            scene = [line.replace(f'{{{name}}}', cell) for line in scene]
        # Хвост сцены (упавшее, отложенное) — её же, а не следующей.
        scene.append('wait 100')
        out += scene
        owner += [i] * len(scene)
    return out, owner, [''] + [title for title, _ in listed]


def offline(name):
    h = bytearray(hashlib.md5(f'OfflinePlayer:{name}'.encode()).digest())
    h[6], h[8] = h[6] & 0x0F | 0x30, h[8] & 0x3F | 0x80
    return str(uuid.UUID(bytes=bytes(h)))


def record(server, script, gap, probe):
    """Бот шлёт команды, `CW_DUMP` пишет всё, что ответил сервер."""
    Server.connect(server)
    for rule in RULES:
        server.packet(f'gamerule {rule}')
    server.packet('time set noon')
    port = re.search(r'(?m)^server-port=(\d+)', (server.work / 'server.properties').read_text())[1]
    dump = server.work / 'packets.bin'
    env = {**os.environ, 'CW_DUMP': str(dump), 'CMD_FILE': str(script), 'GAP_MS': str(gap)}
    packets = GENERATED / VERSION / 'reports/packets.json'
    with (server.work / 'bot.log').open('wb') as log:
        done = subprocess.run([probe, f'127.0.0.1:{port}', packets, BOT, "tp @s 0.5 -60 0.5 0 0"],
                              env=env, stdout=log, stderr=subprocess.STDOUT, creationflags=LOW_PRIORITY, timeout=900)
    if done.returncode:
        print(f'{server.name}: бот завершился с кодом {done.returncode}, журнал {server.work / "bot.log"}')
        print((server.work / 'bot.log').read_text('utf8', 'replace')[-600:])


def segments(trace):
    """Метка → строки пакетов, отсортированные внутри команды."""
    out, now = {}, None
    for line in trace.read_text('utf8').splitlines():
        if m := re.search(r'@@(\d+)@@', line):
            now = out.setdefault(int(m[1]), [])
        elif now is not None:
            now.append(line)
    return out


def split(text):
    """Перечисление через запятую с учётом вложенных скобок и строк."""
    out, depth, start, quote = [], 0, 0, None
    for i, c in enumerate(text):
        if quote:
            quote = None if c == quote and text[i - 1] != '\\' else quote
        elif c == '"':
            quote = c
        elif c in '([{':
            depth += 1
        elif c in ')]}':
            depth -= 1
        elif c == ',' and depth == 0:
            out.append(text[start:i].strip())
            start = i + 1
    return out + [text[start:].strip()] if text.strip() else []


BLOCK = re.compile(r'block_update \S+\(pos=BlockPos\{x=(-?\d+), y=(-?\d+), z=(-?\d+)\}, blockState=(.*)\)$')
SECTION = re.compile(r'section_blocks_update \S+\(sectionPos=SectionPos\{x=(-?\d+), y=(-?\d+), z=(-?\d+)\}, '
                     r'positions=\[(.*?)\], states=\[(.*)\]\)$')
CONTENT = re.compile(r'container_set_content \S+\(containerId=(\d+), items=\[(.*)\], carriedItem=(.*)\)$')
SLOT = re.compile(r'container_set_slot \S+\(containerId=(-?\d+), slot=(\d+), itemStack=(.*)\)$')
OWN = re.compile(r'set_player_inventory \S+\(slot=(\d+), contents=(.*)\)$')
CURSOR = re.compile(r'set_cursor_item \S+\(contents=(.*)\)$')


def settle(side):
    """Блоки и слоты — только перемены: один сервер повторяет то, что клиент и
    так знает, другой нет, и на экране это одно и то же."""
    known, size = {}, {}

    def cell(window, slot):
        """Слоты игрока одни и те же в любом окне."""
        own = slot - size.get(window, 1 << 30)
        return ('слот', window, slot) if own < 0 else ('слот', 0, own + 9)

    for number in sorted(side):
        out = []

        def put(key, value):
            usual = 'пусто'
            if key[0] == 'блок':
                usual = 'Block{minecraft:grass_block}[snowy=false]' if key[2] == -61 else 'Block{minecraft:air}'
            if known.get(key, usual) != value:
                out.append(' '.join(map(str, key)) + f' = {value}')
            known[key] = value

        for line in side[number]:
            if m := BLOCK.match(line):
                put(('блок', *map(int, m.groups()[:3])), m[4])
            elif m := SECTION.match(line):
                base = [int(v) * 16 for v in m.groups()[:3]]
                for at, state in zip(m[4].split(', '), split(m[5])):
                    put(('блок', *(b + int(v) for b, v in zip(base, at.split('/')))), state)
            elif m := CONTENT.match(line):
                window, items = int(m[1]), split(m[2])
                if window:
                    size[window] = len(items) - 36
                for slot, item in enumerate(items):
                    put(cell(window, slot), item)
                put(('курсор',), m[3])
            elif m := SLOT.match(line):
                put(('курсор',) if m[1] == '-1' else cell(int(m[1]), int(m[2])), m[3])
            elif m := OWN.match(line):
                slot = int(m[1])
                put(('слот', 0, slot + 36 if slot < 9 else slot if slot < 36 else 44 - slot if slot < 40 else 45), m[2])
            elif m := CURSOR.match(line):
                put(('курсор',), m[1])
            else:
                if line.startswith('open_screen'):
                    known = {k: v for k, v in known.items() if k[0] != 'слот' or not k[1]}
                out.append(line)
        side[number] = out
    return side


def item_set(m):
    """Набор предметов: ваниль называет тег, мы перечисляем его состав."""
    return f"items[{', '.join(sorted(re.findall(r'=minecraft:([a-z0-9_]+)}', m[0])))}]"


def advancements(line):
    """Пакет достижений — по строке на запись: порядок в наборах у ванили случаен."""
    head, added, rest = re.match(r'(.*?)added=\[(.*)\], removed=\[(.*)$', line).groups()
    removed, progress = rest.split('], progress={', 1)
    added = [x.rstrip(', ') for x in added.split('PositionedAdvancement(')[1:]]
    removed = [x for x in removed.split(', ') if x]
    progress = re.findall(r'minecraft:[\w/]+:AdvancementProgress\{criteria=\{.*?\}\}(?=, requirements)', progress)
    progress = [x[:x.index('{')] + ' ' + ' '.join(sorted(re.findall(r'[^\s{]+=CriterionProgress\{\S+?\}', x)))
                for x in progress]
    return [f'update_advancements {what} {x}' for what, all in
            (('+', added), ('-', removed), ('=', progress)) for x in all] + ([head] if 'Reset=true' in head else [])


def speed(m):
    """Скорость брошенного с точностью до одной десятой."""
    return f"{m[1]}, movement≈{' '.join(str(round(float(v), 1) + 0.0) for v in m[2].split(','))}"


# Случайное или своё у каждого сервера: на поведение клиента не влияет.
NOISE = [
    # Детей узла ваниль держит в наборе по адресам в памяти: высота случайна.
    (r'(\)\), x=\d+), y=[\d.]+\)', r'\1)'),
    (r'(sound=minecraft:entity\.item\.pickup,.*, pitch=)[\d.]+', r'\1'),
    (r'(NamedSet\(TagKey\[[^\]]*\]\)|DirectSet)\[\[Reference\{ResourceKey\[minecraft:item /.*?\]\]', item_set),
    (r'[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}', 'uuid'),
    (r'UUID|uuid:\[I;[^\]]*\]', 'uuid'),
    (r'obtained=\d[^}]*', 'obtained=true'),
    (r'entityIds=\[[^\]]*\]', 'entityIds'),
    (r'(ClientboundAddEntityPacket\(id=(?:item|experience_orb),.*?), x=.*', r'\1'),
    # Голоса, крышки, двери и поршни звучат на случайной высоте: иногда она
    # короче трёх знаков, и правило ниже её не узнаёт.
    (r'(sound=minecraft:(?:entity\.[\w.]+\.(?:hurt|death|ambient|hit|splash|death_small|hurt_small)'
     r'|item\.crossbow\.(?:hit|loading_end)|item\.flintandsteel\.use'
     r'|block\.[\w.]*(?:chest|barrel|shulker_box|door|trapdoor|fence_gate|piston|amethyst_block|big_dripleaf)\.\w+)'
     r',.*, pitch=)[\d.]+\)', r'\1~)'),
    # Брошенное летит со случайным отклонением: важна сама скорость.
    (r'(type=entity\.minecraft\.(?:snowball|egg|ice_ball|ender_pearl|splash_potion|lingering_potion|experience_bottle'
     r'|wind_charge|fishing_bobber|firework_rocket|arrow|spectral_arrow|trident),.*), movement=\(([^)]*)\), .*', speed),
    # Новый моб смотрит в случайную сторону; всегда ноль — расхождение.
    (r'(add_entity .*[yY](?:Head)?Rot=)(?!0,)-?\d+(?=.*data=0\))', r'\1~'),
    (r'particles=\[\{.*\}\]', lambda m: ' '.join(sorted(re.findall(r'\{[^{}]*\}', m[0])))),
    (r'(level_particles .*type:"(?:happy_villager|pause_mob_growth|heart|angry_villager|splash|smoke|poof)".*?), x=.*?(?=, xDist)', r'\1'),
    (r'\b(sourceId|itemId|vehicle|experience_orb #8 int)=\d+', r'\1'),
    # Голова снаряда: клиент её не рисует.
    (r'(type=entity\.minecraft\.(?:spectral_)?arrow,.*, yHeadRot=)-?\d+', r'\1~'),
    # Случайная высота звука: три знака после запятой. Одинаковая каждый раз
    # высота на её месте — расхождение.
    (r'(ClientboundSoundPacket\((?!sound=minecraft:block\.note_block).*, pitch=)\d\.\d{3}\)', r'\1~)'),
    (r'(ClientboundSetEntityMotionPacket\(id=item,).*', r'\1'),
    (r'(ClientboundPlayerPositionPacket\()id=\d+, ', r'\1'),
    # `LivingEntity.getVoicePitch`: высота голоса случайна.
    (r'(sound=minecraft:entity\.[\w.]+\.(hurt|death),.*, pitch=)[\d.]+', r'\1'),
    # Хранитель отвечает крикуну из случайной точки в 10 блоках.
    (r'(sound=minecraft:entity\.warden\.nearby_\w+,.*?), x=[-\d.]+, y=[-\d.]+, z=[-\d.]+', r'\1'),
    (r'(?<=[\d.])[dfLbs](?=[,\]} ])', ''),
    (r'(\d)\.0(?=[,\]} )])', r'\1'),
]
DATA = re.compile(r'set_entity_data ClientboundSetEntityDataPacket\(id=(.*?), packedItems=\[(.*)\]\)$')
# Значение поля по умолчанию: ваниль его не шлёт, лишняя отправка безвредна.
EMPTY = re.compile(r'^#\d+ (byte=0|int=0|long=0|float=0|boolean=false|optional_\w+=-|item_stack=.*air.*|particles=\[\])$')


CHAT = re.compile(r'system_chat ClientboundSystemChatPacket\(content=(.*), overlay=(\w+)\)$')
STYLE = ('color', 'shadow_color', 'bold', 'italic', 'underlined', 'strikethrough', 'obfuscated',
         'click_event', 'hover_event', 'insertion', 'font')
TOKEN = re.compile(r'''\s*([{}\[\],:]|"(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*'|[^\s{}\[\],:"']+)''')


def component(text):
    """Компонент из записи SNBT, какой его печатает трассировка."""
    tokens, at = TOKEN.findall(text), 0

    def value():
        nonlocal at
        token = tokens[at]
        at += 1
        if token == '{':
            out = {}
            while tokens[at] != '}':
                key = tokens[at].strip('"\'')
                at += 1
                if tokens[at] == ':':
                    at += 1
                    out[key] = value()
                else:
                    out[key] = None
                at += tokens[at] == ','
            at += 1
            return out
        if token == '[':
            out = []
            while tokens[at] != ']':
                out.append(value())
                at += tokens[at] == ','
            at += 1
            return out
        return token[1:-1] if token[0] in '"\'' else token

    return value()


def flat(node, style):
    """Что видно на экране: куски текста с итоговым стилем, без вложенности."""
    if isinstance(node, list):
        return flat(node[0], style) + [x for n in node[1:] for x in flat(n, style)] if node else []
    if not isinstance(node, dict):
        return [(str(node), style)] if node != '' else []
    style = {**style, **{k: node[k] for k in STYLE if k in node}}
    own = {k: v for k, v in node.items() if k not in STYLE and k != 'extra'}
    if 'with' in own:
        own['with'] = [flat(arg, {}) for arg in own['with']]
    what = own['text'] if list(own) == ['text'] else json.dumps(own, ensure_ascii=False, sort_keys=True)
    return ([(what, style)] if what != '' else []) + [x for n in node.get('extra', []) for x in flat(n, style)]


def chat(content):
    """Строки сообщения. Ваниль шлёт ошибку и её место двумя сообщениями, Paper
    (`UnknownCommandEvent`) — одним через перевод строки: на экране то же."""
    lines = [[]]
    for what, style in flat(component(content), {}):
        # Перевод строки трассировка пишет как `\\n`.
        if what in ('\n', '\\n'):
            lines.append([])
        elif lines[-1] and lines[-1][-1][1] == style:
            lines[-1][-1] = (lines[-1][-1][0] + what, style)
        else:
            lines[-1].append((what, style))
    show = lambda style: json.dumps(style, ensure_ascii=False, sort_keys=True) if style else ''
    return [' '.join(what + show(style) for what, style in line) for line in lines]


def tidy(lines):
    """Строки команды без шума: одинаковые пакеты и поля сущности — один раз."""
    out, fields = set(), {}
    for line in lines:
        # Голос моба звучит в случайный тик.
        if line.startswith('award_stats') or re.match(r'sound .*sound=minecraft:entity\.\w+\.ambient', line):
            continue
        for pattern, to in NOISE:
            line = re.sub(pattern, to, line)
        if line.startswith('update_advancements '):
            out.update(advancements(line))
            continue
        if m := CHAT.match(line):
            out.update(f'system_chat {part} overlay={m[2]}' for part in chat(m[1]))
            continue
        if m := DATA.match(line):
            for field in re.split(r', (?=#\d+ )', m[2]):
                key = (m[1], field.split(' ')[0])
                fields.setdefault(key, []).append(field)
            continue
        out.add(line)
    for (entity, _), values in fields.items():
        if not EMPTY.match(values[-1]):
            out.add(f'set_entity_data {entity} {values[-1]}')
    return sorted(out)


def explained(known, command, side, line):
    """Есть ли в `known.json` причина; ключ — выражение для `команда | сторона пакет`."""
    return any(re.search(pattern, f'{command} | {side} {line}') for pattern in known)


# Эти пакеты уходят в конце тика: у подвисшего сервера — под чужой командой.
TICKED = ('update_advancements', 'recipe_book_add', 'remove_entities', 'section_blocks_update', 'update_attributes')


def late(rows, reach=20):
    """Снимает пары: одна и та же строка у двух серверов под соседними командами."""
    for i, (_, mine, _) in enumerate(rows):
        for line in [x for x in mine if x.startswith(TICKED)]:
            for _, _, other in sorted(rows[max(0, i - reach):i + reach], key=lambda r: abs(rows.index(r) - i)):
                if line in other:
                    mine.remove(line)
                    other.remove(line)
                    break


def moved(rows, owner):
    """Снимает одинаковые строки внутри сцены: пакет пришёл тиком позже и попал
    под следующее действие."""
    for i, (_, mine, _) in enumerate(rows):
        for line in list(mine):
            near = [j for j in range(max(0, i - 6), min(len(rows), i + 7)) if owner[j] == owner[i]]
            for j in sorted(near, key=lambda j: abs(j - i)):
                if line in rows[j][2]:
                    mine.remove(line)
                    rows[j][2].remove(line)
                    break


def compare(script, vanilla, ours, known, owner=None, titles=None):
    rows, scene = [], []
    for i, command in enumerate(script):
        if command.startswith('wait '):
            continue
        # Пауза принадлежит команде перед ней: ответ мог прийти и в следующий тик.
        end = i + 1
        while end < len(script) and script[end].startswith('wait '):
            end += 1
        a, b = (tidy([x for j in range(i, end) for x in side.get(j, [])]) for side in (vanilla, ours))
        new = [('ваниль', x) for x in a if x not in b], [('наше', x) for x in b if x not in a]
        rows.append((command, *([x for side, x in lines if not explained(known, command, side, x)] for lines in new)))
        scene.append(owner[i] if owner else 0)
    if owner:
        moved(rows, scene)
    late(rows)
    bad, shown = 0, 0
    for at, (command, a, b) in enumerate(rows):
        # Уборка перед сценой отвечает по остаткам прошлой.
        if not a and not b or owner and command.startswith('!'):
            continue
        bad += 1
        if scene[at] != shown:
            shown = scene[at]
            print(f'\n@ {titles[shown]}')
        print(f'/{command}')
        for sign, lines in (('ваниль', a), ('наше  ', b)):
            for line in lines[:6]:
                print(f'    {sign} {line[:700]}')
            if len(lines) > 6:
                print(f'    {sign} … ещё {len(lines) - 6}')
    return bad


def play(work, script, a):
    """Поднять оба сервера и записать ответы на команды."""
    servers = []
    try:
        lines = []
        for i, command in enumerate(script):
            lines += [f'!tellraw @s "@@{i}@@"', command]
        lines += [f'tellraw @s "@@{len(script)}@@"', 'wait 500']
        for name in ('vanilla', 'ours'):
            shutil.rmtree(work / name / 'world', ignore_errors=True)
            (work / name).mkdir(parents=True, exist_ok=True)
            (work / name / 'ops.json').write_text(json.dumps(
                [{'uuid': offline(BOT), 'name': BOT, 'level': 4, 'bypassesPlayerLimit': True}]))
        file = work / 'commands.txt'
        file.write_text('\n'.join(lines), encoding='utf8')
        (work / 'vanilla/eula.txt').write_text('eula=true\n')
        exe = work / 'ours' / a.exe.name
        shutil.copy2(a.exe, exe)
        probe = work / a.probe.name
        shutil.copy2(a.probe, probe)
        servers.append(Server('ваниль', [a.java, '-XX:ActiveProcessorCount=2', '-Xmx1G',
                                         f'-Djdk.net.unixdomain.tmpdir={work}', '-jar', str(a.jar.resolve()), 'nogui'],
                              work / 'vanilla'))
        servers.append(Server('chunkwake', [str(exe), 'run', '--dir', str(work / 'ours')], work / 'ours',
                              'metrics-port={metrics}\n' + f'generated-dir={GENERATED.resolve().as_posix()}\n'))
        with ThreadPoolExecutor() as pool:
            list(pool.map(lambda s: record(s, file, a.gap, probe), servers))
    finally:
        with ThreadPoolExecutor() as pool:
            list(pool.map(Server.stop, servers))


def main():
    sys.stdout.reconfigure(encoding='utf8')
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument('--accept-vanilla-eula', action='store_true', required=True)
    p.add_argument('--jar', type=Path, default=JAR)
    p.add_argument('--exe', type=Path, default=ROOT / 'target/debug/chunkwake.exe')
    p.add_argument('--probe', type=Path, default=ROOT / 'target/debug/examples/opcmd_probe.exe')
    p.add_argument('--java', default=java_25())
    p.add_argument('--only', action='append', help='часть команды; можно несколько раз')
    p.add_argument('--section', help='только раздел `# ---` с этими словами в заголовке')
    p.add_argument('--blocks', action='store_true', help='сцены с блоками вместо команд')
    p.add_argument('--items', action='store_true', help='сцены с предметами в руке')
    p.add_argument('--mobs', action='store_true', help='сцены с мобами и транспортом')
    p.add_argument('--part', help='доля сцен: 1/3, 2/3…')
    p.add_argument('--gap', type=int, default=100, help='мс после команды')
    p.add_argument('--again', action='store_true', help='только сравнить записи, оставшиеся в --work')
    p.add_argument('--work', type=Path, help='каталог серверов; без него временный')
    a = p.parse_args()
    listed = (a.blocks and block_scenes() or []) + (a.items and item_scenes() or []) + (a.mobs and mob_scenes() or [])
    script, owner, titles = scenes(listed, a.only, a.part) if listed else (commands(a.only, a.section), None, None)
    work = a.work or Path(tempfile.mkdtemp(prefix='cw-packets-'))
    started = time.monotonic()
    dumps = [work / name / 'packets.bin' for name in ('vanilla', 'ours')]
    if not a.again:
        play(work, script, a)
    code = packet_check.run(a.jar, dumps, coverage=True, trace=True)
    vanilla, ours = (settle(segments(d.with_suffix('.trace'))) for d in dumps)
    known = json.loads((HERE / 'known.json').read_text('utf8')) if (HERE / 'known.json').exists() else {}
    bad = compare(script, vanilla, ours, known, owner, titles)
    print(f'команд {len(script)}: отличается {bad}, известно {len(known)}; время {time.monotonic() - started:.0f} с')
    if not a.work:
        shutil.rmtree(work, ignore_errors=True)
    sys.exit(1 if bad or code else 0)


if __name__ == '__main__':
    main()
