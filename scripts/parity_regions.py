"""Сводка вывода vanilla_regions в режиме CHUNKWAKE_BLOCKS=1, радиус 1."""

import argparse
import json
import os
import re
from pathlib import Path

TOTAL = re.compile(r'^блоков расходится (\d+) в (\d+) чанках, клеток биомов (\d+)$', re.M)
PAIR = re.compile(r'^[ \t]*(\d+) +наше +(\S+) +ваниль +(\S+)$', re.M)


def parse(text, exit_code):
    results = TOTAL.findall(text)
    if exit_code or len(results) != 1:
        return dict(status='unverified', reason=f'exit={exit_code}, summaries={len(results)}')
    blocks, chunks, biomes = map(int, results[0])
    result = dict(chunks=chunks, block_differences=blocks, biome_differences=biomes)
    pairs = [dict(count=int(n), chunkwake=a, vanilla=b) for n, a, b in PAIR.findall(text)]
    if pairs:
        result['top_pairs'] = pairs
        result['other_blocks'] = blocks - sum(pair['count'] for pair in pairs)
        if result['other_blocks'] < 0:
            return dict(result, status='unverified', reason='pair counts exceed block total')
    if chunks != 4:
        return dict(result, status='unverified', reason='expected 4 chunks')
    return dict(result, status='different' if blocks or biomes else 'match')


def track(result, history):
    if result['status'] == 'unverified':
        return
    scope = {k: result[k] for k in ('version', 'seed', 'radius', 'chunks')}
    previous = json.loads(history.read_text(encoding='utf8')) if history.exists() else {}
    if previous and previous['scope'] != scope:
        raise ValueError('different region comparison scope')
    runs = previous.get('runs', [])
    metrics = ('block_differences', 'biome_differences')
    sample_id = result.get('sample_id')
    if not sample_id or not sample_id.strip():
        raise ValueError('history requires a sample ID from the original run')
    if any(run.get('sample_id') == sample_id for run in runs):
        raise ValueError(f'duplicate region sample: {sample_id}')
    if runs:
        result['previous_commit'] = runs[-1]['commit']
        for key in metrics:
            values = [run[key] for run in runs]
            result[key + '_delta'] = result[key] - values[-1]
            result[key + '_prior_range'] = [min(values), max(values)]
    # Only repeated samples from the same build can estimate generation noise.
    repeats = [r for r in runs if r.get('sample_id') and result['commit'] and r['commit'] == result['commit']]
    result['noise'] = 'unverified'
    if repeats:
        result['noise'] = {k: abs(result[k] - repeats[-1][k]) for k in metrics}
    runs.append({k: result[k] for k in (*metrics, 'commit', 'sample_id')})
    history.parent.mkdir(parents=True, exist_ok=True)
    tmp = history.with_suffix('.tmp')
    tmp.write_text(json.dumps(dict(scope=scope, runs=runs[-20:])), encoding='utf8')
    tmp.replace(history)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('log', type=Path)
    parser.add_argument('--exit-code', type=int, required=True)
    parser.add_argument('--history', type=Path)
    parser.add_argument('--sample-id', help='Original measurement ID, required for history; reuse on replay')
    args = parser.parse_args()
    text = args.log.read_text(encoding='utf-8', errors='replace') if args.log.is_file() else ''
    result = parse(text, args.exit_code)
    result.update(version='26.4.1', seed=12345, radius=1, commit=os.getenv('GITHUB_SHA'), sample_id=args.sample_id)
    if args.history:
        try:
            track(result, args.history)
        except (OSError, ValueError, KeyError, TypeError, AttributeError) as error:
            result.update(status='unverified', reason=f'region history: {error}')
    args.log.parent.mkdir(parents=True, exist_ok=True)
    args.log.with_suffix('.json').write_text(json.dumps(result, indent=2), encoding='utf-8')
    summary = '## Vanilla regions — 26.4.1 / 12345\n\n' + '\n'.join(
        f'- {key}: {value}' for key, value in result.items() if key != 'top_pairs') + '\n'
    if result.get('top_pairs'):
        summary += '\n| Count | Chunkwake | Vanilla |\n|---:|---|---|\n'
        for pair in result['top_pairs'][:10]:
            summary += f"| {pair['count']} | `{pair['chunkwake']}` | `{pair['vanilla']}` |\n"
    args.log.with_suffix('.md').write_text(summary, encoding='utf-8')
    print(summary)
    return {'match': 0, 'different': 1, 'unverified': 2}[result['status']]


if __name__ == '__main__':
    raise SystemExit(main())
