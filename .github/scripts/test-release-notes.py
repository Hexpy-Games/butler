#!/usr/bin/env python3
"""Check release notes validation."""
import importlib.util
from pathlib import Path
import unittest

spec = importlib.util.spec_from_file_location('release_notes', Path(__file__).with_name('release-notes.py'))
release_notes = importlib.util.module_from_spec(spec)
spec.loader.exec_module(release_notes)


class ReleaseNotesTests(unittest.TestCase):
    # test-category: pure-logic
    def test_notes_need_body_real_assets_installer_row_smartscreen_and_format(self):
        tag = 'v1.2.3'
        base = f'https://github.com/o/r/releases/download/{tag}'
        installer = 'ButlerSetup-1.2.3-x64.exe'
        dmg = 'butler-app-1.2.3-darwin-arm64.dmg'
        assets = {installer, dmg}
        installer_link = f'[Windows]({base}/{installer})'
        good = f'{installer_link}\n[macOS]({base}/{dmg})\nSmartScreen'
        self.assertEqual(release_notes.problems(tag, good, assets), [])

        error, = release_notes.problems(tag, '  \n', assets)
        self.assertIn('empty', error)
        missing = 'butler-app-1.2.3-linux-x64.deb'
        error, = release_notes.problems(tag, f'{good}\n[Linux]({base}/{missing})', assets)
        self.assertIn(missing, error)
        error, = release_notes.problems(tag, good.replace(installer_link, ''), assets)
        self.assertIn(installer, error)
        error, = release_notes.problems(tag, good.replace('SmartScreen', ''), assets)
        self.assertIn('SmartScreen', error)
        notes = f'## New\n- a\n\n---\n\n## 기능 추가\n- 가\n\n---\n\n## 다운로드 / Download\n{good}'
        self.assertEqual(release_notes.problems(tag, notes, assets), [])
        error, = release_notes.problems(tag, f'## 기능 추가\n- 가\n\n---\n\n## New\n- a\n\n---\n\n{good}', assets)
        self.assertIn('Korean', error)
        error, = release_notes.problems(tag, notes.replace('## New', '## Changes'), assets)
        self.assertIn('Changes', error)


if __name__ == '__main__':
    unittest.main()
