"""Сравнение наблюдений parity_observe с кэшем оригинального server.jar."""

import argparse
import json
import math
import os
import re
import struct
import subprocess
from collections import Counter, defaultdict
from itertools import chain, product
from pathlib import Path

VERSION = "26.4.1"
BASE = Path(__file__).with_name(f"parity-{VERSION}.json")
GAPS = ["full live AI / player interactions", "fluid propagation", "chunk generation",
        "redstone circuit propagation", "plugins", "other unlisted mechanics"]


def load(path):
    return json.loads(path.read_text(encoding="utf-8"))


def tag(directory, name, stack=()):
    if name in stack:
        raise ValueError(f"recursive tag: {name}")
    result = set()
    for value in load(directory / f"{name}.json")["values"]:
        if value.startswith("#minecraft:"):
            result.update(tag(directory, value.removeprefix('#minecraft:'), stack + (name,)))
        else:
            result.add(value)
    return result


def float32(value):
    return struct.unpack('f', struct.pack('f', value))[0]


def nether_cases(rows):
    # Climate.ParameterPoint.fitness: квадрат расстояния плюс квадрат offset.
    axes = ("temperature", "humidity", "weirdness", "offset")
    # Climate.quantizeCoord: fmul followed by f2l, including rounding after fmul.
    points = {row["biome"]: [int(float32(float32(row["parameters"][a]) * 10000)) for a in axes]
              for row in rows}
    if len(points) != 5:
        raise ValueError("incomplete Nether biome parameters")
    grid = product(range(-5000, 5001, 2500), range(-5000, 5001, 2500), (-4000, 0, 4000))
    # Nearest non-tied points around the four nether_wastes boundaries at w=0.
    edges = [(1999, 0, 0), (2001, 0, 0), (-2807, 0, 0), (-2806, 0, 0),
             (0, -2501, 0), (0, -2499, 0), (0, 3906, 0), (0, 3907, 0)]
    for t, h, w in chain(grid, edges):
        scores = sorted(((t-x)**2 + (h-y)**2 + (w-z)**2 + offset**2, name)
                        for name, (x, y, z, offset) in points.items())
        if scores[0][0] != scores[1][0]:
            yield (t, h, w), scores[0][1]


def mob_cases(inputs):
    # Vanilla: AgeableMob.aiStep/canAgeUp и Animal.customServerAiStep/aiStep.
    # Стимулы: возраст, блокировка возраста, InLove. Выход: возраст, детёныш, InLove, удалён.
    cows = {
        'grow': ('-2 0 0', ['-1,true,0,false', '0,false,0,false', '0,false,0,false']),
        'locked': ('-2 1 0', ['-2,true,0,false'] * 3),
        'cooldown': ('2 0 0', ['1,false,0,false', '0,false,0,false', '0,false,0,false']),
        'love': ('0 0 2', ['0,false,1,false', '0,false,0,false', '0,false,0,false']),
        'cooldown_love': ('2 0 5', ['1,false,0,false', '0,false,0,false', '0,false,0,false']),
    }
    # Endermite.aiStep: life, persistenceRequired -> life, удалён.
    mites = {
        'expire': ('2398 0', ['2399,false', '2400,true']),
        'persistent': ('2398 1', ['2398,false'] * 3),
    }
    expected = {}
    for species, cases in [('cow', cows), ('endermite', mites)]:
        for name, (initial, trace) in cases.items():
            case = f'{species}/{name}'
            inputs.append(f'{species} {case} {initial} {len(trace)}')
            for tick, state in enumerate(trace, 1):
                expected[f'mob/{case}/{tick}'] = state
    return expected


def scenarios(data, inputs):
    root = data / 'data/minecraft'
    biomes = sorted((root / 'worldgen/biome').glob('*.json'))
    if len(biomes) != 68:
        raise ValueError(f'incomplete {VERSION} biome registry')
    directory = root / 'tags/worldgen/biome'
    flags = {k: tag(directory, f'spawns_{k}_variant_frogs') for k in ('cold', 'warm')}
    rules = []
    for variant in ('cold', 'warm', 'temperate'):
        for rule in load(root / f'frog_variant/{variant}.json')['spawn_conditions']:
            condition = rule.get('condition')
            if condition and condition['type'] != 'minecraft:biome':
                raise ValueError('unsupported frog spawn condition')
            names = tag(directory, condition['biomes'].removeprefix('#minecraft:')) if condition else None
            rules.append((rule['priority'], variant, names))
    expected = mob_cases(inputs)
    for path in biomes:
        name = 'minecraft:' + path.stem
        candidates = sorted((p, v) for p, v, names in rules if names is None or name in names)
        if not candidates or (len(candidates) > 1 and candidates[-2][0] == candidates[-1][0]):
            raise ValueError(f'ambiguous frog selection: {name}')
        inputs.append(f"frog {name} {int(name in flags['cold'])} {int(name in flags['warm'])}")
        expected[f'frog/{name}'] = candidates[-1][1]

    # ItemEntity.tick, сухой воздух без контакта с блоками; Entity.getAirDrag возвращает float.
    drag = float32(0.98)
    trajectories = {
        'drop': (0, 0, 0),
        'throw': (0.25, 0.4, -0.125),
        'reverse': (-0.25, 0.4, 0.125),
        'apex': (0, 0.04, 0),
        'down': (0, -0.5, 0),
    }
    for case, initial in trajectories.items():
        inputs.append(f'air {case} ' + ' '.join(map(str, initial)))
        pos, vel = [0., 80., 0.], list(initial)
        for tick in range(1, 21):
            vel[1] -= 0.04
            pos = [x + v for x, v in zip(pos, vel)]
            vel = [v * drag for v in vel]
            if tick in (1, 5, 20):
                expected[f'air/{case}/{tick}'] = pos + vel
    return expected


def observe(data, binary, stimuli):
    if load(data / "version.json")["id"] != VERSION:
        raise ValueError(f"expected Minecraft {VERSION}")
    reports = data / "reports"
    tags = data / "data/minecraft/tags"
    items = load(reports / "registries.json")["minecraft:item"]["entries"]
    blocks = load(reports / "blocks.json")
    states = {s["id"]: (name, s.get("properties", {}))
              for name, block in blocks.items() for s in block["states"]}
    fluids = (reports / "worldgen_blocks.csv").read_text().splitlines()
    if (len(items), len(blocks), len(fluids)) != (1686, 1311, 37840) or set(states) != set(range(len(fluids))):
        raise ValueError("incomplete registries or state table")
    cases = dict(nether_cases(load(reports / "biome_parameters/minecraft/nether.json")["biomes"]))
    recipes = sorted((data / 'data/minecraft/recipe').glob('*_from_campfire_cooking.json'))
    if len(cases) != 77 or len(recipes) != 9:
        raise ValueError("incomplete climate or campfire inputs")
    times = sorted({load(path)['cookingtime'] for path in recipes})
    inputs = [f"item {i}" for i in items] + [f"block {b}" for b in blocks]
    inputs.extend(f"campfire {ticks}" for ticks in times)
    for i in range(len(states)):
        name, props = states[i]
        inputs.append(f"state {name} " + " ".join(f"{k}={v}" for k, v in props.items()))
    inputs.extend(f"nether {t} {h} {w}" for t, h, w in cases)
    expected = scenarios(data, inputs)
    output = subprocess.check_output([str(binary.resolve())], input="\n".join(inputs) + "\n",
                                     text=True, timeout=60)
    actual = defaultdict(set)
    for line in output.splitlines():
        key, value = line.split()
        actual[key].add(value)
    if not actual["species"]:
        raise ValueError("missing species observations")
    from parity_suite import observe as observe_suite
    suite_checks, commands = observe_suite(data, binary, actual['species'])
    stimuli.update(commands)
    expected['raiders'] = tag(tags / 'entity_type', 'raiders')
    for name in ("buttons", "pressure_plates"):
        expected[f"redstone/{name}"] = tag(tags / "block", name)
    gaps = GAPS + ["Nether: 6 tied climate samples", "campfire recipe lookup"]
    for group, suffix, total in [("food", "_food", 31), ("tempt", "_tempt_items", 4)]:
        paths = sorted((tags / "item").glob(f"*{suffix}.json"))
        if len(paths) != total:
            raise ValueError(f"incomplete tags for {group}")
        for path in paths:
            mob = "minecraft:" + path.stem.removesuffix(suffix)
            key = f"{group}/{mob}"
            if mob not in actual["species"]:
                gaps.append(f"unmapped tag: {path.stem}")
                continue
            expected[key] = tag(path.parent, path.stem)
            if not expected[key] <= items.keys():
                raise ValueError(f"unknown item in {key}")
    kinds = {"0": "empty", "1": "minecraft:water", "2": "minecraft:lava"}
    for i, row in enumerate(fluids):
        expected[f"fluid/{i}"] = kinds[row.split(',')[0]]
    for ticks in times:
        expected[f"campfire/{ticks}"] = str(ticks)
    for (t, h, w), biome in cases.items():
        expected[f"nether/{t},{h},{w}"] = biome
    checks = {}
    for key, vanilla in expected.items():
        if isinstance(vanilla, set):
            checks[key] = [sorted(vanilla), sorted(actual[key])]
        else:
            if len(actual[key]) != 1:
                raise ValueError(f"missing or ambiguous observation: {key}")
            value = next(iter(actual[key]))
            if key.startswith('air/'):
                value = list(map(float, value.split(',')))
                if len(value) != 6 or not all(map(math.isfinite, value)):
                    raise ValueError(f'invalid trajectory: {key}')
            checks[key] = [vanilla, value]
    checks.update(suite_checks)
    return checks, gaps, states


def classify(checks, baseline, history=None, previous_coverage=()):
    from parity_suite import equal as suite_equal
    known = baseline["known"]
    fixed = set(baseline["fixed"])
    if baseline["version"] != VERSION or fixed.intersection(known):
        raise ValueError("invalid baseline")
    result = {}
    history = history or {}
    covered = set(previous_coverage)
    for key, pair in checks.items():
        prior = history.get(key)
        # Возврат может совпадать со старой парой в ещё не обновлённом реестре.
        returned = isinstance(prior, dict)
        if returned:
            prior = prior['returned']
        equal = suite_equal(key, *pair)
        if key.startswith('air/'):
            equal = all(abs(a-b) <= 0.00001 for a, b in zip(*pair, strict=True))
        if equal:
            status = 'resolved' if prior != 'fixed' and (key in known or prior is not None) else 'match'
        elif prior == 'fixed':
            status = "returned"
        elif key in covered and key not in history:
            # Complete snapshots omit only matches from the sparse cases map.
            status = 'regression'
        elif known.get(key) == pair and not returned:
            status = 'known'
        elif isinstance(prior, list):
            status = 'persistent' if prior == pair else 'changed'
        elif key in fixed:
            status = 'returned'
        elif key in known:
            status = 'changed'
        else:
            status = "new"
        result[key] = status
    for key in (known.keys() | fixed | set(baseline.get('required', [])) | history.keys()) - checks.keys():
        result[key] = 'unverified'
    return result


def next_cases(history, statuses, checks):
    cases = dict(history)
    for key, status in statuses.items():
        if status == 'resolved':
            cases[key] = 'fixed'
        elif status == 'returned' or (status in ('persistent', 'changed') and isinstance(history.get(key), dict)):
            cases[key] = {'returned': checks[key]}
        elif status != 'match':
            cases[key] = checks[key]
    return cases


def live_value(key, state):
    if key.startswith('mob/cow/'):
        age, baby, love, removed = state.split(',')
        if baby != str(int(age) < 0).lower():
            raise ValueError(f'inconsistent baby flag: {key}')
        value, pattern = f'{age},{love}', r'-?\d+,\d+'
    else:
        value, removed = state.split(',')
        pattern = r'\d+'
    if removed not in ('true', 'false') or not re.fullmatch(pattern, value):
        raise ValueError(f'invalid Chunkwake mob state: {key}')
    # Compare only fields observed through Vanilla's console. No NBT survives removal.
    return 'removed' if removed == 'true' else value


def capture_metadata(capture):
    fresh = 'server_sha256' in capture
    digest = capture.get('server_sha256') if fresh else capture.get('server', {}).get('sha256')
    runtime = capture.get('java') if fresh else capture.get('runtime', {}).get('java')
    if not isinstance(digest, str) or not re.fullmatch(r'[0-9a-f]{64}', digest):
        raise ValueError('invalid Vanilla server digest')
    if not isinstance(runtime, str) or not runtime.strip():
        raise ValueError('invalid Vanilla Java runtime')
    return dict(server_sha256=digest, java=runtime, capture_source='fresh capture' if fresh else 'saved recording')


def compare_live(capture, checks, baseline, previous):
    if capture['version'] != VERSION or capture['status'] != 'captured':
        raise ValueError('missing or incompatible vanilla capture')
    measured = capture['observations']
    inputs = []
    keys = mob_cases(inputs)
    initial = {}
    for row in inputs:
        species, case, *args, _ = row.split()
        initial[f'live/{case}/0'] = f'{args[0]},{args[2]}' if species == 'cow' else args[0]
    if any(measured.get(k) != v for k, v in initial.items()):
        raise ValueError('wrong initial vanilla mob state')
    live_keys = {key: key.replace('mob/', 'live/', 1) for key in keys}
    if measured.keys() != initial.keys() | set(live_keys.values()):
        raise ValueError('incomplete or unexpected Vanilla mob capture')
    pairs = {}
    known = {}
    for key, live in live_keys.items():
        value = measured[live]
        pattern = r'-?\d+,\d+' if key.startswith('mob/cow/') else r'\d+'
        if value != 'removed' and not re.fullmatch(pattern, value):
            raise ValueError(f'invalid vanilla NBT: {live}')
        if key in baseline['known']:
            projected = [live_value(key, side) for side in baseline['known'][key]]
            if projected[0] != projected[1]:
                known[live] = projected
        if key in checks:
            pairs[live] = [value, live_value(key, checks[key][1])]
    fixed = [live_keys[key] for key in baseline['fixed'] if key in live_keys]
    prior = previous.get('cases', {})
    statuses = classify(pairs, dict(version=VERSION, known=known, fixed=fixed), prior,
                        previous.get('coverage', []))
    previous_pairs = {}
    for key, status in statuses.items():
        old = prior.get(key)
        if status == 'changed' and isinstance(old, list):
            previous_pairs[key] = old
    prior_keys = set(previous.get('coverage', []))
    missing = sorted(set(live_keys.values()) - pairs.keys())
    lost = sorted(prior_keys - pairs.keys())
    for key in set(lost) | set(missing):
        statuses[key] = 'unverified'
    coverage = dict(observed=len(pairs), previous=None)
    if missing:
        coverage['missing'] = missing
    if 'coverage' in previous:
        coverage.update(previous=len(prior_keys), lost=lost, added=sorted(pairs.keys() - prior_keys))
    result = dict(initial=initial, observations=pairs, status=statuses, counts=Counter(statuses.values()),
                  coverage=coverage, previous_commit=previous.get('commit'))
    if previous_pairs:
        result['previous_observations'] = previous_pairs
    return result


def exit_code(counts):
    if counts.get('unverified'):
        return 2
    return int(bool(counts.keys() & {'new', 'regression', 'changed', 'returned', 'persistent'}))


def overview(report):
    lines = ['', '| Scope | Equal | Different | Regression | Returned | Unverified keys |',
             '|---|---:|---:|---:|---:|---:|']
    for label, section in [('Static', report), ('Vanilla NBT', report.get('live', {}))]:
        if not isinstance(section.get('status'), dict):
            lines.append(f'| {label} | — | — | — | — | unverified |')
            continue
        counts = Counter(section['status'].values())
        equal = counts['match'] + counts['resolved']
        different = sum(counts.values()) - equal - counts['unverified']
        regression = counts['regression'] if section['coverage']['previous'] is not None else 'no history'
        lines.append(f"| {label} | {equal} | {different} | {regression} | {counts['returned']} | {counts['unverified']} |")
    lines.extend(['', 'Regression and returned are included in different. Scopes overlap.', ''])
    if report.get('gaps'):
        lines.extend(['**Not covered:** ' + ', '.join(report['gaps']), ''])
    return lines


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--data", type=Path, required=True)
    parser.add_argument("--probe", type=Path, required=True)
    parser.add_argument("--out", type=Path, default=Path("target/parity"))
    parser.add_argument('--history', type=Path, help='Last complete run on this branch')
    parser.add_argument('--live-reference', type=Path, help='Replay captured Vanilla NBT from vanilla_live.py')
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    report = {"version": VERSION, "commit": os.getenv("GITHUB_SHA"), "data": str(args.data),
              "optional": {"vanilla_regions": "unverified", "live_ai": "unverified", "mob_nbt": "unverified"}}
    lines = [f"## Vanilla parity {VERSION}"]
    try:
        import parity_suite
        stimuli = {}
        checks, gaps, states = observe(args.data, args.probe, stimuli)
        baseline = load(BASE)
        previous = load(args.history) if args.history and args.history.exists() else {}
        if previous and previous['version'] != VERSION:
            raise ValueError('history version mismatch')
        history = previous.get('cases', previous.get('observations', {}).get('static', {}))
        statuses = classify(checks, baseline, history, previous.get('coverage', []))
        report['previous_commit'] = previous.get('commit')
        lines.append('History: ' + (previous.get('commit') or ('local' if previous else 'baseline only')))
        coverage = {'observed': len(checks), 'previous': None}
        if 'coverage' in previous:
            keys = previous['coverage']
            if not isinstance(keys, list) or not all(isinstance(k, str) for k in keys):
                raise ValueError('invalid coverage snapshot')
            prior = set(keys)
            lost = sorted(prior - checks.keys())
            added = sorted(checks.keys() - prior)
            coverage.update(previous=len(prior), lost=lost, added=added)
            for key in lost:
                statuses[key] = 'unverified'
            lines.append(f"Coverage: {len(prior)} -> {len(checks)}, lost: {len(lost)}, added: {len(added)}")
        else:
            lines.append(f'Coverage: {len(checks)} observed; previous coverage unavailable')
        report['coverage'] = coverage
        counts = Counter(statuses.values())
        report.update(counts=counts, gaps=gaps, status=statuses, observations=checks)
        if 'required_suite' in baseline:
            suite = parity_suite.summarize(checks, statuses, stimuli, previous.get('coverage', []))
            parity_suite.write_report(args.out / 'scenarios', suite)
            parity_suite.validate_coverage(suite, baseline['required_suite'])
            lines.append(f"Scenarios: {len(suite['observations'])} included above; see `scenarios/index.html`.")
            for case, tick in suite['first_sampled_divergence'].items():
                lines.append(f"- `{case}`: first divergent sample at tick {tick}")
        report['mob_inputs'] = []
        mob_cases(report['mob_inputs'])
        lines.append(", ".join(f"{k}: {v}" for k, v in sorted(counts.items())))
        groups = defaultdict(Counter)
        for key, status in statuses.items():
            groups[key.split('/')[0]][status] += 1
        report['groups'] = groups
        for group, totals in sorted(groups.items()):
            lines.append(f"- {group}: " + ", ".join(f"{k}={v}" for k, v in sorted(totals.items())))
        lines.append('')
        priority = ['unverified', 'regression', 'returned', 'changed', 'new', 'resolved', 'persistent', 'known', 'match']
        shown = 0
        for key, status in sorted(statuses.items(), key=lambda item: priority.index(item[1])):
            if status == "match":
                continue
            pair = checks.get(key)
            detail = ""
            if status == 'changed':
                prior = history.get(key)
                if isinstance(prior, dict):
                    prior = prior['returned']
                if isinstance(prior, list):
                    report.setdefault('previous_observations', {})[key] = prior
            if pair:
                a, b = pair
                if isinstance(a, list) and not key.startswith('air/'):
                    detail = f"vanilla only: {sorted(set(a)-set(b))}, Chunkwake only: {sorted(set(b)-set(a))}"
                else:
                    detail = f"vanilla: {a}, Chunkwake: {b}"
            if key.startswith("fluid/") and pair:
                state = states[int(key.split('/')[1])]
                report.setdefault("fluid_states", {})[key] = state
                detail = f"{state} {detail}"
            if shown < 60:
                lines.append(f"- {status} `{key}` {detail}")
                shown += 1
        if len(statuses) - counts['match'] > 60:
            lines.append("Full list: report.json")
        code = exit_code(counts)
        last_live = previous.get('live', {})
        if args.live_reference:
            try:
                capture = load(args.live_reference)
                live = compare_live(capture, checks, baseline, last_live)
                capture_log = args.live_reference.with_name(capture.get('log', 'live.log'))
                from vanilla_live import observations_from_log
                parsed = observations_from_log(capture_log.read_text(encoding='utf8'))
                if parsed != capture['observations']:
                    raise ValueError('Vanilla capture log does not match its JSON')
                live.update(capture_metadata(capture))
                report['live'] = live
                live['reference'] = str(args.live_reference)
                live_code = exit_code(live['counts'])
                code = max(code, live_code)
                lines.append(f"\n### Vanilla mob NBT ({live['capture_source']})")
                lines.append(', '.join(f'{k}: {v}' for k, v in sorted(live['counts'].items())))
                if live['coverage']['previous'] is not None:
                    lines.append(f"Coverage: {live['coverage']['previous']} -> {live['coverage']['observed']}, "
                                 f"lost: {len(live['coverage']['lost'])}, added: {len(live['coverage']['added'])}")
                for key, status in live['status'].items():
                    if status != 'match':
                        lines.append(f"- {status} `{key}` {live['observations'].get(key)}")
                if live_code != 2:
                    report['optional']['mob_nbt'] = 'compared'
                    last_live = dict(commit=report['commit'], coverage=sorted(live['observations']),
                                     cases=next_cases(last_live.get('cases', {}), live['status'], live['observations']))
                    report['live']['coverage_snapshot'] = last_live['coverage']
            except (OSError, KeyError, ValueError, TypeError, AttributeError) as error:
                code = 2
                report['live'] = dict(status='unverified', error=str(error), counts={'unverified': 1},
                                      observations={}, coverage={'observed': 0, 'previous': None,
                                                                 'lost': sorted(last_live.get('coverage', []))})
                lines.append(f'UNVERIFIED: Vanilla mob NBT: {error}')
        else:
            lines.append('UNVERIFIED: no Vanilla mob NBT recording requested')
        if counts['resolved'] and not counts['unverified']:
            for key, status in statuses.items():
                if status == 'resolved' and key not in baseline['fixed']:
                    baseline['known'].pop(key, None)
                    baseline['fixed'].append(key)
            report['proposed_baseline'] = baseline
        if args.history and code != 2:
            args.history.parent.mkdir(parents=True, exist_ok=True)
            temp = args.history.with_suffix('.tmp')
            snapshot = dict(version=VERSION, commit=report['commit'], cases=next_cases(history, statuses, checks),
                            coverage=sorted(checks), live=last_live)
            temp.write_text(json.dumps(snapshot), encoding='utf-8')
    except (OSError, ValueError, KeyError, TypeError, IndexError, AttributeError,
            subprocess.SubprocessError) as error:
        report.update(error=str(error), status="unverified")
        lines.append(f"UNVERIFIED: {error}")
        code = 2
    lines[1:1] = overview(report)
    summary = "\n".join(lines) + "\n"
    (args.out / "report.json").write_text(json.dumps(report, sort_keys=True), encoding="utf-8")
    (args.out / "summary.md").write_text(summary, encoding="utf-8")
    if args.history and code != 2:
        temp.replace(args.history)
    print(summary)
    return code


if __name__ == "__main__":
    raise SystemExit(main())
