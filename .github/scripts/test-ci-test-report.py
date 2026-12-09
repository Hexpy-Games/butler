#!/usr/bin/env python3
"""Exercise the CI test report parser and Markdown table."""
import importlib.util
from pathlib import Path
import unittest

spec = importlib.util.spec_from_file_location('ci_test_report', Path(__file__).with_name('ci-test-report.py'))
report = importlib.util.module_from_spec(spec)
spec.loader.exec_module(report)


class TestReport(unittest.TestCase):
    # test-category: pure-logic
    def test_parse_nextest_reports_failed_and_flaky_after_summary(self):
        log = (
            '\x1b[32;1m        PASS\x1b[0m [   0.006s] (1/3) \x1b[35;1mci-report-capture\x1b[0m \x1b[34;1mpasses\x1b[0m\n'
            '\x1b[33;1m  TRY 2 PASS\x1b[0m [   0.005s] (2/3) \x1b[35;1mci-report-capture\x1b[0m \x1b[34;1mflaky\x1b[0m\n'
            '────────────\n'
            '\x1b[31;1m     Summary\x1b[0m [   0.018s] \x1b[1m3\x1b[0m tests run: \x1b[1m2\x1b[0m \x1b[32;1mpassed\x1b[0m '
            '(\x1b[1m1\x1b[0m \x1b[33;1mflaky\x1b[0m), \x1b[1m1\x1b[0m \x1b[31;1mfailed\x1b[0m, \x1b[1m0\x1b[0m \x1b[33;1mskipped\x1b[0m\n'
            '\x1b[33;1m   FLAKY 2/3\x1b[0m [   0.005s] (2/3) \x1b[35;1mci-report-capture\x1b[0m \x1b[34;1mflaky\x1b[0m\n'
            '\x1b[31;1m  TRY 3 FAIL\x1b[0m [   0.004s] (3/3) \x1b[35;1mci-report-capture\x1b[0m \x1b[34;1mfails\x1b[0m\n'
            '\x1b[31;1merror\x1b[0m: test run failed\n'
        )
        self.assertEqual(report.parse_nextest(log.splitlines()), [
            ('flaky', 'ci-report-capture flaky'), ('failed', 'ci-report-capture fails'),
        ])

    # test-category: pure-logic
    def test_render_lists_failed_jobs_then_failed_then_flaky_tests(self):
        self.assertEqual(report.render(['E2E (linux-x64 3)'], [
            ('linux-x64-e2e-3', 'flaky', 'a b'), ('linux-x64-e2e-3', 'failed', 'c d'),
        ]), (
            '### Test failures (1 failed, 1 flaky)\n\n'
            '| Job | Result | Test |\n'
            '|---|---|---|\n'
            '| E2E (linux-x64 3) | failed | — |\n'
            '| linux-x64-e2e-3 | failed | `c d` |\n'
            '| linux-x64-e2e-3 | flaky | `a b` |\n'
        ))
        self.assertEqual(report.render([], []), '### Test failures\n\nNone.\n')


if __name__ == '__main__':
    unittest.main()
