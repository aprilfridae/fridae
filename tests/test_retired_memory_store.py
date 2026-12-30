"""The private archive is for recovery only, including after an upgrade."""
from pathlib import Path
import unittest

ROOT = Path(__file__).resolve().parents[1]


class RetiredMemoryStore(unittest.TestCase):
    def test_startup_leaves_the_old_database_alone(self):
        src = ROOT / "app-rs/src"
        main = (src / "main.rs").read_text(encoding="utf-8")
        for hook in ("memory::migrate", "memory::sync::watch"):
            self.assertNotIn(hook, main, hook)
        for path in src.rglob("*.rs"):
            code = path.read_text(encoding="utf-8")
            self.assertNotIn("MemoryStore::", code, str(path))

    def test_settings_do_not_query_legacy_notes_or_profiles(self):
        for path in (ROOT / "ui/src").rglob("*.ts*"):
            if not path.is_file():
                continue
            code = path.read_text(encoding="utf-8")
            for endpoint in ('"/api/memory', '"/api/about-you', '"/api/notes?'):
                self.assertNotIn(endpoint, code, str(path))

    def test_old_receipts_cannot_activate_pending_proposals(self):
        server = (ROOT / "app-rs/src/server.rs").read_text(encoding="utf-8")
        receipt = (ROOT / "ui/src/chat/Learned.tsx").read_text(encoding="utf-8")
        for route in ("pending", "decide"):
            self.assertNotIn(f'"/api/learning/{route}" =>', server)
            self.assertNotIn(f'"/api/learning/{route}"', receipt)
        for code in (server, receipt):
            self.assertIn('"/api/learning/item-undo"', code)
