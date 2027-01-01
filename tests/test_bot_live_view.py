"""The live view of a Bot's computer: its screen helper (app-rs/src/openmausbot/inside/eyes.py) against a real X screen.

It needs an X server, libXdamage and libjpeg-turbo (libjpeg.so.62). Where this computer has not got them it runs in the picture
that the Bots' computers are made from, without a network, when that is here. Else it skips itself; with FRIDAE_VERIFY=1 it fails
instead, so that a check never passes without having looked.
"""
import ctypes, json, os, shutil, subprocess, sys, unittest
from pathlib import Path

EYES = Path(__file__).resolve().parents[1] / "app-rs/src/openmausbot/inside/eyes.py"
IMAGE = "localhost/openmausbot/cua-local-vm"
LIBS = ("libX11.so.6", "libXext.so.6", "libXdamage.so.1", "libXfixes.so.3", "libjpeg.so.62")

# Runs beside the screen: starts one of its own, changes it, and says what the helper made of that.
DRIVER = r'''
import ctypes as c, json, os, select, shutil, subprocess, sys, tempfile, time
eyes, D, W, H = sys.stdin.read(), ":77", 640, 480
env = dict(os.environ, DISPLAY=D, HOME=tempfile.mkdtemp())
server = [shutil.which("Xvfb"), D, "-screen", "0", f"{W}x{H}x24", "-nolisten", "tcp"] if shutil.which("Xvfb") else ["Xtigervnc", D, "-geometry", f"{W}x{H}", "-depth", "24", "-SecurityTypes", "None", "-localhost", "-rfbport", "5977"]
x = subprocess.Popen(server, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
p = None
try:
    X = c.CDLL("libX11.so.6"); P, L, I, U = c.c_void_p, c.c_ulong, c.c_int, c.c_uint
    X.XOpenDisplay.restype, X.XOpenDisplay.argtypes = P, [c.c_char_p]
    end = time.time() + 15
    while not (d := X.XOpenDisplay(D.encode())):
        if time.time() > end: sys.exit("the X server did not start")
        time.sleep(.1)
    d = P(d); X.XDefaultRootWindow.restype, X.XDefaultRootWindow.argtypes = L, [P]; root = X.XDefaultRootWindow(d)
    X.XSetWindowBackground.argtypes, X.XClearWindow.argtypes, X.XSync.argtypes = [P, L, L], [P, L], [P, I]
    X.XWarpPointer.argtypes = [P, L, L, I, I, U, U, I, I]
    def paint(n): X.XSetWindowBackground(d, root, n * 2654435761 & 0xffffff); X.XClearWindow(d, root); X.XSync(d, 0)
    def point(n): X.XWarpPointer(d, 0, root, 0, 0, 0, 0, n, n); X.XSync(d, 0)
    paint(1); point(50)
    p = subprocess.Popen([sys.executable, "-I", "-c", eyes, "30", "83"], env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE)
    buf, pics = b"", []
    def read(secs, each=lambda: None, enough=None):
        """takes in what comes for so long, and does `each` meanwhile, about 100 times a second"""
        global buf
        start, had = time.time(), len(pics)
        while time.time() - start < secs and not (enough and len(pics) - had >= enough):
            each()
            if select.select([p.stdout], [], [], .01)[0]:
                got = os.read(p.stdout.fileno(), 1 << 20)
                if not got: break
                buf += got
                while (i := buf.find(b"\xff\xd9")) >= 0: pics.append(buf[:i + 2]); buf = buf[i + 2:]
        return len(pics) - had
    cpu = lambda: sum(map(int, open(f"/proc/{p.pid}/stat").read().rsplit(")", 1)[1].split()[11:13])) / os.sysconf("SC_CLK_TCK")
    said = {"first": read(10, enough=1)}
    read(1)
    was = cpu(); said["still"] = read(2); said["still_cpu"] = (cpu() - was) / 2
    said["pointer"] = read(3, lambda n=iter(range(60, 10**6)): next(n) == 60 and point(200), 1)
    read(.5)
    said["change"] = read(3, lambda n=iter(range(10**6)): next(n) == 0 and paint(7), 1)
    read(.5)
    said["moving"] = read(3, lambda n=iter(range(10, 10**6)): paint(next(n))) / 3
    one = pics[-1]; i = one.index(b"\xff\xc0")
    said.update(jpeg=one[:2] == b"\xff\xd8", height=int.from_bytes(one[i + 5:i + 7], "big"), width=int.from_bytes(one[i + 7:i + 9], "big"), sampling=[one[i + 11 + 3 * k] for k in range(3)])
    p.stdin.close()
    try: said["end"] = p.wait(3)
    except subprocess.TimeoutExpired: said["end"] = "still running"
    print(json.dumps(said))
finally:
    for it in (p, x):
        if it and it.poll() is None: it.kill(); it.wait()
'''


def here() -> bool:
    if not sys.platform.startswith("linux") or not (shutil.which("Xvfb") or shutil.which("Xtigervnc")): return False
    try:
        # (the older library of the same name cannot take the screen's own pixels)
        return bool([ctypes.CDLL(n) for n in LIBS][-1].jpeg_mem_dest) and hasattr(ctypes.CDLL(LIBS[-1]), "jpeg_skip_scanlines")
    except (OSError, AttributeError): return False


def picture() -> str:
    if not shutil.which("docker"): return ""
    try: said = subprocess.run(["docker", "images", "--format", "{{.Repository}}:{{.Tag}}", IMAGE], capture_output=True, text=True, timeout=20)
    except (OSError, subprocess.TimeoutExpired): return ""
    return next((l for l in said.stdout.split() if not l.endswith("<none>")), "")


class LiveView(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        if here(): run = [sys.executable, "-I", "-c", DRIVER]
        elif image := picture(): run = ["docker", "run", "--rm", "-i", "--init", "--pull=never", "--network", "none", "--user", "cua", "--entrypoint", "python3", image, "-I", "-c", DRIVER]
        else:
            why = "no X server with libXdamage and libjpeg-turbo here, and no Bot computer to borrow them from"
            if os.environ.get("FRIDAE_VERIFY") == "1": raise AssertionError(why)
            raise unittest.SkipTest(why)
        done = subprocess.run(run, input=EYES.read_text(encoding="utf-8"), capture_output=True, text=True, timeout=90)
        if done.returncode: raise AssertionError(f"the helper's screen failed: {done.stderr[-800:]}")
        cls.said = json.loads(done.stdout)
        print("live view:", done.stdout.strip(), file=sys.stderr)

    def test_motion_is_shown_faster_than_before_and_never_over_the_limit(self):
        # (the ffmpeg before it made 12 at most; the limit is 30, and a busy computer may not reach it)
        self.assertGreater(self.said["moving"], 15)
        self.assertLessEqual(self.said["moving"], 31)

    def test_a_still_screen_costs_nothing(self):
        self.assertEqual(self.said["still"], 0)
        self.assertLess(self.said["still_cpu"], 0.1)

    def test_a_change_and_the_mouse_alone_each_bring_a_picture(self):
        self.assertEqual([self.said[k] >= 1 for k in ("first", "change", "pointer")], [True] * 3)

    def test_pictures_are_whole_and_their_colour_is_as_sharp_as_their_light(self):
        self.assertEqual((self.said["jpeg"], self.said["width"], self.said["height"], self.said["sampling"]), (True, 640, 480, [0x11] * 3))

    def test_it_ends_when_fridae_is_gone(self):
        self.assertEqual(self.said["end"], 0)


if __name__ == "__main__":
    unittest.main()
