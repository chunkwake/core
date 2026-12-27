import json
import os
import shutil
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import vanilla_parity as parity
import vanilla_live
import parity_regions
import parity_suite
import verify_parity_report


class ParityTest(unittest.TestCase):
    def test_scenario_focus_validates_shared_output(self):
        prefix = 'attributes/minecraft:bee/'
        expected = {prefix + field: 1. for field in parity_suite.FIELDS}
        stimuli = dict.fromkeys(expected, 'attributes')
        output = 'attributes/minecraft:bee 0.7,1,1,1,1\nspecies minecraft:bee\n'
        with patch.object(parity_suite, 'generate', return_value=(expected, stimuli)), \
                patch.object(parity_suite.subprocess, 'check_output', return_value=output) as probe:
            checks, _ = parity_suite.observe(None, Path('unused'), [], prefix + 'width')
            self.assertEqual(checks, {prefix + 'width': [1., .7]})
            self.assertEqual(probe.call_args.kwargs['input'], 'attributes\n')
            probe.return_value = output.replace('0.7,1,', '0.7,nan,')
            with self.assertRaisesRegex(ValueError, 'invalid attribute'):
                parity_suite.observe(None, Path('unused'), [], prefix + 'width')
            with self.assertRaisesRegex(ValueError, 'no matching'):
                parity_suite.observe(None, Path('unused'), [], 'attributes/minecraft:be')

    def test_motion_boundary_and_return(self):
        key = 'motion/down/40'
        base = parity.load(parity.BASE)
        vanilla, actual = base['known'][key]
        checks = {key: [vanilla, actual]}
        self.assertEqual(parity.classify(checks, base)[key], 'known')
        corrected = dict(actual, y=vanilla['y'] + 9e-6)
        self.assertEqual(parity.classify({key: [vanilla, corrected]}, base)[key], 'resolved')
        self.assertFalse(parity_suite.equal(key, vanilla, dict(corrected, expired=True)))
        self.assertEqual(parity.classify(checks, base, {key: 'fixed'})[key], 'returned')
        self.assertEqual(parity.classify(checks, base, {}, [key])[key], 'regression')

    def test_scenario_artifact_and_coverage(self):
        checks = {'cook/test/10': ['a', 'b'], 'cook/test/2': ['a', 'b'], 'fluid/0': ['a', 'a']}
        statuses = dict.fromkeys(checks, 'new')
        report = dict(observations=checks, status=statuses, coverage=dict(previous=1, added=['cook/test/10', 'fluid/0']))
        suite = parity_suite.summarize(checks, statuses, dict.fromkeys(checks, 'cook <test>'), ['cook/test/2'])
        self.assertEqual(suite['first_sampled_divergence'], {'cook/test': 2})
        self.assertEqual(suite['added'], ['cook/test/10'])
        with tempfile.TemporaryDirectory() as tmp:
            directory = Path(tmp)
            parity_suite.write_report(directory / 'scenarios', suite)
            verify_parity_report.verify_scenarios(directory, report, {'cook': 2})
            with self.assertRaisesRegex(ValueError, 'incomplete scenario coverage'):
                verify_parity_report.verify_scenarios(directory, report, {'cook': 3})
            page = directory / 'scenarios/index.html'
            self.assertIn('cook &lt;test&gt;', page.read_text(encoding='utf8'))
            page.write_text('stale')
            with self.assertRaisesRegex(ValueError, 'dashboard'):
                verify_parity_report.verify_scenarios(directory, report, {'cook': 2})

    def test_capture_replays_server_batches(self):
        directory = Path(__file__).resolve().parents[1] / 'benchmarks'
        recording = parity.load(directory / 'vanilla-live-26.4.1.json')
        text = (directory / recording['log']).read_text(encoding='utf8')
        batches = iter(text.split('CW_BATCH_END')[:-1])
        self.assertEqual(vanilla_live.capture(lambda commands: next(batches)), recording['observations'])
        self.assertIsNone(next(batches, None))

    def test_nbt_cannot_cross_selector_boundaries(self):
        lines = (Path(__file__).resolve().parents[1] / 'benchmarks/vanilla-live-26.4.1.txt').read_text(
            encoding='utf8').splitlines(keepends=True)
        first = next(i for i, line in enumerate(lines) if 'Cow has the following entity data:' in line)
        # Move a selector, preserving the complete ordered list of NBT values.
        lines[first + 1], lines[first + 2] = lines[first + 2], lines[first + 1]
        with self.assertRaisesRegex(ValueError, 'missing vanilla NBT for cow/grow'):
            vanilla_live.observations_from_log(''.join(lines))

    def test_live_vanilla_recording_compares_rust_trace(self):
        recording = parity.load(Path(__file__).resolve().parents[1] / 'benchmarks/vanilla-live-26.4.1.json')
        root = Path(__file__).resolve().parents[1]
        text = (root / 'benchmarks' / recording['log']).read_text(encoding='utf8')
        log_observations = vanilla_live.observations_from_log(text)
        self.assertEqual(log_observations, recording['observations'])
        lines = text.splitlines(keepends=True)
        loaded = next(i for i, line in enumerate(lines) if line.rstrip().endswith('System chat: Test passed'))
        self.assertIn('CW_BATCH_END', lines[loaded + 1])
        retry = [lines[loaded].replace('Test passed', 'Test failed'), lines[loaded + 1]]
        retried_log = ''.join(lines[:loaded] + retry + lines[loaded:])
        self.assertEqual(vanilla_live.observations_from_log(retried_log), recording['observations'])
        with self.assertRaises(ValueError):
            vanilla_live.observations_from_log('truncated server output')
        tampered_log = text.replace(
            'Cow has the following entity data: -2', 'Endermite has the following entity data: -2', 1)
        with self.assertRaisesRegex(ValueError, 'missing vanilla NBT'):
            vanilla_live.observations_from_log(tampered_log)
        baseline = parity.load(parity.BASE)
        expected = parity.mob_cases([])
        checks = {key: [value, value] for key, value in expected.items()}
        for key, pair in baseline['known'].items():
            if key.startswith('mob/'):
                checks[key] = list(pair)
        result = parity.compare_live(recording, checks, baseline, {})
        self.assertEqual(len(recording['observations']), 27)
        self.assertEqual(len(result['observations']), 20)
        self.assertEqual(result['counts'], {'match': 17, 'known': 3})
        self.assertEqual(result['coverage'], {'observed': 20, 'previous': None})
        self.assertEqual(result['observations']['live/cow/cooldown_love/1'], ['1,0', '1,4'])
        self.assertEqual(result['observations']['live/endermite/expire/2'], ['removed', 'removed'])
        key = 'mob/cow/grow/1'
        checks[key] = [checks[key][0], '-5,true,0,false']
        result = parity.compare_live(recording, checks, baseline, {})
        live_key = 'live/cow/grow/1'
        self.assertEqual(result['status'][live_key], 'new')
        previous = {'coverage': sorted(result['observations']), 'cases': {}}
        regression = parity.compare_live(recording, checks, baseline, previous)
        self.assertEqual(regression['status'][live_key], 'regression')
        self.assertEqual(parity.exit_code(regression['counts']), 1)
        saved = parity.next_cases({}, result['status'], result['observations'])
        self.assertEqual(parity.compare_live(recording, checks, baseline, {'cases': saved})['status'][live_key], 'persistent')
        checks[key][1] = '-6,true,0,false'
        changed = parity.compare_live(recording, checks, baseline, {'cases': saved})
        self.assertEqual(changed['status'][live_key], 'changed')
        incomplete = dict(checks)
        incomplete.pop('mob/cow/grow/1')
        missing = parity.compare_live(recording, incomplete, baseline,
                                      {'cases': saved, 'coverage': sorted(result['observations'])})
        self.assertEqual(missing['status'][live_key], 'unverified')
        self.assertIn(live_key, missing['coverage']['lost'])

    def test_live_snapshot_is_atomic_with_static_report(self):
        root = Path(__file__).resolve().parents[1]
        recording = parity.load(root / 'benchmarks/vanilla-live-26.4.1.json')
        trace = parity.mob_cases([])
        baseline = dict(version='26.4.1', known={}, fixed=[], required=[])
        checks = {key: [value, value] for key, value in trace.items()}
        for key, pair in parity.load(parity.BASE)['known'].items():
            if key.startswith('mob/'):
                checks[key] = list(pair)
                baseline['known'][key] = list(pair)
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp) / 'baseline.json'
            base.write_text(json.dumps(baseline))
            history = Path(tmp) / 'history.json'
            reference_dir = Path(tmp) / 'reference'
            reference_dir.mkdir()
            reference = reference_dir / 'live.json'
            shutil.copy(root / 'benchmarks/vanilla-live-26.4.1.json', reference)
            shutil.copy(root / 'benchmarks/vanilla-live-26.4.1.txt', reference_dir / 'vanilla-live-26.4.1.txt')
            args = ['test', '--data', tmp, '--probe', 'unused', '--out', tmp,
                    '--history', str(history), '--live-reference', str(reference)]
            with patch('sys.argv', args), patch('builtins.print'), patch.dict(os.environ, {'GITHUB_SHA': 'unit-sha'}), \
                    patch.object(parity, 'BASE', base), patch.object(parity, 'observe', return_value=(checks, [], {})):
                self.assertEqual(parity.main(), 0)
                saved = parity.load(history)
                report = parity.load(Path(tmp) / 'report.json')
                self.assertEqual(saved['live']['coverage'], sorted(report['live']['observations']))
                self.assertEqual(len(saved['live']['cases']), 3)
                self.assertEqual(report['live']['server_sha256'], recording['server']['sha256'])
                self.assertEqual(report['live']['capture_source'], 'saved recording')
                self.assertIn('### Vanilla mob NBT (saved recording)', (Path(tmp) / 'summary.md').read_text())
                shutil.copy(reference, Path(tmp) / 'live.json')
                shutil.copy(reference_dir / recording['log'], Path(tmp) / recording['log'])
                with patch.object(verify_parity_report, 'BASE', base):
                    self.assertIn('Artifact verified: unit-sha', verify_parity_report.verify(Path(tmp), 'unit-sha'))
                    summary = Path(tmp) / 'summary.md'
                    original_summary = summary.read_text(encoding='utf8')
                    summary.write_text(original_summary.replace('| Static |', '| Other |'), encoding='utf8')
                    with self.assertRaisesRegex(ValueError, 'summary overview'):
                        verify_parity_report.verify(Path(tmp), 'unit-sha')
                    summary.write_text(original_summary, encoding='utf8')
                    with self.assertRaisesRegex(ValueError, 'wrong commit'):
                        verify_parity_report.verify(Path(tmp), 'other-sha')
                    artifact_report = parity.load(Path(tmp) / 'report.json')
                    artifact_report['coverage']['observed'] -= 1
                    (Path(tmp) / 'report.json').write_text(json.dumps(artifact_report), encoding='utf8')
                    with self.assertRaisesRegex(ValueError, 'incomplete coverage'):
                        verify_parity_report.verify(Path(tmp), 'unit-sha')
                    artifact_report['coverage']['observed'] += 1
                    artifact_report['live']['server_sha256'] = '0' * 64
                    (Path(tmp) / 'report.json').write_text(json.dumps(artifact_report), encoding='utf8')
                    with self.assertRaisesRegex(ValueError, 'server digest differs'):
                        verify_parity_report.verify(Path(tmp), 'unit-sha')
                    artifact_report['live']['server_sha256'] = recording['server']['sha256']
                    (Path(tmp) / 'report.json').write_text(json.dumps(artifact_report), encoding='utf8')
                    artifact_live = parity.load(Path(tmp) / 'live.json')
                    artifact_live['observations']['live/cow/grow/1'] = '999,999'
                    (Path(tmp) / 'live.json').write_text(json.dumps(artifact_live), encoding='utf8')
                    with self.assertRaisesRegex(ValueError, 'does not match captured server log'):
                        verify_parity_report.verify(Path(tmp), 'unit-sha')
                    shutil.copy(reference, Path(tmp) / 'live.json')
                before = history.read_bytes()

                original = json.loads(reference.read_text(encoding='utf8'))
                original_log = (reference_dir / original['log']).read_text(encoding='utf8')
                for name, mutate, log_text in [
                    ('wrong-version', lambda data: data.update(version='other'), original_log),
                    ('missing-digest', lambda data: data.pop('server'), original_log),
                    ('invalid-runtime', lambda data: data['runtime'].update(java=' '), original_log),
                    ('missing-key', lambda data: data['observations'].pop('live/cow/grow/1'), original_log),
                    ('corrupt-log', lambda data: None, original_log.replace(
                        'Cow has the following entity data: -2', 'Endermite has the following entity data: -2', 1)),
                ]:
                    case_dir = Path(tmp) / name
                    case_dir.mkdir()
                    changed = json.loads(json.dumps(original))
                    mutate(changed)
                    case_ref = case_dir / 'live.json'
                    case_ref.write_text(json.dumps(changed), encoding='utf8')
                    (case_dir / original['log']).write_text(log_text, encoding='utf8')
                    args[args.index('--live-reference') + 1] = str(case_ref)
                    self.assertEqual(parity.main(), 2, name)
                    bad = parity.load(Path(tmp) / 'report.json')['live']
                    self.assertEqual(bad['status'], 'unverified', name)
                    self.assertEqual(history.read_bytes(), before, name)

                fresh_dir = Path(tmp) / 'fresh'
                fresh_dir.mkdir()
                fresh_capture = json.loads(json.dumps(original))
                fresh_capture['server_sha256'] = fresh_capture['server']['sha256']
                fresh_capture['java'] = fresh_capture['runtime']['java']
                fresh_capture['log'] = 'live.log'
                fresh_capture.pop('server')
                fresh_capture.pop('runtime')
                fresh_ref = fresh_dir / 'live.json'
                fresh_ref.write_text(json.dumps(fresh_capture), encoding='utf8')
                (fresh_dir / 'live.log').write_text(original_log, encoding='utf8')
                args[args.index('--live-reference') + 1] = str(fresh_ref)
                shutil.copy(history, Path(tmp) / 'previous.json')
                self.assertEqual(parity.main(), 0)
                fresh_report = parity.load(Path(tmp) / 'report.json')
                self.assertEqual(fresh_report['live']['capture_source'], 'fresh capture')
                self.assertIn('### Vanilla mob NBT (fresh capture)',
                              (Path(tmp) / 'summary.md').read_text(encoding='utf8'))
                shutil.copy(fresh_ref, Path(tmp) / 'live.json')
                shutil.copy(fresh_dir / 'live.log', Path(tmp) / 'live.log')
                with patch.object(verify_parity_report, 'BASE', base):
                    self.assertIn('Artifact verified: unit-sha',
                                  verify_parity_report.verify(Path(tmp), 'unit-sha'))

                args[args.index('--live-reference') + 1] = str(reference)
                checks.pop('mob/cow/grow/1')
                self.assertEqual(parity.main(), 2)
                live_report = parity.load(Path(tmp) / 'report.json')['live']
                self.assertEqual(live_report['status']['live/cow/grow/1'], 'unverified')
                self.assertEqual(history.read_bytes(), before)

    def test_artifact_replays_previous_snapshot(self):
        root = Path(__file__).resolve().parents[1]
        trace = parity.mob_cases([])
        checks = {key: [value, value] for key, value in trace.items()}
        key = 'mob/cow/cooldown_love/1'
        pair = parity.load(parity.BASE)['known'][key]
        checks[key] = pair
        with tempfile.TemporaryDirectory() as tmp:
            directory = Path(tmp)
            base = directory / 'baseline.json'
            base.write_text(json.dumps(dict(version=parity.VERSION, known={key: pair}, fixed=[], required=[])))
            reference = directory / 'live.json'
            shutil.copy(root / 'benchmarks/vanilla-live-26.4.1.json', reference)
            shutil.copy(root / 'benchmarks/vanilla-live-26.4.1.txt', directory)
            history = directory / 'last.json'
            snapshot = directory / 'previous.json'
            args = ['test', '--data', tmp, '--probe', 'unused', '--out', tmp,
                    '--history', str(history), '--live-reference', str(reference)]
            with patch('sys.argv', args), patch('builtins.print'), patch.object(parity, 'BASE', base), \
                    patch.object(verify_parity_report, 'BASE', base), patch.dict(os.environ, GITHUB_SHA='first'), \
                    patch.object(parity, 'observe', return_value=(checks, [], {})):
                self.assertEqual(parity.main(), 0)
                self.assertIn('no history', verify_parity_report.verify(directory, 'first'))
                saved = parity.load(history)
                os.environ['GITHUB_SHA'] = 'second'
                self.assertEqual(parity.main(), 0)
                with self.assertRaisesRegex(ValueError, 'missing previous snapshot'):
                    verify_parity_report.verify(directory, 'second')
                snapshot.write_text(json.dumps(saved))
                self.assertIn('Previous: first (replayed)', verify_parity_report.verify(directory, 'second'))
                for reason, change in [
                    ('wrong previous commit', lambda h: h.update(commit='other')),
                    ('coverage differs', lambda h: h['coverage'].append('missing')),
                    ('static statuses differ', lambda h: h['cases'].pop(key)),
                    ('NBT statuses differ', lambda h: h['live']['cases'].clear()),
                ]:
                    altered = json.loads(json.dumps(saved))
                    change(altered)
                    snapshot.write_text(json.dumps(altered))
                    with self.assertRaisesRegex(ValueError, reason):
                        verify_parity_report.verify(directory, 'second')
                shutil.copy(history, snapshot)
                checks['mob/cow/grow/1'][1] = '-5,true,0,false'
                os.environ['GITHUB_SHA'] = 'third'
                self.assertEqual(parity.main(), 1)
                self.assertIn('regressions: 1 static, 1 NBT', verify_parity_report.verify(directory, 'third'))

    def test_action_artifact_layout_replays_saved_live_log(self):
        root = Path(__file__).resolve().parents[1]
        with tempfile.TemporaryDirectory() as tmp:
            artifact = Path(tmp)
            shutil.copy(root / 'benchmarks/vanilla-live-26.4.1.json', artifact / 'live.json')
            shutil.copy(root / 'benchmarks/vanilla-live-26.4.1.txt', artifact / 'vanilla-live-26.4.1.txt')
            capture = verify_parity_report.load_capture(artifact)
            self.assertEqual(capture['observations'], parity.load(artifact / 'live.json')['observations'])
            fresh = dict(capture, server_sha256=capture['server']['sha256'], java='test java')
            (artifact / 'live.json').write_text(json.dumps(fresh), encoding='utf8')
            self.assertEqual(verify_parity_report.load_capture(artifact)['server_sha256'], capture['server']['sha256'])
            (artifact / 'live.json').write_text(json.dumps(dict(capture, log='../escape.txt')), encoding='utf8')
            with self.assertRaisesRegex(ValueError, 'invalid Vanilla capture log path'):
                verify_parity_report.load_capture(artifact)
            tampered = dict(capture)
            tampered['observations'] = dict(capture['observations'], **{'live/cow/grow/1': '999,999'})
            (artifact / 'live.json').write_text(json.dumps(tampered), encoding='utf8')
            with self.assertRaisesRegex(ValueError, 'does not match captured server log'):
                verify_parity_report.load_capture(artifact)
            (artifact / 'live.json').write_text(json.dumps(capture), encoding='utf8')
            (artifact / capture['log']).unlink()
            with self.assertRaisesRegex(ValueError, 'missing Vanilla capture log'):
                verify_parity_report.load_capture(artifact)
            (artifact / 'live.json').unlink()
            with self.assertRaises(FileNotFoundError):
                verify_parity_report.load_capture(artifact)

    def test_resolved_live_trace_stays_fixed_then_returns(self):
        baseline = dict(version='26.4.1', known={'k': [1, 2]}, fixed=[])
        checks = {'k': [1, 1]}
        status = parity.classify(checks, baseline)
        self.assertEqual(status['k'], 'resolved')
        saved = parity.next_cases({}, status, checks)
        self.assertEqual(parity.classify(checks, baseline, saved)['k'], 'match')
        mismatch = {'k': [1, 2]}
        status = parity.classify(mismatch, baseline, saved)
        self.assertEqual(status['k'], 'returned')
        saved = parity.next_cases(saved, status, mismatch)
        self.assertEqual(parity.classify(mismatch, baseline, saved)['k'], 'persistent')

    def test_live_known_difference_resolves_and_returns(self):
        root = Path(__file__).resolve().parents[1]
        capture = parity.load(root / 'benchmarks/vanilla-live-26.4.1.json')
        baseline = parity.load(parity.BASE)
        expected = parity.mob_cases([])
        checks = {key: [value, value] for key, value in expected.items()}
        for key, pair in baseline['known'].items():
            if key.startswith('mob/'):
                checks[key] = pair
        changed_key = 'mob/cow/cooldown_love/1'
        live_key = 'live/cow/cooldown_love/1'
        known = parity.compare_live(capture, checks, baseline, {})
        self.assertEqual(known['status'][live_key], 'known')
        saved = parity.next_cases({}, known['status'], known['observations'])
        checks[changed_key] = [expected[changed_key]] * 2
        resolved = parity.compare_live(capture, checks, baseline, {'cases': saved})
        self.assertEqual(resolved['status'][live_key], 'resolved')
        saved = parity.next_cases(saved, resolved['status'], resolved['observations'])
        fixed = parity.compare_live(capture, checks, baseline, {'cases': saved})
        self.assertEqual(fixed['status'][live_key], 'match')
        saved = parity.next_cases(saved, fixed['status'], fixed['observations'])
        checks[changed_key] = list(baseline['known'][changed_key])
        returned = parity.compare_live(capture, checks, baseline, {'cases': saved})
        self.assertEqual(returned['status'][live_key], 'returned')
        saved = parity.next_cases(saved, returned['status'], returned['observations'])
        self.assertEqual(parity.compare_live(capture, checks, baseline, {'cases': saved})['status'][live_key],
                         'persistent')

    def test_live_history_transitions_persist_across_runs(self):
        root = Path(__file__).resolve().parents[1]
        capture = parity.load(root / 'benchmarks/vanilla-live-26.4.1.json')
        key = 'mob/cow/cooldown_love/1'
        live_key = 'live/cow/cooldown_love/1'
        baseline = dict(version='26.4.1', required=[], fixed=[], known={key: list(parity.load(parity.BASE)['known'][key])})
        expected = parity.mob_cases([])
        checks = {case: [value, value] for case, value in expected.items()}
        checks[key][1] = baseline['known'][key][1]
        with tempfile.TemporaryDirectory() as tmp:
            tmp = Path(tmp)
            base = tmp / 'baseline.json'
            base.write_text(json.dumps(baseline), encoding='utf8')
            reference_dir = tmp / 'reference'
            reference_dir.mkdir()
            reference = reference_dir / 'live.json'
            shutil.copy(root / 'benchmarks/vanilla-live-26.4.1.json', reference)
            shutil.copy(root / 'benchmarks/vanilla-live-26.4.1.txt', reference_dir / capture['log'])
            history = tmp / 'history.json'
            args = ['test', '--data', str(tmp), '--probe', 'unused', '--out', str(tmp),
                    '--history', str(history), '--live-reference', str(reference)]
            cases = [
                ('known', 0, baseline['known'][key][1]),
                ('resolved', 0, expected[key]),
                ('match', 0, expected[key]),
                ('returned', 1, baseline['known'][key][1]),
                ('persistent', 1, baseline['known'][key][1]),
            ]
            with patch('sys.argv', args), patch('builtins.print'), patch.object(parity, 'BASE', base), \
                    patch.object(parity, 'observe', side_effect=lambda *_: (checks, [], {})):
                for status, code, actual in cases:
                    checks[key][1] = actual
                    self.assertEqual(parity.main(), code, status)
                    report = parity.load(tmp / 'report.json')
                    self.assertEqual(report['live']['status'][live_key], status)
                    self.assertEqual(parity.load(history)['live']['cases'][live_key],
                                      'fixed' if status in ('resolved', 'match') else
                                      {'returned': report['live']['observations'][live_key]}
                                      if status in ('returned', 'persistent') else
                                      report['live']['observations'][live_key])

    def test_previous_match_regresses_while_new_case_differs(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            history = root / 'last.json'
            base = root / 'base.json'
            base.write_text(json.dumps(dict(version='26.4.1', known={}, fixed=[])))
            args = ['test', '--data', tmp, '--probe', 'unused', '--out', tmp, '--history', str(history)]
            checks = {'old': [1, 1]}
            with patch('sys.argv', args), patch('builtins.print'), patch.object(parity, 'BASE', base), \
                    patch.object(parity, 'observe', return_value=(checks, [], {})):
                self.assertEqual(parity.main(), 0)
                self.assertIn('| Static | 1 | 0 | no history |', (root / 'summary.md').read_text(encoding='utf8'))
                checks.update(old=[1, 2], added=[1, 2])
                self.assertEqual(parity.main(), 1)
                self.assertEqual(parity.load(root / 'report.json')['status'],
                                 {'old': 'regression', 'added': 'new'})
                summary = (root / 'summary.md').read_text(encoding='utf8')
                self.assertIn('regression `old`', summary)
                self.assertIn('| Static | 0 | 2 | 1 | 0 | 0 |', summary)
                self.assertIn('| Vanilla NBT | — | — | — | — | unverified |', summary)
                self.assertEqual(parity.main(), 1)
                self.assertEqual(parity.load(root / 'report.json')['counts'], {'persistent': 2})

    def test_artifact_requires_evidence_for_regression(self):
        section = {'status': {'k': 'regression'}, 'coverage': {'previous': 0, 'added': ['k']}}
        with self.assertRaisesRegex(ValueError, 'without previous coverage'):
            verify_parity_report.verify_statuses(section, {'k': 'new'})
        section['coverage'] = {'previous': 1, 'added': []}
        with self.assertRaisesRegex(ValueError, 'inconsistent status'):
            verify_parity_report.verify_statuses(section, {'k': 'match'})
        verify_parity_report.verify_statuses(section, {'k': 'new'})

    def test_optional_match_lost_despite_same_total(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            history = root / 'last.json'
            base = root / 'base.json'
            base.write_text(json.dumps(dict(version='26.4.1', known={}, fixed=[])))
            args = ['test', '--data', tmp, '--probe', 'unused', '--out', tmp, '--history', str(history)]

            def run(keys, code):
                checks = {key: [1, 1] for key in keys}
                with patch.object(parity, 'observe', return_value=(checks, [], {})):
                    self.assertEqual(parity.main(), code)
                return parity.load(root / 'report.json')

            with patch('sys.argv', args), patch('builtins.print'), patch.object(parity, 'BASE', base):
                first = run(['a', 'b'], 0)
                self.assertIsNone(first['coverage']['previous'])
                before = history.read_bytes()
                missing = run(['a', 'c'], 2)
                self.assertEqual(missing['coverage']['lost'], ['b'])
                self.assertEqual(missing['coverage']['added'], ['c'])
                self.assertEqual(missing['status']['b'], 'unverified')
                self.assertNotIn('b', missing['observations'])
                self.assertIn('lost: 1, added: 1', (root / 'summary.md').read_text())
                self.assertEqual(history.read_bytes(), before)
                restored = run(['a', 'b', 'c'], 0)
                self.assertEqual(restored['coverage']['added'], ['c'])
                self.assertEqual(run(['a', 'b'], 2)['coverage']['lost'], ['c'])

    def test_legacy_history_acquires_coverage(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            history = root / 'last.json'
            history.write_text(json.dumps(dict(version='26.4.1', cases={'old': [1, 2]})))
            base = root / 'base.json'
            base.write_text(json.dumps(dict(version='26.4.1', known={}, fixed=[])))
            args = ['test', '--data', tmp, '--probe', 'unused', '--out', tmp, '--history', str(history)]
            checks = {'old': [1, 2], 'optional': [1, 1]}
            with patch('sys.argv', args), patch('builtins.print'), patch.object(parity, 'BASE', base), \
                    patch.object(parity, 'observe', return_value=(checks, [], {})):
                self.assertEqual(parity.main(), 1)
                self.assertEqual(parity.load(history)['coverage'], ['old', 'optional'])
                del checks['optional']
                self.assertEqual(parity.main(), 2)
                self.assertEqual(parity.load(root / 'report.json')['status']['old'], 'persistent')

    def test_previous_complete_pair_and_return(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            history = root / 'last.json'
            args = ['test', '--data', tmp, '--probe', 'unused', '--out', tmp, '--history', str(history)]
            base = root / 'base.json'
            base.write_text(json.dumps(dict(version='26.4.1', known={}, fixed=[], required=['case'])))
            runs = [(2, 'new', 1), (2, 'persistent', 1), (None, 'unverified', 2),
                    (3, 'changed', 1), (3, 'persistent', 1), (1, 'resolved', 0),
                    (1, 'match', 0), (2, 'returned', 1), (2, 'persistent', 1)]
            with patch('sys.argv', args), patch('builtins.print'), patch.object(parity, 'BASE', base):
                for value, status, code in runs:
                    checks = {} if value is None else {'case': [1, value]}
                    before = history.read_bytes() if history.exists() else None
                    with patch.object(parity, 'observe', return_value=(checks, [], {})):
                        self.assertEqual(parity.main(), code)
                    report = parity.load(root / 'report.json')
                    self.assertEqual(report['status']['case'], status)
                    self.assertIn(f'{status}: 1', (root / 'summary.md').read_text())
                    if status == 'changed':
                        self.assertEqual(report['previous_observations']['case'], [1, 2])
                    if code == 2:
                        self.assertEqual(history.read_bytes(), before)

    def test_acceptance_and_legacy_history(self):
        base = dict(version='26.4.1', known={'a': [1, 2]}, fixed=[])
        checks = {'a': [1, 2]}
        self.assertEqual(parity.classify(checks, base, {'a': [1, 2]})['a'], 'known')
        self.assertEqual(parity.classify(checks, base, {'a': 'different'})['a'], 'known')
        self.assertEqual(parity.classify({'a': [1, 3]}, base, {'a': [1, 3]})['a'], 'persistent')

    def test_mob_trace_history(self):
        baseline = parity.load(parity.BASE)
        trace = parity.mob_cases([])
        checks = {key: [value, value] for key, value in trace.items()}
        key = 'mob/cow/grow/2'
        checks[key][1] = '-1,true,0,false'
        self.assertEqual(parity.classify(checks, baseline)[key], 'new')
        del checks[key]
        self.assertEqual(parity.classify(checks, baseline)[key], 'unverified')

    def test_automatic_history_survives_incomplete_run(self):
        baseline = dict(version='26.4.1', known={'a': [1, 2]}, fixed=[], required=[])
        with tempfile.TemporaryDirectory() as tmp:
            history = Path(tmp) / 'last.json'
            args = ['test', '--data', tmp, '--probe', 'unused', '--out', tmp, '--history', str(history)]
            base = Path(tmp) / 'base.json'
            base.write_text(json.dumps(baseline))
            with patch('sys.argv', args), patch('builtins.print'), patch.object(parity, 'BASE', base):
                for checks, code, status in [({'a': [1, 1]}, 0, 'resolved'), ({}, 2, 'unverified'),
                                              ({'a': [1, 2]}, 1, 'returned'),
                                              ({'a': [1, 2]}, 1, 'persistent')]:
                    with patch.object(parity, 'observe', return_value=(checks, [], {})):
                        self.assertEqual(parity.main(), code)
                    self.assertEqual(json.loads((Path(tmp) / 'report.json').read_text())['status']['a'], status)
            self.assertEqual(json.loads(base.read_text()), baseline)

    def test_real_regions_log(self):
        path = Path(__file__).resolve().parents[1] / 'benchmarks/vanilla-regions-26.3-12345.txt'
        report = parity_regions.parse(path.read_text(encoding='utf-8'), 0)
        self.assertEqual(report['status'], 'different')
        self.assertEqual((report['chunks'], report['block_differences'], report['biome_differences']), (4, 1933, 0))
        self.assertEqual(report['top_pairs'][0], dict(count=398, chunkwake='deepslate[axis=y]', vanilla='clay'))
        self.assertEqual(len(report['top_pairs']), 30)

    def test_region_history_estimates_same_build_noise(self):
        with tempfile.TemporaryDirectory() as tmp:
            history = Path(tmp) / 'regions.json'
            scope = dict(version='26.4.1', seed=12345, radius=1, chunks=4)
            first = dict(scope, status='different', block_differences=1933, biome_differences=0,
                         commit='build-a', sample_id='100-1')
            second = dict(scope, status='different', block_differences=1900, biome_differences=1,
                          commit='build-a', sample_id='100-2')
            parity_regions.track(first, history)
            before = history.read_bytes()
            with self.assertRaisesRegex(ValueError, 'duplicate region sample'):
                parity_regions.track(dict(first), history)
            with self.assertRaisesRegex(ValueError, 'requires a sample ID'):
                parity_regions.track(dict(first, sample_id=None), history)
            self.assertEqual(history.read_bytes(), before)
            parity_regions.track(second, history)
            self.assertEqual(second['block_differences_delta'], -33)
            self.assertEqual(second['block_differences_prior_range'], [1933, 1933])
            self.assertEqual(second['noise'], {'block_differences': 33, 'biome_differences': 1})
            later_build = dict(scope, status='different', block_differences=1750,
                               biome_differences=0, commit='build-b', sample_id='101-1')
            parity_regions.track(later_build, history)
            self.assertEqual(later_build['block_differences_delta'], -150)
            self.assertEqual(later_build['block_differences_prior_range'], [1900, 1933])
            self.assertEqual(later_build['noise'], 'unverified')
            before = history.read_bytes()
            with self.assertRaises(ValueError):
                parity_regions.track(dict(second, seed=7), history)
            parity_regions.track(dict(scope, status='unverified'), history)
            self.assertEqual(history.read_bytes(), before)

    def test_regions_requires_full_window_and_success(self):
        log = 'блоков расходится 0 в 4 чанках, клеток биомов 0\n'
        self.assertEqual(parity_regions.parse(log, 0)['status'], 'match')
        self.assertEqual(parity_regions.parse(log.replace('биомов 0', 'биомов 1'), 0)['status'], 'different')
        for text, code in [('', 0), (log, 1), (log * 2, 0), (log.replace('4', '3'), 0)]:
            self.assertEqual(parity_regions.parse(text, code)['status'], 'unverified')

    def test_motion_tolerance(self):
        base = dict(version='26.4.1', known={}, fixed=[])
        result = parity.classify({'air/drop/1': [[1.], [1.0000001]], 'air/drop/5': [[1.], [0.99]]}, base)
        self.assertEqual(result, {'air/drop/1': 'match', 'air/drop/5': 'new'})

    def test_same_total_can_hide_regression(self):
        baseline = dict(version='26.4.1', known={'a': [1, 2], 'b': [2, 3]}, fixed=['c'])
        checks = {'a': [1, 1], 'b': [2, 4], 'c': [3, 2]}
        self.assertEqual(parity.classify(checks, baseline),
                         {'a': 'resolved', 'b': 'changed', 'c': 'returned'})

    def test_missing_is_not_fixed(self):
        baseline = dict(version='26.4.1', known={'a': [1, 2]}, fixed=['c'], required=['b'])
        self.assertEqual(parity.classify({'d': [3, 2]}, baseline),
                         {'a': 'unverified', 'b': 'unverified', 'c': 'unverified', 'd': 'new'})

    def test_no_cache_replaces_old_success(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / 'report.json'
            path.write_text('{"status":"match"}')
            args = ['test', '--data', tmp, '--probe', 'unused', '--out', tmp]
            with patch('sys.argv', args), patch('builtins.print'):
                self.assertEqual(parity.main(), 2)
            self.assertEqual(json.loads(path.read_text())['status'], 'unverified')

    def test_resolved_then_returned(self):
        baseline = dict(version='26.4.1', known={'a': [1, 2]}, fixed=[], required=[])
        with tempfile.TemporaryDirectory() as tmp:
            args = ['test', '--data', tmp, '--probe', 'unused', '--out', tmp]
            with patch('sys.argv', args), patch('builtins.print'), \
                    patch.object(parity, 'load', return_value=baseline), \
                    patch.object(parity, 'observe', return_value=({'a': [1, 1]}, [], {})):
                self.assertEqual(parity.main(), 0)
            proposal = json.loads((Path(tmp) / 'report.json').read_text())['proposed_baseline']
            self.assertEqual(parity.classify({'a': [1, 2]}, proposal), {'a': 'returned'})
