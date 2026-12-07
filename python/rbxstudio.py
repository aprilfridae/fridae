"""Direct client for Roblox Studio's MCP server (stdio JSON-RPC with chunked checksummed fetch)."""
import json, os, queue, re, subprocess, sys, threading, time

from rbxpaths import NO_STUDIO_HERE, STUDIO_HERE, VERSION, KitError, no_window

PAGE = 60000
CODE_LIMIT = 60000
STUDIO_OFF = ("Studio is off for this run (FRIDAE_NO_STUDIO is set): nothing reads or changes a Roblox Studio place."
              if STUDIO_HERE else NO_STUDIO_HERE)
_ESCAPES = {"\\": "\\\\", '"': '\\"', "\n": "\\n", "\r": "\\r"}


class StudioError(KitError):
    pass

def studio_off():
    return bool(os.environ.get("FRIDAE_NO_STUDIO")) or not STUDIO_HERE

def launcher():
    if studio_off():
        return None
    path = os.environ.get("RBXKIT_STUDIO_MCP")
    if not path and os.name == "nt":
        path = os.path.join(os.environ.get("LOCALAPPDATA", ""), "Roblox", "mcp.bat")
    if not path and sys.platform == "darwin":
        path = "/Applications/RobloxStudio.app/Contents/MacOS/StudioMCP"
    return path if path and os.path.exists(path) else None

def available():
    return launcher() is not None

def lua_string(text):
    return '"' + re.sub(r'[\\"\x00-\x1f\x7f]', lambda m: _ESCAPES.get(m.group()) or "\\x%02x" % ord(m.group()), text) + '"'


class Studio:
    def __init__(self, datamodel="Edit"):
        self.studio_id = os.environ.get("RBXKIT_STUDIO_ID") or None
        self.datamodel, self.info, self.page, self.proc = datamodel, {}, PAGE, None
        self._q, self._n, self._schemas = queue.Queue(), 0, None

    def __enter__(self):
        if studio_off():
            raise StudioError(STUDIO_OFF)
        path = launcher()
        if not path:
            raise StudioError("Roblox Studio's MCP server was not found (no mcp.bat in %LOCALAPPDATA%\\Roblox). Install or "
                              "update Roblox Studio and switch on the MCP server in its Assistant settings.")
        cmd = (["cmd.exe", "/c", path] if path.lower().endswith((".bat", ".cmd")) else
               [sys.executable, path] if path.lower().endswith(".py") else
               [path, "--stdio"] if os.path.basename(path) == "StudioMCP" else [path])
        try:
            self.proc = subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                                         creationflags=no_window())
        except OSError as e:
            raise StudioError("Could not start Roblox Studio's MCP server: %s" % e)
        threading.Thread(target=self._read, daemon=True).start()
        try:
            self._request("initialize", {"protocolVersion": "2024-11-05", "capabilities": {},
                                         "clientInfo": {"name": "rbxkit", "version": VERSION}}, 20)
            self._send({"jsonrpc": "2.0", "method": "notifications/initialized"})
        except Exception:
            self.close()
            raise
        return self

    def __exit__(self, *exc):
        self.close()

    def close(self):
        p, self.proc = self.proc, None
        if not p:
            return
        try:
            p.stdin.close()
        except OSError:
            pass
        try:
            p.wait(timeout=1.5)
        except subprocess.TimeoutExpired:
            if os.name == "nt":
                subprocess.run(["taskkill", "/F", "/T", "/PID", str(p.pid)], capture_output=True, creationflags=no_window())
            else:
                p.kill()
            try:
                p.wait(timeout=5)
            except subprocess.TimeoutExpired:
                pass

    def _read(self):
        try:
            for line in self.proc.stdout:
                self._q.put(line)
        except (OSError, ValueError, AttributeError):
            pass
        self._q.put(None)

    def _send(self, msg):
        try:
            self.proc.stdin.write((json.dumps(msg) + "\n").encode("utf-8"))
            self.proc.stdin.flush()
        except (OSError, AttributeError):
            raise StudioError("The connection to Roblox Studio's MCP server closed.")

    def _request(self, method, params, timeout):
        if not self.proc:
            raise StudioError("Not connected: use `with Studio() as s:`.")
        self._n += 1
        mid, deadline = self._n, time.time() + timeout
        self._send({"jsonrpc": "2.0", "id": mid, "method": method, "params": params})
        while True:
            left = deadline - time.time()
            if left <= 0:
                raise StudioError("Roblox Studio did not answer within %d seconds (%s)." % (timeout, method))
            try:
                line = self._q.get(timeout=left)
            except queue.Empty:
                continue
            if line is None:
                raise StudioError("Roblox Studio's MCP server stopped.")
            try:
                msg = json.loads(line.decode("utf-8", "replace"))
            except ValueError:
                continue
            if not isinstance(msg, dict) or msg.get("id") != mid:
                continue
            if msg.get("error"):
                err = msg["error"]
                raise StudioError("Roblox Studio refused %s: %s" % (method, err.get("message") if isinstance(err, dict) else err))
            return msg.get("result") or {}

    def tools(self):
        if self._schemas is None:
            res = self._request("tools/list", {}, 30)
            self._schemas = {t["name"]: (t.get("inputSchema") or {}) for t in res.get("tools") or []}
        return self._schemas

    def studios(self):
        text = self._call("list_roblox_studios", {}, 30)
        try:
            data = json.loads(text)
        except ValueError:
            raise StudioError("Could not read Studio's list of windows: %s" % text[:200])
        found = data.get("studios") if isinstance(data, dict) else data
        return [s for s in (found or []) if isinstance(s, dict)]

    def pick(self):
        if self.studio_id:
            return self.studio_id
        found = self.studios()
        if not found:
            raise StudioError("Roblox Studio is not connected. Open Studio with the place loaded and check that the MCP "
                              "server is switched on in its Assistant settings.")
        if len(found) > 1:
            active = [s for s in found if s.get("active") or s.get("isActive") or s.get("focused")]
            if len(active) != 1:
                names = "; ".join("%s = %s" % (s.get("id"), s.get("name")) for s in found)
                raise StudioError("Several Studio windows are open (%s). Close the others, or set RBXKIT_STUDIO_ID to the id "
                                  "of the one to use." % names)
            found = active
        self.studio_id, self.info = str(found[0].get("id")), found[0]
        return self.studio_id

    def _call(self, tool, args, timeout):
        res = self._request("tools/call", {"name": tool, "arguments": args}, timeout)
        text = "\n".join(c.get("text", "") for c in res.get("content") or [] if c.get("type") == "text")
        if res.get("isError"):
            raise StudioError(text.strip() or "Roblox Studio reported an error from %s." % tool)
        return text

    def call(self, tool, args=None, timeout=120):
        args, schema = dict(args or {}), self.tools().get(tool)
        if schema is None:
            raise StudioError("Roblox Studio has no tool called %s." % tool)
        if "studio_id" in (schema.get("properties") or {}) and "studio_id" not in args:
            args["studio_id"] = self.pick()
        return self._call(tool, args, timeout)

    def state(self):
        return self.call("get_studio_state", {}, 30)

    def run_luau(self, code, timeout=120):
        return self.call("execute_luau", {"code": code, "datamodel_type": self.datamodel}, timeout)

    def fetch(self, code, timeout=180):
        page, token = self.page, "p%d_%d" % (int(time.time() * 1000), self._n)
        head = self.run_luau(_STORE % (code, token), timeout)
        m = re.search(r"RBXKIT<(\d+),(\d+)>", head)
        if not m:
            raise StudioError(head.strip()[:2000] or "Studio returned nothing.")
        size, check = int(m.group(1)), int(m.group(2))
        try:
            while page >= 200:
                for as_hex in (False, True):
                    data = self._pages(token, size, page // 2 if as_hex else page, as_hex)
                    if len(data) == size and sum(data) % 4294967296 == check:
                        self.page = page
                        return data.decode("utf-8", "replace")
                page //= 4
            raise StudioError("A result of %d bytes did not come back from Studio intact." % size)
        finally:
            try:
                self.run_luau("if shared.__rbxkit then shared.__rbxkit[%s] = nil end return 'ok'" % lua_string(token), 30)
            except StudioError:
                pass

    def _pages(self, token, size, page, as_hex):
        data, at = b"", 1
        while at <= size:
            text = self.run_luau(_PAGE % (lua_string(token), at, page, "true" if as_hex else "false"), 60)
            m, end = re.search(r"RBXKIT<(\d+)>", text), text.rfind("<END>")
            if not m or end < m.end():
                return b""
            body = text[m.end():end]
            try:
                data += bytes.fromhex(body) if as_hex else body.encode("utf-8")
            except ValueError:
                return b""
            nxt = int(m.group(1)) + 1
            if nxt <= at:
                return b""
            at = nxt
        return data

    def measure(self, most=4_000_000):
        def whole(n):
            try:
                text = self.run_luau("return string.rep('x', %d) .. '<END>'" % n)
                return text.count("x") == n and "<END>" in text
            except StudioError:
                return False

        good, bad, n = 0, None, 1000
        while n <= most and bad is None:
            good, n, bad = (n, n * 2, None) if whole(n) else (good, n, n)
        while bad and bad - good > max(100, good // 50):
            mid = (good + bad) // 2
            good, bad = (mid, bad) if whole(mid) else (good, mid)
        return good, bad


_STORE = """local __v = (function()
%s
end)()
if type(__v) ~= "string" then
	local ok, enc = pcall(function() return game:GetService("HttpService"):JSONEncode(__v) end)
	__v = ok and enc or tostring(__v)
end
shared.__rbxkit = shared.__rbxkit or {}
shared.__rbxkit["%s"] = __v
local sum = 0
for i = 1, #__v, 4000 do
	local b = { string.byte(__v, i, math.min(#__v, i + 3999)) }
	for k = 1, #b do sum += b[k] end
	sum %%= 4294967296
end
return "RBXKIT<" .. #__v .. "," .. sum .. ">"
"""

_PAGE = """local s = (shared.__rbxkit or {})[%s]
if not s then error("rbxkit: the stored result is gone") end
local i, n, hex = %d, %d, %s
local j = math.min(#s, i + n - 1)
while j < #s and j > i do
	local b = string.byte(s, j + 1)
	if b >= 128 and b < 192 then j -= 1 else break end
end
local part = string.sub(s, i, j)
if hex then part = string.gsub(part, ".", function(c) return string.format("%%02x", string.byte(c)) end) end
return "RBXKIT<" .. j .. ">" .. part .. "<END>"
"""

def _cmd(a):
    with Studio(datamodel=a.datamodel) as s:
        if a.list:
            print(json.dumps(s.studios(), indent=1))
        elif a.tools:
            names = a.tools.split(",")
            print(json.dumps({k: v for k, v in s.tools().items() if a.tools == "all" or k in names}, indent=1))
        elif a.measure:
            good, bad = s.measure()
            print(json.dumps({"longest_intact_result": good, "first_cut_or_failed": bad,
                              "note": "characters returned whole by one execute_luau call" if bad else
                                      "no limit found up to this length"}, indent=1))
        else:
            code = sys.stdin.read() if a.code == "-" else a.code
            if not code:
                sys.exit("give the Luau to run, or - to read it from stdin")
            if os.path.isfile(code):
                with open(code, encoding="utf-8") as f:
                    code = f.read()
            print(s.fetch(code, timeout=a.timeout) if a.whole else s.run_luau(code, timeout=a.timeout))

def register(sub):
    g = sub.add_parser("studio", help="run Luau in the open Roblox Studio and print the result")
    g.add_argument("code", nargs="?", help="Luau source, a .lua file, or - for stdin")
    g.add_argument("--datamodel", choices=["Edit", "Client", "Server"], default="Edit")
    g.add_argument("--whole", action="store_true", help="collect a long result in pages so none of it is cut")
    g.add_argument("--timeout", type=int, default=120)
    g.add_argument("--list", action="store_true", help="list the open Studio windows")
    g.add_argument("--tools", help="print Studio's tool schemas: 'all' or names separated by commas")
    g.add_argument("--measure", action="store_true", help="find how long a result Studio returns intact")
    g.set_defaults(fn=_cmd)
