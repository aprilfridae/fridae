"""Guard against retired graph routes and implicit scans of personal notes."""
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


class ProjectOverview(unittest.TestCase):
    def test_legacy_graph_routes_and_client_are_retired(self):
        routes = (ROOT / 'app-rs/src/server.rs').read_text(encoding='utf8')
        for name in ('knowledge-graph', 'knowledge-note', 'knowledge-open', 'codemap'):
            self.assertFalse('/api/' + name in routes, name)
        self.assertFalse((ROOT / 'app-rs/src/knowledge_graph.rs').exists())
        ui = ROOT / 'ui/src'
        for path in ui.rglob('*.ts*'):
            code = path.read_text(encoding='utf8')
            self.assertFalse('/api/knowledge-' in code, str(path))
        self.assertNotIn('/graph3d.js', routes)
        self.assertFalse((ui.parent / 'graph3d.js').exists())
        self.assertNotIn('graph3d.js', (ui.parent / 'manifest.json').read_text(encoding='utf8'))
        self.assertNotIn('id="b-ov"', (ui / 'sidebar/Foot.tsx').read_text(encoding='utf8'))

    def test_mentions_keep_files_and_explicit_chat_links(self):
        code = (ROOT / 'ui/src/chat/Composer.tsx').read_text(encoding='utf8')
        self.assertIn('putChatLink(at.from', code)
        self.assertIn('putMention(at.from, f)', code)
        self.assertFalse('noteHits' in code)
