"""rbxkit_mcp internals: the turn-event tail reader and clean errors for bad whole-number tool args."""
import json
import os
import tempfile
import unittest

import _paths  # noqa: F401  (python/ and packaging/ on the search path)
import rbxkit_mcp


class TurnEventTailTests(unittest.TestCase):
    def setUp(self):
        fd, self.path = tempfile.mkstemp(prefix="turn-events-", suffix=".jsonl")
        os.close(fd)
        self.addCleanup(lambda: os.path.exists(self.path) and os.remove(self.path))

    def append(self, *lines):
        with open(self.path, "a", encoding="utf-8") as f:
            for line in lines:
                f.write(json.dumps(line) + "\n")

    def test_reads_only_events_after_the_offset(self):
        self.append({"turn": "started", "at": 1})
        events, offset = rbxkit_mcp._read_turn_events(self.path, 0)
        self.assertEqual((events, offset > 0), ([], True))
        self.append({"turn": "ended", "at": 2})
        events, offset = rbxkit_mcp._read_turn_events(self.path, offset)
        self.assertEqual(events, [2])
        self.assertEqual(rbxkit_mcp._read_turn_events(self.path, offset), ([], offset))

    def test_an_ended_event_past_one_mebibyte_is_still_seen(self):
        with open(self.path, "a", encoding="utf-8") as f:
            for i in range(300):
                f.write(json.dumps({"turn": "tool", "at": i, "pad": "x" * 4096}) + "\n")
        self.append({"turn": "ended", "at": 9})
        self.assertGreater(os.path.getsize(self.path), 1 << 20)
        events, offset = rbxkit_mcp._read_turn_events(self.path, 0)
        self.assertEqual(events, [9], "the end of a file larger than 1 MiB must be read")
        self.assertEqual(offset, os.path.getsize(self.path))

    def test_a_truncated_file_restarts_from_zero(self):
        self.append({"turn": "ended", "at": 3})
        events, offset = rbxkit_mcp._read_turn_events(self.path, 0)
        self.assertEqual(events, [3])
        with open(self.path, "w", encoding="utf-8") as f:
            f.write(json.dumps({"turn": "ended", "at": 4}) + "\n")
        events, offset = rbxkit_mcp._read_turn_events(self.path, offset + 100)
        self.assertEqual(events, [4])

    def test_a_partial_last_line_waits_for_its_newline(self):
        with open(self.path, "a", encoding="utf-8") as f:
            f.write('{"turn": "ended", "at": 5}')
        self.assertEqual(rbxkit_mcp._read_turn_events(self.path, 0), ([], 0))
        with open(self.path, "a", encoding="utf-8") as f:
            f.write("\n")
        events, offset = rbxkit_mcp._read_turn_events(self.path, 0)
        self.assertEqual(events, [5])
        self.assertEqual(offset, os.path.getsize(self.path))


class WholeNumberArgTests(unittest.TestCase):
    def test_opt_int_parses_reports_and_ignores_empty_values(self):
        self.assertEqual(rbxkit_mcp._opt_int({"timeout": "30"}, "timeout"), (30, None))
        self.assertEqual(rbxkit_mcp._opt_int({"timeout": 45}, "timeout"), (45, None))
        self.assertEqual(rbxkit_mcp._opt_int({"timeout": None}, "timeout"), (None, None))
        self.assertEqual(rbxkit_mcp._opt_int({}, "timeout"), (None, None))
        value, why = rbxkit_mcp._opt_int({"timeout": "30s"}, "timeout")
        self.assertIsNone(value)
        self.assertIn("whole number", why)

    def test_tools_answer_a_clean_error_instead_of_raising(self):
        cases = [
            (rbxkit_mcp.t_blender, {"code": "print(1)", "timeout": "30s"}),
            (rbxkit_mcp.t_icon, {"screenshot": "s.png", "name": "icon", "size": "large"}),
            (rbxkit_mcp.t_gen, {"prompt": "a texture", "size": "big"}),
            (rbxkit_mcp.t_codemap, {"action": "report", "budget": "lots"}),
        ]
        for tool, args in cases:
            with self.subTest(tool=tool.__name__):
                answer = tool(args)
                self.assertTrue(answer.get("isError"), answer)
                self.assertIn("whole number", answer["content"][0]["text"])

    def test_a_negative_size_is_clamped_to_one(self):
        seen = {}

        def fake_rbx(args, **kwargs):
            seen["args"] = args
            return {"content": [], "isError": False}

        was = rbxkit_mcp._rbx
        rbxkit_mcp._rbx = fake_rbx
        try:
            rbxkit_mcp.t_icon({"screenshot": "s.png", "name": "icon", "size": -5})
            self.assertIn("--size=1", seen["args"])
        finally:
            rbxkit_mcp._rbx = was


if __name__ == "__main__":
    unittest.main()
