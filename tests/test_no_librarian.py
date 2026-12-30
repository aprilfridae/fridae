"""The former reviewer lookup must not accept requests, even from a stale client."""
from pathlib import Path
import subprocess
import sys
import unittest

import _paths
import rbxvault


ROOT = Path(_paths.REPO)


class NoLibrarianTests(unittest.TestCase):
    def test_cli_rejects_lookup_before_reading_input(self):
        cli = [sys.executable, str(ROOT / "python/rbx.py")]
        help_text = subprocess.run([*cli, "--help"], check=True, capture_output=True).stdout
        self.assertNotIn(b"lookup", help_text)
        self.assertIn(b"skills", help_text)
        old = subprocess.run([*cli, "lookup"], input=b'{"queries":[]}', capture_output=True, timeout=15)
        self.assertEqual(old.returncode, 2, old.stderr)
        self.assertEqual(old.stdout, b"")
        self.assertIn(b"lookup", old.stderr)

    def test_no_batch_retrieval_or_subprocess_launcher(self):
        for entry in ("lookup", "_lookup_one", "_keyword_passages", "_rag_passages"):
            self.assertFalse(hasattr(rbxvault, entry), entry)
        rust = ROOT / "app-rs/src"
        self.assertNotIn("mod librarian;", (rust / "main.rs").read_text(encoding="utf-8"))
        self.assertFalse((rust / "librarian.rs").exists())
