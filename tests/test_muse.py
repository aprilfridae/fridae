"""Fridae's line to the user's Muse (muse/fridae_muse.py), against a stand-in for Muse that does the real handshake."""
import json
import os
import queue
import subprocess
import sys
import tempfile
import threading
import time
import unittest

HERE = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
try:
    import cryptography, websockets  # noqa: F401, E401
    READY = os.name != "nt"
except ImportError:
    READY = False
RECORD = {"access_token": "a", "refresh_token": "r", "token_type": "device", "username": "u", "api_url": "", "api_url_v2": "", "noise_host": "",
          "access_token_saved_at": int(time.time()), "node_id": "gadget-000001"}
TOOL = {"description": "The project's jobs", "required": {"project": {"type": "string", "description": "Its id"}}, "optional": {}, "timeout_ms": 600000}


class Line:
    def __init__(self, what="run", record=RECORD):
        self.dir = tempfile.mkdtemp()
        env = {**os.environ, "MUSEGADGET_STATE_DIR": os.path.join(self.dir, "state"), "STAND_IN_LOG": os.path.join(self.dir, "log")}
        self.p = subprocess.Popen([sys.executable, os.path.join(HERE, "muse", "stand_in.py"), what], stdin=-1, stdout=-1, stderr=subprocess.DEVNULL, text=True, env=env)
        self.q = queue.Queue()
        threading.Thread(target=lambda: [self.q.put(json.loads(x)) for x in self.p.stdout], daemon=True).start()
        self.tell({"mac": "02:00:00:00:00:01", "token": None} if what == "pair" else {"name": "Fridae", "guide": "What it is for.", "commands": {"fridae.manager_overview": TOOL}, "record": record})

    def tell(self, m):
        self.p.stdin.write(json.dumps(m) + "\n")
        self.p.stdin.flush()

    def until(self, ev, **like):
        """The events up to one that fits."""
        got, end = [], time.time() + 15
        while time.time() < end:
            try:
                m = self.q.get(timeout=0.5)
            except queue.Empty:
                continue
            got.append(m)
            if m["ev"] == ev and all(m.get(k) == v for k, v in like.items()):
                return got
        raise AssertionError(f"no {ev} {like}: {got}")

    def log(self):
        with open(os.path.join(self.dir, "log"), encoding="utf-8") as f:
            return [json.loads(x) for x in f]

    def close(self):
        self.p.stdin.close()
        try:
            self.p.wait(12)
        finally:
            self.p.kill()
            self.p.stdout.close()


@unittest.skipUnless(READY, "needs cryptography and websockets")
class Muse(unittest.TestCase):
    def line(self, *a, **k):
        x = Line(*a, **k)
        self.addCleanup(x.close)
        return x

    def test_talks_in_side_chats_and_offers_fridaes_tools_only(self):
        x = self.line()
        self.assertEqual(x.until("up")[-1]["muse"], "Ember")
        x.tell({"op": "ask", "id": 1, "thread": "t-1", "text": "You are Wave.\n\nHello"})
        got = x.until("done", id=1)
        self.assertIn({"ev": "doing", "id": 1, "text": "Thinking it over"}, got)
        self.assertEqual("".join(m["text"] for m in got if m["ev"] == "more"), "You said: Hello")
        self.assertEqual([m["text"] for m in got if m["ev"] == "said"], ["You said: Hello"])
        self.assertEqual((got[-1]["text"], got[-1]["partial"]), ("You said: Hello", False))
        # the next one in the same side chat, and one in another at the same time
        x.tell({"op": "ask", "id": 2, "thread": "t-1", "text": "Again"})
        x.tell({"op": "ask", "id": 3, "thread": "t-2", "text": "Other"})
        done = {}
        while len(done) < 2:
            m = x.until("done")[-1]
            done[m["id"]] = m["text"]
        self.assertEqual(done, {2: "You said: Again", 3: "You said: Other"})
        params = next(m["registered"] for m in x.log() if "registered" in m)
        self.assertEqual((sorted(params["commands_v2"]), params["display_name"]), (["device.guide", "fridae.manager_overview"], "Fridae"))

    def test_a_command_waits_for_fridae_and_its_answer_comes_back(self):
        x = self.line()
        x.tell({"op": "ask", "id": 1, "thread": "t", "text": 'use fridae.manager_overview {"project": "p1"}'})
        tool = x.until("tool")[-1]
        self.assertEqual((tool["name"], tool["args"]), ("fridae.manager_overview", {"project": "p1"}))
        x.tell({"op": "result", "id": tool["id"], "ok": True, "payload": {"jobs": []}})
        self.assertEqual(x.until("done", id=1)[-1]["text"], 'It says: {"jobs": []}')
        x.tell({"op": "ask", "id": 2, "thread": "t", "text": 'use system.run {"command": "id"}'})
        got = x.until("done", id=2)
        self.assertFalse([m for m in got if m["ev"] == "tool"])
        self.assertIn("no such command", got[-1]["text"])

    def test_an_answer_goes_on_after_the_connection_was_lost(self):
        x = self.line()
        x.tell({"op": "ask", "id": 1, "thread": "t", "text": "drop"})
        got = x.until("done", id=1)
        self.assertIn("down", [m["ev"] for m in got])
        self.assertEqual(got[-1]["text"], "Here again.")

    def test_one_that_is_given_up_says_nothing_more_and_the_next_is_answered(self):
        x = self.line()
        x.tell({"op": "ask", "id": 1, "thread": "t", "text": "slow"})
        x.until("doing", id=1, text="Thinking it over")
        x.tell({"op": "cancel", "id": 1})
        x.tell({"op": "ask", "id": 2, "thread": "t", "text": "Next"})
        got = x.until("done")
        self.assertEqual((got[-1]["id"], got[-1]["text"]), (2, "You said: Next"))

    def test_a_pairing_that_muse_takes_back_is_told_and_forgotten(self):
        x = self.line()
        x.tell({"op": "ask", "id": 1, "thread": "t", "text": "unpair"})
        x.until("unpaired")
        time.sleep(0.5)
        self.assertFalse(os.path.exists(os.path.join(x.dir, "state", "pairing.json")))

    def test_what_the_phone_gave_is_handed_over(self):
        x = self.line("pair")
        got = x.until("paired")
        self.assertEqual([(m["ev"], m.get("name")) for m in got[:2]], [("open", "MuseGadget000001"), ("phone", None)])
        self.assertEqual(got[-1]["record"]["node_id"], "gadget-000001")
        self.assertFalse(os.path.exists(os.path.join(x.dir, "state")))


if __name__ == "__main__":
    unittest.main()
