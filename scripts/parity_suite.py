"""Run low-cost, deterministic Chunkwake parity scenarios against vanilla data."""

import argparse
import html
import json
import math
import re
import subprocess
from collections import Counter
from pathlib import Path

from vanilla_parity import VERSION, float32, load, tag

SCENARIOS = Path(__file__).with_name('parity-scenarios.json')
TOLERANCE = 1e-5
FIELDS = ('width', 'height', 'eyes', 'health', 'speed')
MOTION_FIELDS = ('x', 'y', 'z', 'vx', 'vy', 'vz')
GROUPS = {'attributes', 'button', 'plate', 'pickup', 'merge', 'cook', 'motion'}


def stack_size(data, name):
    value = load(data / f'reports/minecraft/components/item/{name}.json')
    size = value['components']['minecraft:max_stack_size']
    if type(size) is not int or not 1 <= size <= 99:
        raise ValueError(f'invalid stack size: {name}')
    return size


def generate(data, species):
    suite = load(SCENARIOS)
    if (set(suite) != {'version', 'motion', 'pickup', 'smelting', 'plate_counts'}
            or suite['version'] != VERSION or not suite['motion'] or not suite['pickup']
            or not suite['smelting'] or not suite['plate_counts']):
        raise ValueError('incomplete or incompatible parity scenarios')
    expected, stimuli = {}, {}

    def add(key, stimulus, value):
        if key in expected:
            raise ValueError(f'duplicate scenario: {key}')
        expected[key], stimuli[key] = value, stimulus

    blocks = data / 'data/minecraft/tags/block'
    stone = tag(blocks, 'stone_buttons')
    for name in sorted(tag(blocks, 'buttons')):
        add(f'button/{name}', f'button {name}', str(20 if name in stone else 30))
    stone = tag(blocks, 'stone_pressure_plates')
    for name in sorted(tag(blocks, 'pressure_plates')):
        maximum = {'minecraft:light_weighted_pressure_plate': 15,
                   'minecraft:heavy_weighted_pressure_plate': 150}.get(name)
        for count in suite['plate_counts']:
            power = math.ceil(15 * min(count, maximum) / maximum) if maximum else 15 * int(count > 0)
            add(f'plate/{name}/{count}', f'plate {name} {count}',
                f'{10 if maximum else 20},{power},{str(name in stone).lower()}')

    for item in suite['pickup']:
        limit = stack_size(data, item)
        for slot in sorted({0, 1, limit // 2, limit - 1, limit}):
            for cursor in sorted({0, 1, limit - 1, limit}):
                for button in (0, 1):
                    case = f'{item}/{slot}/{cursor}/{button}'
                    delta = min(limit - slot, 1 if button else cursor) if cursor else -(
                        (slot + 1) // 2 if button else slot)
                    add(f'pickup/{case}', f'pickup {case} {limit} {slot} {cursor} {button}',
                        f'{slot+delta},{cursor-delta}')
        if limit > 1:
            cases = [
                ('fits', limit-1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 1, True),
                ('overflow', limit, 1, 0, 0, 0, 0, 0, 0, 0, 0, 1, False),
                ('near_x', 1, 1, 0, 0, 0, .749, 0, 0, 0, 0, 1, True),
                ('far_x', 1, 1, 0, 0, 0, .75, 0, 0, 0, 0, 1, False),
                ('near_y', 1, 1, 0, 0, 0, 0, .249, 0, 0, 0, 1, True),
                ('far_y', 1, 1, 0, 0, 0, 0, .25, 0, 0, 0, 1, False),
                ('near_z', 1, 1, 0, 0, 0, 0, 0, .749, 0, 0, 1, True),
                ('far_z', 1, 1, 0, 0, 0, 0, 0, .75, 0, 0, 1, False),
                ('old_left', 1, 1, 0, 0, 0, 0, 0, 0, 5999, 0, 1, True),
                ('old_right', 1, 1, 0, 0, 0, 0, 0, 0, 0, 5999, 1, True),
                ('expired_left', 1, 1, 0, 0, 0, 0, 0, 0, 6000, 0, 1, False),
                ('expired_right', 1, 1, 0, 0, 0, 0, 0, 0, 0, 6000, 1, False),
                ('other', 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 2, False),
            ]
            for label, left, right, ax, ay, az, bx, by, bz, age_a, age_b, other, merged in cases:
                case = f'{item}/{label}'
                command = (f'merge {case} {limit} {left} {right} {ax} {ay} {az} {age_a} '
                           f'{bx} {by} {bz} {age_b} {other}')
                add(f'merge/{case}', command, str(merged).lower())

    for recipe in suite['smelting']:
        spec = load(data / f'data/minecraft/recipe/{recipe}.json')
        time = spec['cookingtime']
        if spec['type'] != 'minecraft:smelting' or not 3 <= time < 1600:
            raise ValueError(f'unsupported furnace input: {recipe}')
        limit = stack_size(data, spec['result']['id'].removeprefix('minecraft:'))
        count = spec['result'].get('count', 1)
        for filled in sorted({0, limit-count, limit}):
            case = f'{recipe}/{filled}'
            command = f'cook {case} {time} {count} {filled} {limit}'
            for tick in (1, time-1, time, time+1):
                state = (f'1,1,{filled},0' if filled + count > limit else
                         f'1,0,{filled},{tick}' if tick < time else f'0,0,{filled+count},0')
                add(f'cook/{case}/{tick}', command, state)

    for case, spec in suite['motion'].items():
        pos, vel = [0., 80., 0.], list(spec['velocity'])
        age, duration = spec.get('age', 0), spec['ticks']
        if (not re.fullmatch(r'[a-z0-9_]+', case) or len(vel) != 3
                or not all(map(math.isfinite, vel)) or not 0 <= age < 6000
                or not 1 <= duration <= min(6000-age, 100)):
            raise ValueError(f'invalid motion scenario: {case}')
        command = f'motion {case} ' + ' '.join(map(str, [*vel, age, duration]))
        for tick in range(1, duration+1):
            vel[1] -= .04
            pos = [x + v for x, v in zip(pos, vel, strict=True)]
            vel = [v * float32(.98) for v in vel]
            value = dict(zip((*MOTION_FIELDS, 'age', 'expired'),
                             [*pos, *vel, age+tick, age+tick >= 6000], strict=True))
            add(f'motion/{case}/{tick}', command, value)

    rows = {f[0]: f for f in (line.split(';') for line in
            (data / 'reports/entities.csv').read_text(encoding='utf8').splitlines())}
    for name in sorted(species):
        if name not in rows:
            raise ValueError(f'missing Vanilla entity row: {name}')
        for field, index in zip(FIELDS, (3, 4, 7, 8, 9), strict=True):
            if rows[name][index]:
                key = f'attributes/{name}/{field}'
                add(key, 'attributes', parse(key, rows[name][index]))
    return expected, stimuli


def parse(key, value):
    if key.startswith('motion/'):
        fields = value.split(',')
        if len(fields) != 8 or fields[-1] not in ('true', 'false'):
            raise ValueError(f'invalid motion observation: {key}')
        nums = list(map(float, fields[:6]))
        if not all(map(math.isfinite, nums)):
            raise ValueError(f'non-finite motion observation: {key}')
        return dict(zip((*MOTION_FIELDS, 'age', 'expired'),
                        [*nums, int(fields[6]), fields[7] == 'true'], strict=True))
    if key.startswith('attributes/'):
        number = float(value)
        if not math.isfinite(number):
            raise ValueError(f'invalid attribute observation: {key}')
        return number
    return value


def decode(output, expected):
    actual = {}
    for line in output.splitlines():
        key, value = line.split()
        group = key.split('/', 1)[0]
        if key in {'species', 'raiders'}:
            continue
        pairs = [(key, value)]
        if group == 'attributes':
            pairs = [(f'{key}/{field}', v) for field, v in
                     zip(FIELDS, value.split(','), strict=True)]
        for key, value in pairs:
            if key not in expected and group == 'attributes' and key.endswith(('/health', '/speed')):
                continue
            if key not in expected or key in actual:
                raise ValueError(f'unexpected or duplicate observation: {key}')
            actual[key] = parse(key, value)
    if actual.keys() != expected.keys():
        missing = sorted(expected.keys() - actual.keys())
        raise ValueError(f'{len(missing)} observations missing; first: {missing[0]}')
    return actual


def equal(key, expected, actual):
    if key.startswith('motion/'):
        return (all(abs(expected[k] - actual[k]) <= TOLERANCE for k in MOTION_FIELDS)
                and expected['age'] == actual['age'] and expected['expired'] is actual['expired'])
    if key.startswith('attributes/'):
        return abs(expected - actual) <= TOLERANCE
    return expected == actual


def summarize(checks, statuses, stimuli, previous_coverage=()):
    current = {key for key in checks if key.split('/', 1)[0] in GROUPS}
    previous = {key for key in previous_coverage if key.split('/', 1)[0] in GROUPS}
    coverage, first = {}, {}
    rows = {}
    for key in sorted(current):
        vanilla, chunkwake = checks[key]
        matched = equal(key, vanilla, chunkwake)
        rows[key] = {'vanilla': vanilla, 'chunkwake': chunkwake,
                     'status': statuses[key], 'match': matched}
        group = key.split('/', 1)[0]
        counts = coverage.setdefault(group, Counter(matched=0, different=0))
        counts['total'] += 1
        counts['matched' if matched else 'different'] += 1
        if not matched and group in ('motion', 'cook'):
            case, tick = key.rsplit('/', 1)
            first[case] = min(first.get(case, int(tick)), int(tick))
    return {'observations': rows, 'coverage': coverage, 'first_sampled_divergence': first,
            'history': bool(previous), 'lost': sorted(previous-current),
            'added': sorted(current-previous) if previous else [],
            'stimuli': {key: stimuli[key] for key in rows}, 'version': VERSION}


def observe(data, binary, species, case=None):
    expected, stimuli = generate(data, species)
    selected = [k for k in expected if case is None or k == case or k.startswith(case + '/')]
    if not selected:
        raise ValueError(f'no matching scenario: {case}')
    commands = {stimuli[key] for key in selected}
    # One command can emit a whole trace or all attributes. Validate it before filtering.
    observed = {key: value for key, value in expected.items() if stimuli[key] in commands}
    output = subprocess.check_output([str(binary.resolve())], input='\n'.join(sorted(commands)) + '\n',
                                     text=True, timeout=60)
    actual = decode(output, observed)
    return {k: [expected[k], actual[k]] for k in selected}, stimuli


def validate_coverage(report, required):
    for group, minimum in required.items():
        if report['coverage'].get(group, {}).get('total', 0) < minimum:
            raise ValueError(f'incomplete scenario coverage: {group} requires at least {minimum}')


def write_report(directory, report):
    directory.mkdir(parents=True, exist_ok=True)
    (directory / 'report.json').write_text(json.dumps(report, indent=2, allow_nan=False) + '\n', encoding='utf8')
    (directory / 'index.html').write_text(dashboard(report), encoding='utf8')


def dashboard(report):
    esc = lambda value: html.escape(str(value))
    categories = ''.join(f'<tr><th>{esc(k)}</th><td>{v["matched"]}</td><td>{v["total"]}</td></tr>'
                         for k, v in report['coverage'].items())
    differences = ''.join(f'<tr><th>{esc(k)}</th><td>{esc(v["status"])}</td>'
                          f'<td>{esc(v["vanilla"])}</td><td>{esc(v["chunkwake"])}</td>'
                          f'<td><code>{esc(report["stimuli"][k])}</code></td>'
                          f'<td><code>--case {esc(k)}</code></td></tr>'
                          for k, v in report['observations'].items() if v['status'] != 'match')
    first = ''.join(f'<li>{esc(k)}: tick {v}</li>' for k, v in report['first_sampled_divergence'].items())
    example = next(iter(report['first_sampled_divergence']), next(iter(report['observations']), 'motion/down'))
    reproduce = (f'python scripts/parity_suite.py --case {example} --data target/vanilla-cache/{VERSION} '
                 '--observer target/debug/examples/parity_observe --output target/parity-lab/repro')
    return ('<!doctype html><html lang="en"><meta charset="utf-8"><title>Chunkwake Parity Lab</title>'
            '<style>body{font:16px system-ui;margin:2rem;color:#17253a}table{border-collapse:collapse}'
            'th,td{padding:.6rem;border:1px solid #ccd5df;text-align:left}thead{background:#edf4fa}'
            'code{overflow-wrap:anywhere}tbody th{font-weight:500}</style>'
            f'<h1>Chunkwake Parity Lab — Minecraft {esc(report["version"])}</h1>'
            f'<p>{"History available" if report["history"] else "No history"}; '
            f'lost {len(report["lost"])}; added {len(report["added"])}.</p>'
            '<p>Selected deterministic/offline references only. First divergent sample is not a binary search.</p>'
            f'<table><thead><tr><th>Category</th><th>Matched</th><th>Total</th></tr></thead><tbody>{categories}</tbody></table>'
            '<h2>First divergent sample</h2>' + (f'<ul>{first}</ul>' if first else '<p>None</p>')
            + f'<p>Reproduce: <code>{esc(reproduce)}</code></p>'
            '<h2>Differences and transitions</h2><table><thead><tr><th>Observation</th><th>Status</th>'
            f'<th>Vanilla</th><th>Chunkwake</th><th>Observer stimulus</th><th>Reproduce</th>'
            f'</tr></thead><tbody>{differences}</tbody></table></html>\n')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--data', type=Path, required=True)
    parser.add_argument('--observer', type=Path, required=True)
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--previous', type=Path)
    parser.add_argument('--case', help='Filter by group or scenario ID, e.g. motion/down or pickup/egg/0/1/0')
    args = parser.parse_args()
    if load(args.data / 'version.json')['id'] != VERSION:
        parser.error(f'expected Minecraft {VERSION}')
    if args.previous and args.case:
        parser.error('history requires a full run')
    binary = args.observer.resolve()
    metadata = subprocess.check_output([str(binary)], input='', text=True, timeout=15).splitlines()
    species = [line.split()[1] for line in metadata if line.startswith('species ')]
    if not species or len(species) != len(set(species)):
        raise ValueError('missing or duplicate species metadata')
    try:
        checks, stimuli = observe(args.data, binary, species, args.case)
    except ValueError as error:
        parser.error(str(error))
    previous = None
    if args.previous:
        snapshot = load(args.previous)
        if snapshot.get('version') != VERSION or snapshot.get('case') is not None:
            parser.error('previous report must be a full run of the same version')
        previous = snapshot.get('observations')
        if not previous or not all(isinstance(v, dict) and 'vanilla' in v and 'chunkwake' in v for v in previous.values()):
            parser.error('expected a scenario report')
    statuses = {key: 'match' if equal(key, *pair) else 'different' for key, pair in checks.items()}
    report = summarize(checks, statuses, stimuli, previous.keys() if previous else ())
    if previous:
        for key, row in report['observations'].items():
            old = previous.get(key)
            if old is None:
                continue
            if equal(key, old['vanilla'], row['vanilla']):
                was_match = equal(key, old['vanilla'], old['chunkwake'])
                row['status'] = ('regression' if was_match and not row['match'] else
                                 'resolved' if not was_match and row['match'] else
                                 'persistent' if not row['match'] else 'match')
            else:
                row['status'] = 'reference_changed'
    report['case'] = args.case
    write_report(args.output, report)
    for group, counts in report['coverage'].items():
        print(f'{group}: {counts["matched"]}/{counts["total"]} matched')
    for case, tick in report['first_sampled_divergence'].items():
        print(f'{case}: first divergent sample at tick {tick}')
    regressions = sum(row['status'] == 'regression' for row in report['observations'].values())
    if previous is not None:
        print(f'History: {regressions} regressions; {len(report["lost"])} lost, {len(report["added"])} added')
    else:
        print('History: no history')
    print(f'Report: {args.output / "report.json"}')
    return int(bool(regressions or report['lost']))


if __name__ == '__main__':
    raise SystemExit(main())
