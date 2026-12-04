#!/usr/bin/env python3
import importlib.util
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

SPEC = importlib.util.spec_from_file_location('check_e2e_ran', Path(__file__).with_name('check-e2e-ran.py'))
check = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(check)


class CheckE2eRan(unittest.TestCase):
    # test-category: pure-logic
    def test_passed_without_running_fails_only_on_release(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            (root / 'log').write_text('        PASS [   1.0s] (  1/3) butler-e2e::e2e a::ran\n'
                                      '        PASS [   0.0s] (  2/3) butler-e2e::e2e a::skipped\n'
                                      'test a::silent ... ok\n')
            (root / 'ran').write_text('a::ran\n')
            (root / 'skipped').write_text('a::skipped\tnot macOS\n')
            args = [str(root / name) for name in ('log', 'ran', 'skipped')]
            with patch.dict(os.environ, {'GITHUB_REF': 'refs/heads/release/0.1.0', 'GITHUB_STEP_SUMMARY': ''}):
                self.assertEqual(check.main(*args), 1)
            with patch.dict(os.environ, {'GITHUB_REF': 'refs/heads/main', 'GITHUB_STEP_SUMMARY': ''}):
                self.assertEqual(check.main(*args), 0)


if __name__ == '__main__':
    unittest.main()
