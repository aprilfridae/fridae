"""Every name the Python tools use is there: one left behind by a clean-up only fails when somebody uses that command."""
import argparse
import builtins
import dis
import io
import os
import types
import unittest
from unittest import mock

import _paths  # noqa: F401  (python/ and packaging/ on the search path)

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def missing(source, path):
    """(line, name) for each global a module reads and nothing in it makes."""
    module = compile(source, path, "exec")
    made, read, todo = {"__file__", "__name__", "__doc__", "__path__", "__spec__"} | set(dir(builtins)), [], [module]
    while todo:
        code, line = todo.pop(), 0
        todo += [c for c in code.co_consts if isinstance(c, types.CodeType)]
        for i in dis.get_instructions(code):
            if i.starts_line:
                line = getattr(i, "line_number", None) or line
            if i.opname == "STORE_GLOBAL" or (i.opname == "STORE_NAME" and code is module):
                made.add(i.argval)
            elif i.opname == "LOAD_GLOBAL" or (i.opname == "LOAD_NAME" and code is module):
                read.append((line, i.argval))
        if any(i.opname == "IMPORT_STAR" or (i.opname == "CALL_INTRINSIC_1" and "STAR" in i.argrepr) for i in dis.get_instructions(code)):
            return []
    return [(line, name) for line, name in read if name not in made]


class NamesExist(unittest.TestCase):
    def test_no_tool_uses_a_name_that_is_not_there(self):
        self.assertEqual([n for _, n in missing("import os\ndef f(a):\n    return gone(os, a, len)\n", "x")], ["gone"])
        found, seen = [], 0
        for top in ("python", "packaging"):
            for folder, _, files in os.walk(os.path.join(ROOT, top)):
                for name in files:
                    if name.endswith(".py"):
                        path, seen = os.path.join(folder, name), seen + 1
                        with open(path, encoding="utf-8") as f:
                            found += ["%s:%s %s" % (os.path.relpath(path, ROOT), *m) for m in missing(f.read(), path)]
        self.assertGreater(seen, 40)
        self.assertEqual(found, [])

    def test_the_speech_service_starts_and_ends_with_its_input(self):
        import rbxstt
        with mock.patch.object(rbxstt, "serve") as serve, mock.patch("sys.stdin", io.TextIOWrapper(io.BytesIO())):
            rbxstt._cmd_serve(argparse.Namespace(data="x"))
        serve.assert_called_once()

    def test_a_knowledge_setup_step_says_its_progress(self):
        from rbxrag import cli, setup
        said = []
        with mock.patch.object(setup, "run_cli", side_effect=lambda step, mode, data, say, **more: say("hello") or {"ready": True}), \
                mock.patch("builtins.print", side_effect=lambda line, **how: said.append(line)), self.assertRaises(SystemExit) as end:
            cli._setup(argparse.Namespace(ollama_url="", json_progress=True, step="models", mode="light", data="x"))
        self.assertEqual((said, end.exception.code), (["hello"], 0))


if __name__ == "__main__":
    unittest.main()
