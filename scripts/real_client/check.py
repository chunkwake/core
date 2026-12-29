"""Два настоящих клиента Minecraft на сервере: видят ли игроки то, что должны.

Каждая проверка — одна жалоба игроков: друга не видно, F3 роняет игру, руки
пусты, мобы в стенах, телепорт возвращает, лодка выбрасывает. Сначала один раз
подготовьте клиент (prepare.py), затем:

    py -3.10 scripts/real_client/check.py --work E:/tmp/rc
    py -3.10 scripts/real_client/check.py --work E:/tmp/rc --only boat
    py -3.10 scripts/real_client/check.py --work E:/tmp/rc --vanilla --accept-vanilla-eula

Ванильный сервер проходит те же проверки, это мера самих проверок. Сервер и
клиенты живут в рабочей папке и закрываются в конце. Код возврата 1 — провал.
"""
import argparse
import json
import os
import re
import shutil
import socket
import subprocess
import sys
import time
import traceback
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from vanilla_packets import offline  # noqa: E402
from vanilla_stand import GENERATED, JAR, LOW_PRIORITY, ROOT, VERSION, Server, java_25  # noqa: E402

OPTIONS = '''maxFps:20
renderDistance:4
simulationDistance:5
pauseOnLostFocus:false
onboardAccessibility:false
skipMultiplayerWarning:true
joinedFirstServer:true
tutorialStep:none
soundCategory_master:0.0
narrator:0
fullscreen:false
enableVsync:false
'''
wait = time.sleep


def fields(line):
    """`ключ=значение …` из ответа агента; координаты — числами."""
    out = dict(part.split('=', 1) for part in line.split(' ') if '=' in part)
    for key in ('pos', 'rot', 'box', 'base'):
        if key in out:
            out[key] = [float(v) for v in out[key].split(',')]
    return out


def far(a, b):
    return sum((x - y) ** 2 for x, y in zip(a, b)) ** .5


def free_port():
    with socket.socket() as probe:
        probe.bind(('127.0.0.1', 0))
        return probe.getsockname()[1]


class Client:
    """Один клиент: вызов `client('keys up')` выполняет команду агента."""

    def __init__(self, work, part, name, port):
        self.name, self.control, self.socket = name, free_port(), None
        home = work / 'run' / part / name
        home.mkdir(parents=True, exist_ok=True)
        (home / 'options.txt').write_text(OPTIONS)
        about = json.loads((work / 'client.json').read_text('utf8'))
        self.log = home / 'out.log'
        self.process = subprocess.Popen(
            [java_25(), f'-javaagent:{work / "drive.jar"}={self.control}', '-Xmx1100m', '-XX:+UseSerialGC',
             '-XX:ActiveProcessorCount=2', '--enable-native-access=ALL-UNNAMED', f'-Djdk.net.unixdomain.tmpdir={work}',
             '-cp', about['classpath'], 'net.minecraft.client.main.Main', '--username', name, '--version', VERSION,
             '--gameDir', str(home), '--assetsDir', str(work / 'mc/assets'), '--assetIndex', about['assets'],
             '--uuid', offline(name).replace('-', ''), '--accessToken', '0', '--versionType', 'release',
             '--width', '320', '--height', '240', '--quickPlayMultiplayer', f'127.0.0.1:{port}'],
            cwd=home, stdout=open(self.log, 'wb'), stderr=subprocess.STDOUT, creationflags=LOW_PRIORITY)

    def __call__(self, line):
        if self.socket is None:
            self.socket = socket.create_connection(('127.0.0.1', self.control), timeout=30)
            self.file = self.socket.makefile('rw', encoding='utf8', newline='\n')
        self.file.write(line + '\n')
        self.file.flush()
        return self.file.readline().rstrip()

    def ready(self, limit=90):
        end, last = time.time() + limit, ''
        while time.time() < end and self.process.poll() is None:
            try:
                last = self('ready')
                if last == 'yes':
                    return
            except OSError:
                self.socket = None
            wait(.3)
        raise RuntimeError(f'{self.name} не вошёл: {last} {self.log.read_text("utf8", "replace")[-1500:]}')

    def me(self):
        return fields(self('me'))

    def all(self, kind=''):
        return [fields(part) for part in self('list ' + kind).split(' | ') if part.strip()]

    def see(self, name):
        return next((e for e in self.all('player') if e.get('name') == name), None)

    def hold(self, keys, seconds):
        self('keys ' + keys)
        wait(seconds)
        self('keys ')

    def stop(self):
        try:
            self('quit')
            self.process.wait(8)
        except Exception:
            self.process.kill()


def start(work, part, vanilla, exe):
    home = work / 'srv' / f"{part}-{'vanilla' if vanilla else 'ours'}"
    shutil.rmtree(home, ignore_errors=True)
    home.mkdir(parents=True)
    (home / 'ops.json').write_text(json.dumps(
        [{'uuid': offline(n), 'name': n, 'level': 4, 'bypassesPlayerLimit': True} for n in ('Ada', 'Bob')]))
    settings = 'view-distance=5\nsimulation-distance=5\n'
    if vanilla:
        (home / 'eula.txt').write_text('eula=true\n')
        command = [java_25(), '-XX:ActiveProcessorCount=2', '-Xmx1G', f'-Djdk.net.unixdomain.tmpdir={home}', '-jar', str(JAR.resolve()), 'nogui']
    else:
        shutil.copy2(exe, home / 'cw.exe')
        os.environ['CHUNKWAKE_JAVA'] = java_25()
        os.environ['CHUNKWAKE_PLUGIN_API'] = str(ROOT / 'java/dist')
        command = [str(home / 'cw.exe'), 'run', '--dir', str(home)]
        settings += 'metrics-port={metrics}\n' + f'generated-dir={GENERATED.resolve().as_posix()}\n'
    server = Server('vanilla' if vanilla else 'ours', command, home, settings)
    server.port = int(re.search(r'server-port=(\d+)', (home / 'server.properties').read_text())[1])
    server.connect()
    return server


class Run:
    def __init__(self, server, ada, bob):
        self.server, self.ada, self.bob, self.failed = server, ada, bob, []

    def do(self, *lines):
        return [self.server.packet(line) for line in lines][-1]

    def check(self, ok, text, seen=''):
        print(('  ok    ' if ok else '  СБОЙ  ') + text + (f': {seen}' if seen != '' and not ok else ''), flush=True)
        if not ok:
            self.failed.append(text)

    def where(self, target):
        """Место сущности на сервере."""
        return [float(v) for v in re.findall(r'(-?[\d.]+(?:E-?\d+)?)d', self.do(f'data get entity {target} Pos'))]

    def pool(self, top=-60):
        self.do(f'fill 0 -62 0 15 {top} 40 stone', f'fill 1 -61 1 14 {top} 39 water')

    def dry(self):
        self.do('kill @e[type=!player]', 'fill 0 -62 0 15 -52 40 air', 'fill 0 -62 0 15 -61 40 stone')

    def nether(self):
        self.do('execute in the_nether run forceload add -4 -4 4 4')
        wait(2)
        self.do('execute in the_nether run fill -3 100 -3 3 100 3 stone', 'execute in the_nether run fill -3 101 -3 3 104 3 air')


def players(t):
    """Игроки видят друг друга, вещи в руках и верное место."""
    a, b = t.ada, t.bob
    t.do('tp Ada 0.5 -60 0.5', 'tp Bob 4.5 -60 0.5')
    wait(1.5)
    t.check(a.see('Bob') and b.see('Ada'), 'игроки видят друг друга')
    a('f3 on')
    wait(1)
    t.check(a('ready') == 'yes', 'F3 не роняет игру')
    a('f3 off')
    a('slot 0')
    t.do('item replace entity Ada hotbar.0 with diamond_sword', 'item replace entity Ada weapon.offhand with shield', 'item replace entity Ada armor.head with iron_helmet')
    wait(1)
    held = b.see('Ada') or {}
    held = [held.get(k, '').rsplit(':', 1)[-1] for k in ('main', 'off', 'head')]
    t.check(held == ['diamond_sword', 'shield', 'iron_helmet'], 'друг видит меч, щит и шлем', held)
    a('keys use')
    wait(1)
    t.check((b.see('Ada') or {}).get('using') == 'true', 'друг видит поднятый щит')
    a('keys ')
    for yaw in (0, 90, 180, 270, 45, 225):
        a(f'look {yaw} 10')
        a('keys up,sprint' if yaw % 90 else 'keys up,jump')
        wait(.8)
    a('keys ')
    wait(1.2)
    me, seen = a.me(), b.see('Ada')
    t.check(seen and far(me['pos'], seen['pos']) < .1, 'после прогулки друг видит игрока на его месте', (me['pos'], seen and seen['pos']))


def teleports(t):
    """После /tp игрок идёт дальше, а не возвращается; миры меняются."""
    a, b = t.ada, t.bob
    a('jumps')
    t.do('tp Ada 60.5 -60 60.5 0 0')
    wait(1)
    a.hold('up', 2)
    jumps, me = a('jumps'), a.me()
    t.check(jumps.split()[:1] == ['1'] and me['pos'][2] > 65, 'после /tp игрока не возвращает', (jumps, me['pos']))
    t.nether()
    t.do('execute in the_nether run summon pig 1.5 101 1.5 {NoAI:1b}')
    for by, go in (('консоль', lambda: t.do('tp Ada @e[type=pig,limit=1]')), ('сам игрок', lambda: a('cmd tp @s @e[type=pig,limit=1]'))):
        go()
        wait(3)
        me = a.me()
        t.check(me.get('dim') == 'minecraft:the_nether' and abs(me['pos'][1] - 101) < .1, f'телепорт к мобу в другом мире ({by})', (me.get('dim'), me.get('pos')))
        t.do('execute as Ada at @s run tp @s Bob')
        wait(3)
        t.check(a.me().get('dim') == 'minecraft:overworld' and a.see('Bob') and b.see('Ada'), f'и обратно к другу ({by})', a.me().get('dim'))
    t.do('execute in the_nether run kill @e[type=pig]')


def boat(t):
    """В лодку можно сесть, плыть вдвоём, выйти и телепортироваться."""
    a, b = t.ada, t.bob
    t.dry()
    t.pool()
    t.do('summon oak_boat 7.5 -59 3.5', 'tp Bob 7.5 -58 4.5', 'tp Ada 7.5 -58 2.5 0 0')
    wait(1)
    a('interact oak_boat')
    wait(.6)
    b('interact oak_boat')
    wait(.6)
    held = [a.me()['vehicle'][:8] == b.me()['vehicle'][:8] == 'oak_boat' for _ in range(20) if not wait(.08)]
    t.check(all(held), 'лодка держит обоих', held.count(False))
    z = a.me()['pos'][2]
    a.hold('up', 3)
    wait(1)
    t.check(a.me()['pos'][2] > z + 8, 'лодка плывёт', a.me()['pos'])
    apart = [round(far(c.me()['pos'], t.where(n)), 2) for c, n in ((a, 'Ada'), (b, 'Bob'))]
    t.check(max(apart) < 1, 'сервер знает, где оба седока', apart)
    a.hold('shift', .5)
    wait(.5)
    t.check(a.me()['vehicle'] == '-' and b.me()['vehicle'] != '-' and b.see('Ada')['vehicle'] == '-', 'выходит только тот, кто нажал')
    b.hold('shift', .4)
    for kind, extra in (('oak_boat', ''), ('minecart', ''), ('horse', '{Tame:1b,NoAI:1b,equipment:{saddle:{id:"minecraft:saddle"}}}')):
        t.do('kill @e[type=!player]', f'summon {kind} 24.5 -60 5.5 {extra}'.rstrip(), 'tp Ada 24.5 -60 3.5 0 20')
        wait(.8)
        a('interact ' + kind)
        wait(1)
        t.check(a.me()['vehicle'].startswith(kind), f'{kind}: игрок сидит', a.me()['vehicle'])
        t.do('tp Ada 60.5 -60 60.5')
        wait(1)
        me = a.me()
        t.check(me['vehicle'] == '-' and far(me['pos'], [60.5, -60, 60.5]) < 1, f'{kind}: /tp высаживает', (me['vehicle'], me['pos']))


def swim(t):
    """Плавание: поза, ход и подъём."""
    a = t.ada
    t.dry()
    t.do('fill 0 -62 0 15 -52 40 stone', 'fill 1 -61 1 14 -53 39 water', 'tp Ada 7.5 -57 3.5 0 0')
    wait(.6)
    z = a.me()['pos'][2]
    a('jumps')
    a('keys up,sprint')
    wait(2.5)
    me, seen = a.me(), t.bob.see('Ada') or {}
    a('keys ')
    t.check(me['pose'] == seen.get('pose') == 'SWIMMING', 'игрок плывёт, друг это видит', (me['pose'], seen.get('pose')))
    t.check(me['pos'][2] > z + 5, 'в воде есть ход', me['pos'][2] - z)
    y = me['pos'][1]
    a.hold('jump', 1.2)
    up, jumps = a.me()['pos'][1] - y, a('jumps')
    t.check(up > .8 and jumps.split()[:1] == ['0'], 'всплывает без рывков', (up, jumps))


def away(t):
    """Чанк выгружен и прочитан снова: пассажиры на местах, часы из наблюдателей идут."""
    t.dry()
    t.do('tp Ada 8 -60 8', 'tp Bob 8 -60 10')
    wait(1)
    t.do('fill 0 -61 0 31 -61 31 stone', 'fill 0 -60 0 31 -57 31 air',
         'summon oak_boat 15.9 -60 4 {Passengers:[{id:"minecraft:sheep",Tags:["rider","boat"]}]}',
         'summon minecart 9 -60 4 {Passengers:[{id:"minecraft:sheep",Tags:["rider","cart"]}]}',
         'setblock 4 -60 12 observer[facing=east]', 'setblock 5 -60 12 observer[facing=west]')

    def passed(test):
        return 'passed' in t.server.packet(f'execute {test}').lower()

    for turn in range(2):
        t.do('tp Ada 5000 -60 5000', 'tp Bob 5000 -60 5002')
        wait(9)
        t.do('tp Ada 8 -60 8', 'tp Bob 8 -60 10')
        wait(2)
        for ride in ('boat', 'cart'):
            t.check(passed(f'as @e[tag={ride}] on vehicle if entity @s'), f'овца едет дальше: {ride}', turn)
        ticks = [passed('if block 4 -60 12 observer[powered=true]') for _ in range(20) if not wait(.03)]
        t.check(any(ticks) and not all(ticks), 'часы идут', ticks)


def steps(t):
    """Сервер не возвращает честного игрока с неровных блоков."""
    a = t.ada
    t.dry()
    t.do('fill 0 -60 0 40 -52 8 air', 'fill 0 -61 0 40 -61 8 stone')
    for i, block in enumerate((
            'stone_slab', 'oak_stairs[facing=south]', 'snow[layers=5]', 'dirt_path', 'white_carpet', 'farmland', 'soul_sand', 'honey_block', 'slime_block',
            'oak_trapdoor[half=bottom]', 'chest', 'end_portal_frame', 'repeater', 'lectern', 'cobweb', 'ladder[facing=south]', 'powder_snow', 'sweet_berry_bush')):
        t.do(f'setblock {2 * i + 1} -60 4 {block}')
    a('jumps')
    for i in range(18):
        t.do(f'tp Ada {2 * i + 1.5} -60 1.5 0 10')
        wait(.35)
        a.hold('up,jump' if i % 2 else 'up', 1)
    log = t.server.log.read_text('utf8', 'replace')
    t.check('moved wrongly' not in log, 'ни одного возврата на полосе препятствий', log.count('moved wrongly'))


def mobs(t):
    """Мобы не заходят в стены, курица стоит на земле."""
    a, b = t.ada, t.bob
    t.dry()
    t.do('fill 30 -60 20 40 -58 30 stone hollow', 'fill 31 -58 21 39 -58 29 air', 'tp Ada 25.5 -60 25.5', 'summon chicken 24.5 -60 28.5',
         'effect give Bob resistance infinite 4 true', 'gamemode creative Ada')
    posts = ((33, 23), (36, 27), (38, 23))
    t.do(*(f'fill {x} -59 {z} {x} -57 {z} stone' for x, z in posts))
    for i in range(5):
        t.do(f'summon zombie {32 + i} -59 25.5 {{PersistenceRequired:1b}}', f'summon cow {32 + i}.5 -59 21.9')
    wait(1)
    ground = [e['ground'] for e in a.all('chicken')]
    t.check(ground == ['true'], 'курица стоит, а не летит', ground)
    solid = [(30, 20, 31, 31), (40, 20, 41, 31), (30, 20, 41, 21), (30, 30, 41, 31)] + [(x, z, x + 1, z + 1) for x, z in posts]
    deepest = 0
    for k in range(48):
        if k % 4 == 0:
            t.do(f'tp Bob {29 if k % 16 < 8 else 41}.5 -60 {21 + k % 9}.5')
        wait(.2)
        for kind, half in (('zombie', .3), ('cow', .45)):
            for e in a.all(kind):
                x, _, z = e['pos']
                deepest = max([deepest] + [min(x + half - q[0], q[2] - x + half, z + half - q[1], q[3] - z + half) for q in solid])
    t.check(deepest < .05, 'мобы не заходят в блоки', round(deepest, 3))
    t.do('gamemode survival Ada')


CHECKS = (players, teleports, boat, swim, away, steps, mobs)


def main():
    sys.stdout.reconfigure(encoding='utf8', line_buffering=True)
    args = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    args.add_argument('--work', type=Path, required=True)
    args.add_argument('--exe', type=Path, default=ROOT / 'target/debug/chunkwake.exe')
    args.add_argument('--only', choices=[c.__name__ for c in CHECKS], action='append')
    args.add_argument('--vanilla', action='store_true')
    args.add_argument('--accept-vanilla-eula', action='store_true')
    args = args.parse_args()
    if args.vanilla and not args.accept_vanilla_eula:
        sys.exit('ванильному серверу нужен --accept-vanilla-eula')
    work, clients = args.work.resolve(), []
    # Своя папка у каждого набора: половины проверок можно гонять одновременно.
    part = '-'.join(args.only or ['all'])
    server = start(work, part, args.vanilla, args.exe)
    try:
        for rule in ('spawn_mobs false', 'advance_time false', 'advance_weather false'):
            server.packet('gamerule ' + rule)
        clients = [Client(work, part, name, server.port) for name in ('Ada', 'Bob')]
        for client in clients:
            client.ready()
        run = Run(server, *clients)
        run.do('gamemode survival Ada', 'gamemode survival Bob')
        for check in CHECKS:
            if args.only and check.__name__ not in args.only:
                continue
            print(f'{check.__name__}: {check.__doc__}', flush=True)
            try:
                check(run)
            except Exception as error:
                traceback.print_exc()
                run.check(False, f'{check.__name__} прервана', error)
        print(f'сбоев: {len(run.failed)}')
        return bool(run.failed)
    finally:
        for client in clients:
            client.stop()
        server.stop()


if __name__ == '__main__':
    sys.exit(main())
