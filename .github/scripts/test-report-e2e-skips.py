#!/usr/bin/env python3
import importlib.util
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

SPEC = importlib.util.spec_from_file_location('report_e2e_skips', Path(__file__).with_name('report-e2e-skips.py'))
report = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(report)


class ReportE2eSkips(unittest.TestCase):
    # test-category: pure-logic
    def test_reports_unique_skips_with_reasons_in_summary(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            skipped = root / 'skipped'
            summary = root / 'summary'
            skipped.write_text('a::x\tnot macOS\na::x\tnot macOS\na::y\tno key\n')
            with patch.dict(os.environ, {'GITHUB_STEP_SUMMARY': str(summary)}):
                self.assertEqual(report.main(str(skipped)), 0)
            text = summary.read_text()
            self.assertIn('E2E skipped: 2', text)
            self.assertIn('SKIPPED a::x: not macOS', text)
            self.assertIn('SKIPPED a::y: no key', text)


if __name__ == '__main__':
    unittest.main()
