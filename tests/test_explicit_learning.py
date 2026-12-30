"""Guard the boundary between explicit skills and jobs that used to inspect every turn."""
from pathlib import Path
import unittest

ROOT = Path(__file__).resolve().parents[1]


def read(path):
    return (ROOT / path).read_text(encoding="utf-8")


class ExplicitLearningTests(unittest.TestCase):
    def test_chat_and_queue_have_no_learning_triggers(self):
        for source, forbidden in {
            'agents/mod.rs': ('learning::after_turn', 'flush_before_compaction', 'skill_usage::bump'),
            'task_queue.rs': ('trajectory', 'record_outcome', 'apply_notepad_updates'),
            'server.rs': ('upkeep_watch', 'learning/synthesize', 'learning/settings', 'learning::ask_now'),
            'skills.rs': ('advise_open', 'skill_usage::watch', 'skill_advice('),
            'compact.rs': ('advice_writers',),
            'app_mcp/tools/chats.rs': ('summarize_recall',),
        }.items():
            text = read('app-rs/src/' + source)
            for trigger in forbidden:
                self.assertNotIn(trigger, text, source + ' still runs ' + trigger)

    def test_explicit_source_learning_remains_available(self):
        commands = read('ui/src/chat/Composer.tsx')
        self.assertIn('["/learn <folder or link>"', commands)
        self.assertNotIn('["/learn",', commands)
        settings = read('ui/src/settings/Settings.tsx')
        self.assertIn("Saved chats and compaction", settings)
        self.assertNotIn('<Learning', settings)
        self.assertNotIn('skPollUntil', read('ui/src/settings/skills-data.ts'))
        self.assertNotIn('learning/settings', read('ui/src/settings/SkillsCleanup.tsx'))
        self.assertIn('source_message(&source)', read('app-rs/src/server.rs'))
