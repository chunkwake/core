"""Проверяет скачанный из Actions отчёт независимо от результата сравнения."""

import sys
from collections import Counter
from pathlib import Path

from vanilla_parity import BASE, VERSION, capture_metadata, classify, compare_live, load, mob_cases, overview
from vanilla_live import observations_from_log
import parity_suite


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


def verify_history(report, history, baseline, capture):
    if history.get('version') != VERSION or not history.get('commit'):
        raise ValueError('invalid previous snapshot')
    for section, prior in ((report, history), (report['live'], history['live'])):
        if section.get('previous_commit') != prior.get('commit') or prior.get('commit') != history['commit']:
            raise ValueError('wrong previous commit')
        keys = set(prior['coverage'])
        added = sorted(section['observations'].keys() - keys)
        coverage = section['coverage']
        if (not keys or len(keys) != len(prior['coverage']) or not keys <= section['observations'].keys()
                or coverage['previous'] != len(keys) or coverage['added'] != added
                or not prior['cases'].keys() <= keys):
            raise ValueError('coverage differs from previous snapshot')
    expected = classify(report['observations'], baseline, history['cases'], history['coverage'])
    if expected != report['status']:
        raise ValueError('static statuses differ from history replay')
    live = compare_live(capture, report['observations'], baseline, history['live'])
    if live['status'] != report['live']['status']:
        raise ValueError('NBT statuses differ from history replay')


def verify_scenarios(directory, report, required):
    suite = load(directory / 'scenarios/report.json')
    previous = report['observations'].keys() - set(report['coverage'].get('added', [])) \
        if report['coverage']['previous'] is not None else ()
    expected = parity_suite.summarize(report['observations'], report['status'], suite['stimuli'], previous)
    parity_suite.validate_coverage(expected, required)
    if suite != expected:
        raise ValueError('scenario report differs from static observations')
    if (directory / 'scenarios/index.html').read_text(encoding='utf8') != parity_suite.dashboard(suite):
        raise ValueError('scenario dashboard differs from report')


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
    if 'required_suite' in baseline:
        verify_scenarios(directory, report, baseline['required_suite'])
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
    snapshot = directory / 'previous.json'
    if snapshot.exists() or any(section['coverage']['previous'] is not None or section.get('previous_commit')
                                for section in (report, live)):
        if not snapshot.is_file():
            raise ValueError('missing previous snapshot')
        verify_history(report, load(snapshot), baseline, capture)
        previous = report['previous_commit'] + ' (replayed)'
        regressions = f"{report['counts'].get('regression', 0)} static, {live['counts'].get('regression', 0)} NBT"
    else:
        previous = 'none'
        regressions = 'no history'
    return (f'Artifact verified: {sha}, {len(statuses)} observations, {len(inputs)} mob scenarios, '
            f"{len(live['status'])} NBT comparisons. Previous: {previous}, "
            f"coverage: {coverage['previous']} -> {coverage['observed']}, "
            f"NBT: {live['coverage']['previous']} -> {len(live['status'])}, "
            f"known: {report['counts'].get('known', 0)} static, {live['counts'].get('known', 0)} NBT, "
            f"regressions: {regressions}.")


if __name__ == '__main__':
    print(verify(Path(sys.argv[1]), sys.argv[2]))
