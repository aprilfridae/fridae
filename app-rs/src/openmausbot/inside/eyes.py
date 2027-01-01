# A Bot's screen as JPEG pictures on stdout, one after the other (desk.rs reads them): one when something on it changed, at most FPS
# in a second, and nothing at all while it stands still. It ends when stdin does, so none is left behind when fridae is gone.
import ctypes as c, os, select, sys, time
FPS, QUALITY = int(sys.argv[1]), int(sys.argv[2])
X, E, D, F, J, C = (c.CDLL(n, use_errno=True) for n in ("libX11.so.6", "libXext.so.6", "libXdamage.so.1", "libXfixes.so.3", "libjpeg.so.62", None))
P, L, U, I = c.c_void_p, c.c_ulong, c.c_uint, c.c_int
ref = c.byref

def fn(lib, name, res, *args):
    f = getattr(lib, name); f.restype, f.argtypes = res, args
    return f

# ---- the screen, in memory it shares with us
class Shm(c.Structure): _fields_ = [("seg", L), ("id", I), ("addr", P), ("ro", I)]
class Image(c.Structure): _fields_ = [("w", I), ("h", I), ("off", I), ("format", I), ("data", P), ("order", I), ("unit", I), ("bits", I), ("pad", I), ("depth", I), ("stride", I), ("bpp", I)]
class Cursor(c.Structure): _fields_ = [("x", c.c_short), ("y", c.c_short), ("w", c.c_ushort), ("h", c.c_ushort), ("hx", c.c_ushort), ("hy", c.c_ushort), ("serial", L), ("px", c.POINTER(L))]
d = fn(X, "XOpenDisplay", P, P)(None)
if not d: sys.exit("no screen")
d = P(d)
n = fn(X, "XDefaultScreen", I, P)(d)
root = fn(X, "XRootWindow", L, P, I)(d, n)
w, h = fn(X, "XDisplayWidth", I, P, I)(d, n), fn(X, "XDisplayHeight", I, P, I)(d, n)
shm = Shm()
im = fn(E, "XShmCreateImage", c.POINTER(Image), P, P, U, I, P, c.POINTER(Shm), U, U)(d, fn(X, "XDefaultVisual", P, P, I)(d, n), fn(X, "XDefaultDepth", I, P, I)(d, n), 2, None, ref(shm), w, h)
if not im or im.contents.bpp != 32 or im.contents.order: sys.exit("not a screen this can read")
stride = im.contents.stride
shm.id = fn(C, "shmget", I, I, c.c_size_t, I)(0, stride * h, 0o1600)
shm.addr = fn(C, "shmat", P, I, P, I)(shm.id, None, 0)
if shm.id < 0 or shm.addr == P(-1).value: sys.exit("no memory to share")
im.contents.data = shm.addr
fn(E, "XShmAttach", I, P, P)(d, ref(shm))
fn(X, "XSync", I, P, I)(d, 0)
fn(C, "shmctl", I, I, I, P)(shm.id, 0, None)  # (gone by itself with the last of us)
grab = fn(E, "XShmGetImage", I, P, L, P, I, I, L)
px = c.cast(shm.addr, c.POINTER(c.c_uint32))

# ---- what changes on it
a, b = I(), I()
if not fn(D, "XDamageQueryExtension", I, P, P, P)(d, ref(a), ref(b)) or not fn(F, "XFixesQueryExtension", I, P, P, P)(d, ref(a), ref(b)): sys.exit("it does not say what changes")
damage = fn(D, "XDamageCreate", L, P, L, I)(d, root, 3)
seen = fn(D, "XDamageSubtract", None, P, L, L, L)
pending, take = fn(X, "XPending", I, P), fn(X, "XNextEvent", I, P, P)
event, wire = (L * 24)(), fn(X, "XConnectionNumber", I, P)(d)
cursor, free = fn(F, "XFixesGetCursorImage", c.POINTER(Cursor), P), fn(X, "XFree", I, P)

shape, dots = None, []
def arrow():
    """where the mouse is, and what it looks like there"""
    global shape, dots
    k = cursor(d)
    if not k: return None
    m = k.contents
    if m.serial != shape: shape, dots = m.serial, [(i % m.w, i // m.w, 255 - (v >> 24 & 255), v & 0xffffff) for i in range(m.w * m.h) if (v := m.px[i]) >> 24 & 255]
    at = (m.x - m.hx, m.y - m.hy, m.serial)
    free(k)
    return at
def draw(at):
    for x, y, rest, v in dots:
        x += at[0]; y += at[1]
        if 0 <= x < w and 0 <= y < h:
            i = y * (stride >> 2) + x
            if rest: o = px[i]; v += ((o >> 16 & 255) * rest // 255 << 16) + ((o >> 8 & 255) * rest // 255 << 8) + (o & 255) * rest // 255
            px[i] = v

# ---- JPEG, by the library itself: it takes the screen's own pixels. Its record as it is on every 64-bit Linux (it checks the size).
ROOM = w * h * 3 + 65536
z, err, page, out, size = (c.c_uint64 * 65)(), (c.c_uint64 * 32)(), c.create_string_buffer(ROOM), P(), L()
rows = (P * h)(*[shm.addr + y * stride for y in range(h)])
at32 = lambda byte: I.from_buffer(z, byte)
z[0] = fn(J, "jpeg_std_error", P, P)(err)
fn(J, "jpeg_CreateCompress", None, P, I, c.c_size_t)(z, 62, c.sizeof(z))
at32(48).value, at32(52).value, at32(56).value, at32(60).value = w, h, 4, 13  # (B, G, R and one that is not used)
fn(J, "jpeg_set_defaults", None, P)(z)
fn(J, "jpeg_set_quality", None, P, I, I)(z, QUALITY, 1)
first = c.cast(c.c_void_p(z[11]), c.POINTER(I))
first[2] = first[3] = 1  # (colour as sharp as light: coloured words stay readable)
to, begin, lines, finish = fn(J, "jpeg_mem_dest", None, P, P, P), fn(J, "jpeg_start_compress", None, P, I), fn(J, "jpeg_write_scanlines", U, P, P, U), fn(J, "jpeg_finish_compress", None, P)
def jpeg():
    out.value, size.value = c.addressof(page), ROOM
    to(z, ref(out), ref(size)); begin(z, 1); lines(z, rows, h); finish(z)
    return memoryview(page)[:size.value]

def tell(data):
    try:
        while data: data = data[os.write(1, data):]
    except OSError: sys.exit(0)  # (nobody reads any more)

EVERY, was, changed, last = 1 / FPS, None, True, 0.0
while True:
    while pending(d): take(d, event); changed = True
    now = time.monotonic()
    here = arrow()
    if (changed or here != was) and now - last >= EVERY:
        last, was, changed = now, here, False
        seen(d, damage, 0, 0)  # (before the picture: what changes after it is said again)
        if not grab(d, root, im, 0, 0, c.c_ulong(-1).value): sys.exit("the screen is gone")
        if here: draw(here)
        tell(jpeg())
        now = time.monotonic()
    if not changed and pending(d): continue  # (it came while we were reading the screen)
    # the mouse moves without a word, so it is looked for each time
    due = max(0.001, last + EVERY - now) if now - last < EVERY else EVERY
    if 0 in select.select([0] if changed else [0, wire], [], [], due)[0] and not os.read(0, 4096): break
