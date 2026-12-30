import json
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from ui import build


class UiManifestTest(unittest.TestCase):
    def test_manifest_tracks_content_across_rebuilds(self):
        with tempfile.TemporaryDirectory() as directory, patch.object(build, "UI", directory), \
                patch.object(build, "read_version", return_value="1"):
            bundle = Path(directory, "app.js")
            manifest = Path(directory, "manifest.json")
            bundle.write_bytes(b"one")
            with patch("time.time", return_value=1000):
                build.write_manifest()
            first = manifest.read_bytes()
            with patch("time.time", return_value=2000):
                build.write_manifest()
            self.assertEqual(first, manifest.read_bytes())

            bundle.write_bytes(b"two")
            build.write_manifest()
            self.assertNotEqual(json.loads(first)["hash"], json.loads(manifest.read_bytes())["hash"])
