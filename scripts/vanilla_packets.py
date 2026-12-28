"""Одни и те же команды — бот на server.jar и на Chunkwake, пакеты сравниваются.

Команды из `vanilla_packets/commands.txt` бот шлёт обоим серверам. Перед каждой
идёт метка, поэтому видно, какая команда вызвала какие пакеты. Обе записи
разбирает `PacketCheck.java` классами самой игры и печатает содержимое пакетов:
номера сущностей заменены видами, UUID и случайные числа убраны.

    py -3.10 scripts/vanilla_packets.py --accept-vanilla-eula [--only particle]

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
    (r'(ClientboundAddEntityPacket\(id=(?:item|experience_orb),.*?), movement=.*', r'\1'),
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


def compare(script, vanilla, ours, known):
    rows = []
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
    late(rows)
    bad = 0
    for command, a, b in rows:
        if not a and not b:
            continue
        bad += 1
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
    p.add_argument('--gap', type=int, default=100, help='мс после команды')
    p.add_argument('--again', action='store_true', help='только сравнить записи, оставшиеся в --work')
    p.add_argument('--work', type=Path, help='каталог серверов; без него временный')
    a = p.parse_args()
    script = commands(a.only, a.section)
    work = a.work or Path(tempfile.mkdtemp(prefix='cw-packets-'))
    started = time.monotonic()
    dumps = [work / name / 'packets.bin' for name in ('vanilla', 'ours')]
    if not a.again:
        play(work, script, a)
    code = packet_check.run(a.jar, dumps, coverage=True, trace=True)
    vanilla, ours = (segments(d.with_suffix('.trace')) for d in dumps)
    known = json.loads((HERE / 'known.json').read_text('utf8')) if (HERE / 'known.json').exists() else {}
    bad = compare(script, vanilla, ours, known)
    print(f'команд {len(script)}: отличается {bad}, известно {len(known)}; время {time.monotonic() - started:.0f} с')
    if not a.work:
        shutil.rmtree(work, ignore_errors=True)
    sys.exit(1 if bad or code else 0)


if __name__ == '__main__':
    main()
