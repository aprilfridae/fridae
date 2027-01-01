import array, json, os, pwd, signal, socket, struct, subprocess, sys, threading
SOCK = "/run/fridae-sudo.sock"
SHIM = '''#!%s
# The Bot's own computer: what is installed here stays in here. fridae's helper, which runs as root in this container, does it.
import json, os, signal, socket, struct, sys
args, env, user, login = sys.argv[1:], dict(os.environ), "root", False
while args and args[0].startswith("-"):
    a = args.pop(0)
    if a == "--": break
    if a in ("-u", "--user") and args: user = args.pop(0)
    elif a.startswith("--user="): user = a[7:]
    elif a in ("-g", "-p", "-C", "-h", "-r", "-t") and args: args.pop(0)
    elif a in ("-i", "-s", "--login", "--shell"): login = True
    elif a in ("-V", "--version"): print("sudo (fridae)"); sys.exit(0)
    elif a in ("-v", "-k", "-K", "-l", "--validate", "--list", "--reset-timestamp") and not args: sys.exit(0)
while args and "=" in args[0] and args[0].split("=")[0].isidentifier():
    k, v = args.pop(0).split("=", 1); env[k] = v
if login: args = ["/bin/bash"] + (["-c", " ".join(args)] if args else [])
if not args: sys.exit("usage: sudo command")
s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
try: s.connect("%s")
except OSError: sys.exit("sudo: not ready yet, try again in a few seconds")
body = json.dumps({"argv": args, "cwd": os.getcwd(), "env": env, "user": user}).encode()
socket.send_fds(s, [struct.pack("!I", len(body))], [0, 1, 2]); s.sendall(body)
for sig in (signal.SIGTSTP,): signal.signal(sig, signal.SIG_IGN)
try: said = s.recv(16)
except KeyboardInterrupt: sys.exit(130)
sys.exit(int(said or b"1"))
''' % (sys.executable, SOCK)

def one(c):
    try:
        head, fds, _, _ = socket.recv_fds(c, 4, 3)
        size, body = struct.unpack("!I", head)[0], b""
        while len(body) < min(size, 1 << 20):
            got = c.recv(65536)
            if not got: return
            body += got
        a = json.loads(body); who = pwd.getpwnam(a["user"])
        env = {k: str(v) for k, v in a["env"].items()}
        env.update(HOME=who.pw_dir, USER=who.pw_name, LOGNAME=who.pw_name, PATH="/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin")
        env.setdefault("DEBIAN_FRONTEND", "noninteractive")
        cwd = a["cwd"] if os.path.isdir(a["cwd"]) else "/"
        code = 1
        try:
            p = subprocess.Popen(a["argv"], stdin=fds[0], stdout=fds[1], stderr=fds[2], cwd=cwd, env=env, start_new_session=True, user=who.pw_uid, group=who.pw_gid, extra_groups=[])
        except OSError as e:
            os.write(fds[2], ("sudo: %s: %s\n" % (a["argv"][0], e.strerror)).encode()); code = 127
        else:
            def gone():
                try:
                    if not c.recv(1): os.killpg(p.pid, signal.SIGTERM)
                except OSError: pass
            threading.Thread(target=gone, daemon=True).start()
            code = p.wait(); code = 128 - code if code < 0 else code
        c.sendall(str(code).encode())
    except Exception as e: print(e, file=sys.stderr)
    finally:
        for f in locals().get("fds") or []: os.close(f)
        c.close()

try:
    t = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM); t.connect(SOCK); sys.exit(0)
except OSError: pass
try: os.unlink(SOCK)
except OSError: pass
s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM); s.bind(SOCK); os.chmod(SOCK, 0o666); s.listen(16)
with open("/usr/local/bin/sudo", "w") as f: f.write(SHIM)
os.chmod("/usr/local/bin/sudo", 0o755)
while True:
    c, _ = s.accept(); threading.Thread(target=one, args=(c,), daemon=True).start()
