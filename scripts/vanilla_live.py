"""Capture three single ticks of vanilla mob AI on a disposable loopback server."""

import argparse
import hashlib
import json
import queue
import re
import subprocess
import tempfile
import threading
import time
import zipfile
from pathlib import Path

from vanilla_parity import VERSION, mob_cases


def parse_tick(text, tick, cases):
    # Each selector owns only the NBT responses before the next selector.
    parts = re.split(r'System chat: Test (passed\. Count: 1|failed)\s*$', text, flags=re.M)
    if len(parts) != 1 + 2 * len(cases) or 'has the following entity data:' in parts[0]:
        raise ValueError(f'incomplete live tick {tick}')
    observed = {}
    for case, exists, data in zip(cases, parts[1::2], parts[2::2], strict=True):
        name = case.split('/')[0].capitalize()
        count = 2 if name == 'Cow' else 1
        values = re.findall(rf'System chat: {name} has the following entity data: (-?\d+)\s*$', data, re.M)
        if exists == 'failed':
            if tick == 0 or 'has the following entity data:' in data or data.count('No entity was found') != count:
                raise ValueError(f'invalid removal for {case} at tick {tick}')
            value = 'removed'
        elif len(values) == count == data.count('has the following entity data:'):
            value = ','.join(values)
        else:
            raise ValueError(f'missing vanilla NBT for {case} at tick {tick}')
        observed[f'live/{case}/{tick}'] = value
    return observed


def capture(batch):
    inputs = []
    mob_cases(inputs)
    identities = []
    batch(['forceload add 0 0', 'tick freeze'])
    if 'The game is frozen' not in batch(['tick query']):
        raise ValueError('tick freeze failed')
    for _ in range(100):
        if 'Test passed' in batch(['execute if loaded 8 100 8']):
            break
    else:
        raise ValueError('test chunk not loaded')
    commands = ['fill 0 99 0 15 99 15 minecraft:stone']
    for index, row in enumerate(inputs):
        species, case, *args, duration = row.split()
        tag = f'cw{index}'
        if species == 'cow':
            age, locked, love = args
            nbt = f'Age:{age},AgeLocked:{locked}b,InLove:{love}'
            fields = ['Age', 'InLove']
        else:
            life, persistent = args
            nbt = f'Lifetime:{life},PersistenceRequired:{persistent}b'
            fields = ['Lifetime']
        selector = f'@e[type=minecraft:{species},tag={tag},limit=1]'
        commands.append(f'summon minecraft:{species} {2+index%4*3}.5 100 {2+index//4*7}.5 {{Tags:["{tag}"],{nbt}}}')
        identities.append((case, selector, fields, int(duration)))
    if batch(commands).count('Summoned new') != len(inputs):
        raise ValueError('incomplete summon batch')
    observed = {}
    start = None
    for tick in range(4):
        if tick and 'Stepping 1 tick' not in batch(['tick step 1']):
            raise ValueError('tick step failed')
        queries = ['time query gametime']
        active = [row for row in identities if tick <= row[3]]
        for _, selector, fields, _ in active:
            queries.append(f'execute if entity {selector}')
            queries.extend(f'data get entity {selector} {field}' for field in fields)
        text = batch(queries)
        clock = int(re.search(r'The game time is (\d+)', text)[1])
        if start is None:
            start = clock
        if clock != start + tick:
            raise ValueError(f'unexpected game time {clock}, expected {start + tick}')
        observed.update(parse_tick(text, tick, [row[0] for row in active]))
    return observed


def observations_from_log(text):
    setup = ('Marked chunk [0, 0] in minecraft:overworld to be force loaded',
             'The game is frozen', 'Test passed', 'Successfully filled 256 block(s)')
    if not all(value in text for value in setup):
        raise ValueError('capture log missing setup confirmation')
    if f'Starting minecraft server version {VERSION}\n' not in text or 'Done (' not in text or 'Stopping server' not in text:
        raise ValueError(f'capture log is not a completed Vanilla {VERSION} server run')
    batches = text.split('CW_BATCH_END')
    tick_batches = [batch for batch in batches if 'System chat: The game time is ' in batch]
    clocks = [int(re.search(r'System chat: The game time is (\d+) tick\(s\)', batch)[1])
              for batch in tick_batches]
    if len(clocks) != 4 or clocks != list(range(clocks[0], clocks[0] + 4)):
        raise ValueError('capture log missing single-tick clock sequence')
    if re.findall(r'System chat: Stepping (\d+) tick\(s\)', text) != ['1'] * 3:
        raise ValueError('capture log has unexpected tick stepping')
    inputs = []
    mob_cases(inputs)
    identities = []
    for row in inputs:
        _, case, *_, duration = row.split()
        identities.append((case, int(duration)))
    if len(clocks) - 1 < max(duration for _, duration in identities):
        raise ValueError('capture log ends before all requested mob ticks')
    observed = {}
    for tick, batch in enumerate(tick_batches):
        active = [case for case, duration in identities if tick <= duration]
        observed.update(parse_tick(batch, tick, active))
    return observed


def run(java, jar, work, log):
    (work / 'eula.txt').write_text('eula=true\n')
    (work / 'server.properties').write_text(
        'server-ip=127.0.0.1\nserver-port=0\nlevel-type=minecraft:flat\nlevel-seed=12345\n'
        'view-distance=2\nsimulation-distance=3\npause-when-empty-seconds=-1\ndifficulty=normal\n')
    proc = subprocess.Popen([java, '-XX:ActiveProcessorCount=2', '-Xmx1G', '-jar', jar, 'nogui'],
                            cwd=work, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                            stderr=subprocess.STDOUT, text=True, encoding='utf8', errors='replace')
    lines = queue.Queue()
    deadline = time.monotonic() + 150

    def reader():
        for line in proc.stdout:
            log.write(line)
            lines.put(line)
        lines.put(None)

    thread = threading.Thread(target=reader, daemon=True)
    thread.start()

    def until(marker):
        output = []
        while True:
            line = lines.get(timeout=max(0, deadline - time.monotonic()))
            if line is None:
                raise ValueError('server exited early')
            if marker in line:
                return ''.join(output)
            output.append(line)

    def batch(commands):
        proc.stdin.write('\n'.join(commands) + '\nsay CW_BATCH_END\n')
        proc.stdin.flush()
        return until('CW_BATCH_END')

    try:
        until('Done (')
        return capture(batch)
    finally:
        if proc.poll() is None:
            try:
                proc.stdin.write('stop\n')
                proc.stdin.flush()
                proc.wait(timeout=30)
            except (OSError, subprocess.TimeoutExpired):
                proc.kill()
                proc.wait()
        thread.join(timeout=5)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--jar', type=Path, required=True)
    parser.add_argument('--java', default='java')
    parser.add_argument('--out', type=Path, required=True)
    parser.add_argument('--accept-vanilla-eula', action='store_true', required=True)
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    result = args.out / 'live.json'
    result.write_text(json.dumps(dict(status='unverified', version=VERSION)))
    with zipfile.ZipFile(args.jar) as jar:
        if json.loads(jar.read('version.json'))['id'] != VERSION:
            raise ValueError('wrong vanilla version')
        if 'META-INF/versions.list' in jar.namelist():
            expected_digest, version, entry = next(row.split('\t') for row in jar.read('META-INF/versions.list').decode().splitlines()
                                                   if row.split('\t')[1] == VERSION)
            server_bytes = jar.read(f'META-INF/versions/{entry}')
            if version != VERSION or hashlib.sha256(server_bytes).hexdigest() != expected_digest:
                raise ValueError('embedded server digest mismatch')
            digest = hashlib.sha256(server_bytes).hexdigest()
        else:
            digest = hashlib.sha256(args.jar.read_bytes()).hexdigest()
    java_version = subprocess.run([args.java, '-version'], capture_output=True, text=True, check=True)
    runtime = (java_version.stderr or java_version.stdout).splitlines()[0]
    with tempfile.TemporaryDirectory(prefix='cw-live-') as tmp, (args.out / 'live.log').open('w', encoding='utf8') as log:
        observed = run(args.java, args.jar.resolve(), Path(tmp), log)
    replay = observations_from_log((args.out / 'live.log').read_text(encoding='utf8'))
    if observed != replay:
        raise ValueError('captured command results do not match server log')
    result.write_text(json.dumps(dict(version=VERSION, status='captured', server_sha256=digest,
                                      java=runtime, observations=observed), indent=2))
    print(f'Vanilla {VERSION}: {len(observed)} NBT observations, including initial states')


if __name__ == '__main__':
    main()
