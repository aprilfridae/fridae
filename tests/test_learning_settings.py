"""The learning loop's settings as the Python tools read them (rbxpaths.setting, rbxpaths.vault_mode).

The settings file is the app's config.json; the vault mode is unset on a new install, and an install that already made
its shipped copy (Knowledge/.fridae-vault/sorted.json with shipped: true) reads as Fridae's vault. Every test points
HOME_DIR and CONFIG at a temporary folder: the real home folder is never touched.
"""
import json
import os
import shutil
import tempfile
import unittest
from unittest import mock

import _paths  # noqa: F401  (python/ and packaging/ on the search path)
import rbxpaths


class LearningSettingsTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="learning settings é ")
        self.addCleanup(shutil.rmtree, self.tmp, True)
        self.home = os.path.join(self.tmp, "home é")
        os.makedirs(self.home)
        self.config = os.path.join(self.home, "config.json")
        for p in (mock.patch.object(rbxpaths, "HOME_DIR", self.home), mock.patch.object(rbxpaths, "CONFIG", self.config)):
            p.start()
            self.addCleanup(p.stop)

    def put(self, data):
        with open(self.config, "w", encoding="utf-8") as f:
            json.dump(data, f)

    def sorted_record(self, data):
        state = os.path.join(self.home, "Knowledge", ".fridae-vault")
        os.makedirs(state, exist_ok=True)
        with open(os.path.join(state, "sorted.json"), "w", encoding="utf-8") as f:
            json.dump(data, f)

    def test_vault_mode_reads_config(self):
        self.put({"vault_mode": "own"})
        self.assertEqual(rbxpaths.vault_mode(), "own")
        self.put({"vault_mode": "fridae"})
        self.assertEqual(rbxpaths.vault_mode(), "fridae")
        # no key and no sorted record: unset
        self.put({})
        self.assertIsNone(rbxpaths.vault_mode())
        # a value it cannot hold reads as unset too
        self.put({"vault_mode": "theirs"})
        self.assertIsNone(rbxpaths.vault_mode())

    def test_existing_installs_read_as_fridae(self):
        self.put({})
        self.sorted_record({"shipped": False})
        self.assertIsNone(rbxpaths.vault_mode())
        self.sorted_record({"shipped": True})
        self.assertEqual(rbxpaths.vault_mode(), "fridae")
        self.put({"vault_mode": "own"})
        self.assertEqual(rbxpaths.vault_mode(), "own", "the user's choice wins over the record")

    def test_setting_reads_a_key_or_its_default(self):
        self.assertEqual(rbxpaths.setting("learning", "on"), "on", "no settings file: the default")
        self.put({"learning": "off", "learning_models": {"claude": "sonnet"}})
        self.assertEqual(rbxpaths.setting("learning", "on"), "off")
        self.assertEqual(rbxpaths.setting("learning_models"), {"claude": "sonnet"})
        self.assertIsNone(rbxpaths.setting("skills_merge"))
        with open(self.config, "w", encoding="utf-8") as f:
            f.write("{ not json")
        self.assertEqual(rbxpaths.setting("learning", "on"), "on", "an unreadable file: the default")

    def test_setting_follows_home_when_config_is_not_pointed_elsewhere(self):
        self.put({"vault_mode": "own"})
        with mock.patch.object(rbxpaths, "CONFIG", rbxpaths._CONFIG_AT_START):
            self.assertEqual(rbxpaths.config_file(), self.config)
            self.assertEqual(rbxpaths.vault_mode(), "own")


if __name__ == "__main__":
    unittest.main()
