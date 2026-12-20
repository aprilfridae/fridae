import os
import sys
import tempfile
import time
import unittest
from pathlib import Path

import _paths  # noqa: F401
from rbxpromo import studio_render as sr


class RenderTests(unittest.TestCase):
    def test_timeout_with_no_stdout(self):
        start = time.monotonic()
        with self.assertRaisesRegex(RuntimeError, "deadline"):
            sr.run([sys.executable, "-c", "import time;time.sleep(30)"], timeout=.35)
        self.assertLess(time.monotonic()-start, 6)

    def test_cancel_children(self):
        with tempfile.TemporaryDirectory() as folder:
            started = Path(folder) / "started"
            delayed = Path(folder) / "leaked"
            child = f"import time;time.sleep(.7);open({str(delayed)!r},'w').close()"
            source = ("import subprocess,sys,time;"
                      f"subprocess.Popen([sys.executable,'-c',{child!r}]);"
                      f"open({str(started)!r},'w').close();time.sleep(30)")
            with self.assertRaisesRegex(RuntimeError, "cancel"):
                sr.run([sys.executable, "-c", source], cancelled=started.exists, timeout=4)
            time.sleep(.9)
            self.assertFalse(delayed.exists())

    def test_error_with_success_message(self):
        with self.assertRaises(RuntimeError):
            sr.run([sys.executable, "-c", """print('{"ok":true}');exit(1)"""])

    @unittest.skipUnless(os.path.isdir("/proc/self/task"), "requires procfs")
    def test_budget_is_for_the_worker_tree(self):
        cmd = [sys.executable, "-c", "import time; a=bytearray(64*1024*1024);time.sleep(3)"]
        with self.assertRaisesRegex(RuntimeError, "memory"):
            sr.run(cmd, timeout=2, memory_mb=40)

    def test_shutdown_registers_and_reaps_render(self):
        from unittest import mock
        import threading
        event = threading.Event()
        calls, errors = [], []
        def track(op,pid):
            calls.append((op,pid))
            if op == "+":
                event.set()
        def worker():
            try:
                sr.run([sys.executable,"-c","import time;time.sleep(9)"],timeout=6)
            except RuntimeError as exc:
                errors.append(exc)
        with mock.patch.object(sr,"track",track):
            t = threading.Thread(target=worker)
            t.start()
            self.assertTrue(event.wait(2))
            sr.shutdown()
            t.join(3)
            self.assertFalse(t.is_alive())
            self.assertTrue(errors)
            self.assertEqual(calls,[("+",calls[0][1]),("-",calls[0][1])])
