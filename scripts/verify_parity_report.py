"""Проверяет скачанный из Actions отчёт независимо от результата сравнения."""

import sys
from collections import Counter
from pathlib import Path

from vanilla_parity import BASE, VERSION, capture_metadata, classify, compare_live, load, mob_cases, overview
from vanilla_live import observations_from_log


def load_capture(directory):
    recording = directory / 'live.json'
    capture = load(recording)
    log_name = capture.get('log', 'live.log')
    if not isinstance(log_name, str):
        raise ValueError('invalid Vanilla capture log path')
    log_path = Path(log_name)
    if log_path.is_absolute() or '..' in log_path.parts:
        raise ValueError('invalid Vanilla capture log path')
    log = directory / log_path
    if not log.is_file():
        raise ValueError('missing Vanilla capture log in artifact')
    if observations_from_log(log.read_text(encoding='utf8')) != capture['observations']:
        raise ValueError('Vanilla NBT JSON does not match captured server log')
    if capture.get('status') != 'captured' or capture.get('version') != VERSION:
        raise ValueError('invalid Vanilla capture status')
    capture_metadata(capture)
    return capture


def verify_statuses(section, expected):
    coverage = section['coverage']
    added = set(coverage.get('added', []))
    if coverage['previous'] is not None and (
            not added <= section['status'].keys() or len(added) != len(coverage['added'])
            or coverage['previous'] + len(added) != len(section['status'])):
        raise ValueError('inconsistent coverage delta')
    for key, status in section['status'].items():
        if expected[key] in ('match', 'resolved'):
            allowed = ('match', 'resolved')
        else:
            allowed = ('known', 'new', 'regression', 'changed', 'returned', 'persistent')
        if status not in allowed or (status == 'known' and expected[key] != 'known'):
            raise ValueError(f'inconsistent status: {key}')
        if status == 'regression' and (coverage['previous'] is None or key in added):
            raise ValueError(f'regression without previous coverage: {key}')


def verify(directory, sha):
    report = load(directory / 'report.json')
    if not sha or report.get('commit') != sha or report.get('version') != VERSION:
        raise ValueError('wrong commit or Minecraft version')
    statuses = report['status']
    if not isinstance(statuses, dict) or 'unverified' in statuses.values():
        raise ValueError('incomplete parity run')
    baseline = load(BASE)
    required = set(baseline['required']) | baseline['known'].keys() | set(baseline['fixed'])
    if not required <= statuses.keys() or statuses.keys() != report['observations'].keys():
        raise ValueError('missing observations')
    if Counter(statuses.values()) != report['counts']:
        raise ValueError('incorrect totals')
    coverage = report['coverage']
    if coverage['observed'] != len(statuses) or coverage.get('lost'):
        raise ValueError('incomplete coverage')
    verify_statuses(report, classify(report['observations'], baseline))
    inputs = []
    for key, oracle in mob_cases(inputs).items():
        if report['observations'][key][0] != oracle:
            raise ValueError(f'wrong reference: {key}')
    summary = (directory / 'summary.md').read_text(encoding='utf8')
    if inputs != report['mob_inputs'] or '- mob:' not in summary:
        raise ValueError('missing mob scenarios')
    if report['optional']['mob_nbt'] != 'compared' or '### Vanilla mob NBT' not in summary:
        raise ValueError('missing Vanilla NBT comparison')
    live = report['live']
    capture = load_capture(directory)
    capture_source = 'fresh capture' if capture.get('server_sha256') else 'saved recording'
    if live.get('capture_source') != capture_source or f'### Vanilla mob NBT ({capture_source})' not in summary:
        raise ValueError('Vanilla capture provenance differs from report')
    expected = compare_live(capture, report['observations'], baseline, {})
    if live['initial'] != expected['initial'] or live['observations'] != expected['observations']:
        raise ValueError('incorrect Vanilla NBT observations')
    if (live['status'].keys() != live['observations'].keys() or 'unverified' in live['status'].values()
            or Counter(live['status'].values()) != live['counts']):
        raise ValueError('incomplete Vanilla NBT results')
    if live['coverage']['observed'] != len(live['observations']) or live['coverage'].get('lost'):
        raise ValueError('incomplete Vanilla NBT coverage')
    verify_statuses(live, expected['status'])
    if '\n'.join(overview(report)) not in summary:
        raise ValueError('summary overview differs from report')
    capture_digest = capture.get('server_sha256', capture.get('server', {}).get('sha256'))
    if live.get('server_sha256') != capture_digest:
        raise ValueError('Vanilla server digest differs from captured artifact')
    capture_java = capture.get('java', capture.get('runtime', {}).get('java'))
    if live.get('java') != capture_java:
        raise ValueError('Vanilla Java runtime differs from captured artifact')
    previous = report.get('previous_commit') or 'none'
    return (f'Artifact verified: {sha}, {len(statuses)} observations, {len(inputs)} mob scenarios, '
            f"{len(live['status'])} NBT comparisons. Previous: {previous}, "
            f"coverage: {coverage['previous']} -> {coverage['observed']}, "
            f"regressions: {report['counts'].get('regression', 0)} static, "
            f"{live['counts'].get('regression', 0)} NBT.")


if __name__ == '__main__':
    print(verify(Path(sys.argv[1]), sys.argv[2]))
