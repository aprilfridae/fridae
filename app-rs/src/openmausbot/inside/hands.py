# The user's mouse and keyboard on a Bot's screen. fridae writes one line for each thing done (desk.rs makes them, never a caller).
import ctypes as c, sys, time
X, T = c.CDLL("libX11.so.6"), c.CDLL("libXtst.so.6")
P, L, I, U = c.c_void_p, c.c_ulong, c.c_int, c.c_uint
X.XOpenDisplay.restype = P
d = P(X.XOpenDisplay(None))
if not d: sys.exit("no screen")
X.XKeysymToKeycode.argtypes, X.XKeysymToKeycode.restype = [P, L], c.c_ubyte
X.XkbKeycodeToKeysym.argtypes, X.XkbKeycodeToKeysym.restype = [P, c.c_ubyte, I, I], L
X.XStringToKeysym.argtypes, X.XStringToKeysym.restype = [c.c_char_p], L
X.XChangeKeyboardMapping.argtypes = [P, I, I, c.POINTER(L), I]
X.XDisplayKeycodes.argtypes = [P, c.POINTER(I), c.POINTER(I)]
X.XSync.argtypes = [P, I]
T.XTestFakeMotionEvent.argtypes = [P, I, I, I, L]
T.XTestFakeButtonEvent.argtypes = T.XTestFakeKeyEvent.argtypes = [P, U, I, L]
sync = lambda: X.XSync(d, 0)
key = lambda code, down: T.XTestFakeKeyEvent(d, code, down, 0)
low, high = I(), I(); X.XDisplayKeycodes(d, c.byref(low), c.byref(high))
spare = [k for k in range(high.value, low.value, -1) if not any(X.XkbKeycodeToKeysym(d, k, 0, s) for s in (0, 1))][:12]
lent = {}
SHIFT = X.XKeysymToKeycode(d, X.XStringToKeysym(b"Shift_L"))

def find(name):
    """the key for a name, and whether Shift goes with it; one the keyboard has not is lent a spare key"""
    sym = X.XStringToKeysym(name.encode())
    if not sym: return None
    code = X.XKeysymToKeycode(d, sym)
    for shift in (0, 1):
        if code and X.XkbKeycodeToKeysym(d, code, 0, shift) == sym: return code, shift
    if sym not in lent:
        if not spare: return None
        code = spare.pop(0); spare.append(code)
        for old in [s for s, k in lent.items() if k == code]: del lent[old]
        X.XChangeKeyboardMapping(d, code, 2, (L * 2)(sym, sym), 1); sync(); time.sleep(0.05)
        lent[sym] = code
    return lent[sym], 0

def press(names):
    keys = [find(n) for n in names]
    if None in keys: return
    held = [k for k, _ in keys[:-1]] + ([SHIFT] if keys[-1][1] else [])
    for k in held: key(k, 1)
    key(keys[-1][0], 1); key(keys[-1][0], 0)
    for k in reversed(held): key(k, 0)
    sync()

for line in sys.stdin:
    a = line.split()
    if not a: continue
    if a[0] == "move": T.XTestFakeMotionEvent(d, -1, int(a[1]), int(a[2]), 0); sync()
    elif a[0] in ("down", "up"): T.XTestFakeButtonEvent(d, int(a[1]), a[0] == "down", 0); sync()
    elif a[0] == "click":
        for _ in range(int(a[2])): T.XTestFakeButtonEvent(d, int(a[1]), 1, 0); T.XTestFakeButtonEvent(d, int(a[1]), 0, 0); sync(); time.sleep(0.01)
    elif a[0] == "key": press(a[1].split("+")); time.sleep(0.004)
