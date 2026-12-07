"""Code map: Graphify-based code graph + Roblox require()/remote links."""
import contextlib, fnmatch, io, json, os, re, sys, time
from collections import deque
from contextlib import redirect_stderr, redirect_stdout
import rbxpaths

CLEANER, MAX_FILES, MAX_DOCS, MAX_BYTES, DRAW_FILES = 4, 3000, 80, 512 * 1024, 140
SKIP_DIRS = {
    "node_modules", "Packages", "DevPackages", "ServerPackages", "venv", ".venv", "env", "__pycache__",
    "build", "dist", "target", "out", "art", "promo", "store_art", "work", "mockups", "vendor",
    "graphify-out", "site-packages", "Pods", "DerivedData", "build-out", "_internal", "coverage",
    "obj", "bin", "Intermediate", "Saved", "Library", "logs", "tmp", "temp", "__pypackages__",
    "storybook-static", "wheels", "htmlcov",
}
SKIP_DIR_SUFFIXES = (".egg-info", ".dist-info", ".app", ".framework", ".xcframework", ".dSYM",
                     ".xcarchive", ".xcodeproj", ".xcworkspace", ".bundle")
MINIFIED_SUFFIXES = (".min.js", ".min.mjs", ".min.cjs", ".bundle.js", ".bundle.mjs", ".chunk.js")
DOC_EXTS, LUAU = {".md", ".mdx"}, {".lua", ".luau"}
LEAVE_OUT = {".json", ".yaml", ".yml", ".txt", ".css", ".sql", ".sln", ".csproj", ".xaml", ".html"}
_NAME = re.compile(r"[A-Za-z_][A-Za-z0-9_]*")
_NUM = re.compile(r"0[xX][0-9A-Fa-f_]+|0[bB][01_]+|(\d[\d_]*\.?[\d_]*|\.\d[\d_]*)([eE][+-]?\d+)?")
_OPS = ["...", "..=", "//=", "::", "->", "==", "~=", "<=", ">=", "..", "+=", "-=", "*=", "/=", "%=", "^=", "//"]
_EXPR_BEFORE = {"=", "(", ",", "{", "[", "return", "and", "or", "not", "==", "~=", "<", ">", "<=", ">=", "..", "+",
                "-", "*", "/", "//", "%", "^", "#", "then", "else", "do", "in", ":", ";"}
SERVICES = {"ReplicatedStorage", "ServerScriptService", "StarterGui", "StarterPlayer", "ServerStorage",
            "ReplicatedFirst", "Workspace", "StarterPack", "Lighting", "SoundService", "Teams", "Chat"}
_FIRE = {"FireServer", "FireClient", "FireAllClients", "InvokeServer", "InvokeClient"}
_ANSWER = {"OnServerEvent", "OnClientEvent", "OnServerInvoke", "OnClientInvoke"}
_REMOTE_SUFFIX = re.compile(r"(Remote|RemoteEvent|RemoteFunction|Event|Function|RE|RF)$")

def code_exts():
    try:
        from graphify.detect import CODE_EXTENSIONS
        return set(CODE_EXTENSIONS) - LEAVE_OUT
    except Exception:
        return {".py", ".ts", ".tsx", ".js", ".jsx", ".mjs", ".go", ".rs", ".java", ".c", ".h", ".cpp", ".hpp",
                ".cs", ".rb", ".swift", ".kt", ".lua", ".luau", ".php", ".dart", ".vue", ".svelte", ".sh"}

# ------------------------------------------------------------------ Luau -> Lua cleaner (preserves line numbers)
class Tok:
    __slots__ = ("kind", "text", "pre", "line")
    def __init__(self, kind, text, pre, line): self.kind, self.text, self.pre, self.line = kind, text, pre, line
    def __repr__(self): return "Tok(%s,%r)" % (self.kind, self.text)

def _long_bracket(src, i):
    if not (m := re.match(r"\[(=*)\[", src[i:])):
        return -1
    close = "]" + m.group(1) + "]"
    j = src.find(close, i + len(m.group(0)))
    return len(src) if j < 0 else j + len(close)

def _skip_quoted(src, j, quote, n):
    while j < n and src[j] != quote and src[j] != "\n":
        j += 2 if src[j] == "\\" else 1
    return j

def _istr_end(src, i):
    n, j = len(src), i + 1
    while j < n and src[j] != "`":
        if src[j] == "\\":
            j += 2
        elif src[j] == "{":
            depth, j = 1, j + 1
            while j < n and depth:
                c = src[j]
                if c == "`":
                    j = _istr_end(src, j)
                elif c in "\"'":
                    j = _skip_quoted(src, j + 1, c, n) + 1
                else:
                    depth += 1 if c == "{" else (-1 if c == "}" else 0)
                    j += 1
        else:
            j += 1
    return min(j + 1, n)

def tokenize(src):
    toks, i, n, pre, line = [], 0, len(src), "", 1
    while i < n:
        c = src[i]
        if c in " \t\r\n\f\v":
            j = i
            while j < n and src[j] in " \t\r\n\f\v":
                j += 1
            pre, i = pre + src[i:j], j
            continue
        if src.startswith("--", i):
            j = _long_bracket(src, i + 2) if src.startswith("[", i + 2) else -1
            if j < 0:
                j = src.find("\n", i)
                j = n if j < 0 else j
            pre, i = pre + src[i:j], j
            continue
        line += pre.count("\n")
        start = i
        if c in "\"'":
            i, kind = min(_skip_quoted(src, i + 1, c, n) + 1, n), "str"
        elif c == "`":
            i, kind = _istr_end(src, i), "istr"
        elif c == "[" and (lb := _long_bracket(src, i)) > 0:
            i, kind = lb, "str"
        elif (c.isalpha() or c == "_") and (m := _NAME.match(src, i)):
            i, kind = m.end(), "name"
        elif (c.isdigit() or (c == "." and i + 1 < n and src[i + 1].isdigit())) and (m := _NUM.match(src, i)):
            i, kind = m.end(), "num"
        else:
            op = next((o for o in _OPS if src.startswith(o, i)), None)
            i, kind = i + (len(op) if op else 1), "op"
        toks.append(Tok(kind, src[start:i], pre, line))
        line, pre = line + src[start:i].count("\n"), ""
    toks.append(Tok("eof", "", pre, line + pre.count("\n")))
    return toks + [Tok("eof", "", "", toks[-1].line) for _ in range(4)]

def _blank(text):
    return re.sub(r"[^\n]", " ", text)

class _Cleaner:
    def __init__(self, toks): self.t = toks
    def at(self, i, text): return i < len(self.t) and self.t[i].text == text and self.t[i].kind in ("op", "name")

    def kill(self, a, b):
        for k in range(a, b):
            if self.t[k].kind != "eof":
                self.t[k].text = _blank(self.t[k].text)

    def balanced(self, i, open_, close):
        depth = 0
        while i < len(self.t) and self.t[i].kind != "eof":
            if self.at(i, open_):
                depth += 1
            elif self.at(i, close) or (close == ">" and depth == 1 and self.at(i, ">=")):
                if self.t[i].text == ">=":
                    self.t[i].text = ">"
                    self.t.insert(i + 1, Tok("op", "=", "", self.t[i].line))
                depth -= 1
                if depth == 0:
                    return i + 1
            i += 1
        return i

    def skip_type(self, i):
        t = self.t
        i += int(self.at(i, "|") or self.at(i, "&"))
        while i < len(t) and t[i].kind != "eof":
            if self.at(i, "<"):
                i = self.balanced(i, "<", ">")
            if self.at(i, "("):
                i = self.balanced(i, "(", ")")
            elif self.at(i, "{"):
                i = self.balanced(i, "{", "}")
            elif self.at(i, "typeof") and self.at(i + 1, "("):
                i = self.balanced(i + 1, "(", ")")
            elif self.at(i, "..."):
                i += 1
                if t[i].kind == "name" or self.at(i, "(") or self.at(i, "{"):
                    continue
            elif t[i].kind in ("name", "str"):
                i += 1
                while self.at(i, ".") and t[i + 1].kind == "name":
                    i += 2
                if self.at(i, "<"):
                    i = self.balanced(i, "<", ">")
            else:
                return i
            while self.at(i, "?"):
                i += 1
            if self.at(i, "->") or self.at(i, "|") or self.at(i, "&"):
                i += 1
                continue
            return i
        return i

    def names(self, i):
        t = self.t
        while i < len(t) and (t[i].kind == "name" or self.at(i, "...")):
            i += 1
            if self.at(i, ":"):
                j = self.skip_type(i + 1)
                self.kill(i, j)
                i = j
            if self.at(i, "<") and t[i + 1].kind == "name" and self.at(i + 2, ">"):
                i += 3
            if not self.at(i, ","):
                break
            i += 1
        return i

    def function(self, i):
        t, i = self.t, i + 1
        while t[i].kind == "name" or self.at(i, ".") or self.at(i, ":"):
            i += 1
        if self.at(i, "<"):
            j = self.balanced(i, "<", ">")
            self.kill(i, j)
            i = j
        if not self.at(i, "("):
            return
        i = self.names(i + 1)
        if self.at(i, ")") and self.at(i + 1, ":"):
            self.kill(i + 1, self.skip_type(i + 2))

    def type_statement(self, i):
        t, j = self.t, i + int(self.t[i].text == "export")
        if not (self.at(j, "type") and t[j + 1].kind == "name"):
            return False
        k = self.balanced(j + 2, "<", ">") if self.at(j + 2, "<") else j + 2
        if not self.at(k, "="):
            return False
        self.kill(i, self.skip_type(k + 1))
        return True

    def run(self):
        t, ifx, prev, i = self.t, [], None, 0
        while i < len(t) and t[i].kind != "eof":
            tok = t[i]
            if tok.kind == "op" and tok.text == "@" and t[i + 1].kind == "name":
                self.kill(i, i + 2)
                i += 2
                continue
            if tok.kind == "name":
                first = prev is None or "\n" in tok.pre or (prev.kind == "op" and prev.text == ";")
                if tok.text in ("type", "export") and first and self.type_statement(i):
                    while i < len(t) and not t[i].text.strip() and t[i].kind != "eof":
                        i += 1
                    continue
                if (tok.text == "local" and not self.at(i + 1, "function")) or tok.text == "for":
                    i = self.names(i + 1)
                    prev = t[i - 1]
                    continue
                if tok.text == "function":
                    self.function(i)
                if tok.text == "continue" and (prev is None or "\n" in tok.pre or prev.text in ("then", "do", "else", ";", "end")) \
                        and ("\n" in t[i + 1].pre or t[i + 1].kind == "eof" or t[i + 1].text in ("end", ";", "else", "elseif", "until")):
                    tok.text = "break"
                block = bool(ifx) and isinstance(ifx[-1], list)
                if tok.text == "if" and prev is not None and prev.text in _EXPR_BEFORE and prev.text not in ("then", "else", "do", ";") \
                        and not ("\n" in tok.pre and prev.text == ")"):
                    tok.text = "  "
                    ifx.append("then")
                elif tok.text == "function" and ifx:
                    if block: ifx[-1][1] += 1
                    else: ifx.append(["block", 1])
                elif block and tok.text in ("if", "do", "repeat"):
                    ifx[-1][1] += 1
                elif block and tok.text in ("end", "until"):
                    ifx[-1][1] -= 1
                    if ifx[-1][1] == 0:
                        ifx.pop()
                elif ifx and not block and tok.text == "then" and ifx[-1] == "then":
                    tok.text, ifx[-1] = "and", "else"
                elif ifx and not block and tok.text == "elseif" and ifx[-1] == "else":
                    tok.text, ifx[-1] = "or", "then"
                elif ifx and not block and tok.text == "else" and ifx[-1] == "else":
                    tok.text = "or"
                    ifx.pop()
            elif tok.kind == "op":
                if tok.text == "::" and t[i + 1].kind == "name" and self.at(i + 2, "::"):
                    i, prev = i + 3, t[i + 2]
                    continue
                if tok.text == "::":
                    j = self.skip_type(i + 1)
                    self.kill(i, j)
                    i = j
                    continue
                if tok.text in ("+=", "-=", "*=", "/=", "%=", "^=", "//=", "..="):
                    tok.text = {"..=": '= "" ..', "+=": "= 0 +", "-=": "= 0 -"}.get(tok.text, "= 1 " + tok.text[0])
            elif tok.kind == "istr":
                tok.text = "[[" + _blank(tok.text[1:-1]) + "]]" if len(tok.text) >= 2 else '""'
            elif tok.kind == "num" and ("_" in tok.text or tok.text[:2] in ("0b", "0B")):
                s = tok.text.replace("_", "")
                if s[:2] in ("0b", "0B"):
                    try: s = str(int(s[2:] or "0", 2))
                    except ValueError: s = "0"
                tok.text = s
            if tok.text.strip():
                prev = tok
            i += 1
        return "".join(x.pre + x.text for x in t)

def clean_luau(src):
    out = _Cleaner(tokenize(src)).run()
    return out if out.count("\n") == src.count("\n") else src

# ------------------------------------------------------------------ shadow copy & walk
def _is_minified(path, name, ext, size):
    if ext not in (".js", ".mjs", ".cjs"):
        return False
    if name.lower().endswith(MINIFIED_SUFFIXES):
        return True
    if size <= 8192:
        return False
    try:
        with open(path, "rb") as f:
            sample = f.read(4096).decode("utf-8", errors="ignore")
    except OSError:
        return False
    if not sample:
        return False
    nl = sample.count("\n")
    return nl == 0 or (len(sample) / (nl + 1)) > 400 or any(len(line) > 2000 for line in sample.splitlines())

def _load_gitignore(dirpath):
    p = os.path.join(dirpath, ".gitignore")
    if not os.path.isfile(p):
        return ()
    rules = []
    try:
        with open(p, encoding="utf-8", errors="replace") as f:
            for raw in f:
                line = raw.rstrip("\r\n")
                if not line.strip() or line.lstrip().startswith("#"):
                    continue
                if not line.endswith("\\ "):
                    line = line.rstrip(" \t")
                line = line.replace("\\#", "#").replace("\\!", "!").replace("\\ ", " ")
                neg, line = (True, line[1:]) if line.startswith("!") else (False, line)
                dir_only, line = (True, line.rstrip("/")) if line.endswith("/") else (False, line)
                anchored, line = (True, line.lstrip("/")) if line.startswith("/") else (False, line)
                if line:
                    rules.append((neg, dir_only, anchored or ("/" in line), line))
    except OSError:
        return ()
    return tuple(rules)

def _match_pattern(target, pat):
    fn = fnmatch.fnmatchcase if os.name != "nt" else fnmatch.fnmatch
    if fn(target, pat) or (pat.startswith("**/") and fn(target, pat[3:])):
        return True
    if pat.endswith("/**"):
        prefix = pat[:-3]
        return target == prefix or target.startswith(prefix + "/")
    return False

def _gitignored(rel_from_root, is_dir, rule_stack):
    ignored = False
    for base_prefix, rules in rule_stack:
        if base_prefix:
            if not rel_from_root.startswith(base_prefix + "/"):
                continue
            sub = rel_from_root[len(base_prefix) + 1:]
        else:
            sub = rel_from_root
        base = sub.rsplit("/", 1)[-1]
        for negated, dir_only, has_slash, pat in rules:
            if (not dir_only or is_dir) and _match_pattern(sub if has_slash else base, pat):
                ignored = not negated
    return ignored

def _walk(project):
    exts, found, docs_count, q = code_exts() | DOC_EXTS, [], 0, deque([("", ())])
    while q:
        rel_dir, stack = q.popleft()
        cur_dir = os.path.join(project, rel_dir) if rel_dir else project
        if rules := _load_gitignore(cur_dir):
            stack = stack + ((rel_dir, rules),)
        try:
            with os.scandir(cur_dir) as it:
                entries = sorted(it, key=lambda e: e.name)
        except OSError:
            continue
        subdirs = []
        for e in entries:
            if e.name.startswith("."):
                continue
            try:
                if e.is_symlink():
                    continue
                is_dir = e.is_dir(follow_symlinks=False)
            except OSError:
                continue
            rel = (rel_dir + "/" + e.name) if rel_dir else e.name
            if is_dir:
                if e.name not in SKIP_DIRS and not e.name.endswith(SKIP_DIR_SUFFIXES) and not _gitignored(rel, True, stack):
                    subdirs.append((rel, stack))
                continue
            ext = os.path.splitext(e.name)[1].lower()
            if ext not in exts or (ext in DOC_EXTS and docs_count >= MAX_DOCS) or _gitignored(rel, False, stack):
                continue
            try: st = e.stat(follow_symlinks=False)
            except OSError: continue
            if st.st_size > MAX_BYTES or _is_minified(e.path, e.name, ext, st.st_size):
                continue
            docs_count += ext in DOC_EXTS
            found.append((rel, st))
            if len(found) >= MAX_FILES:
                return found
        q.extend(subdirs)
    return found

def _prune_empty_parents(path, stop_dir):
    cur, stop_abs = os.path.dirname(path), os.path.abspath(stop_dir)
    while os.path.abspath(cur) != stop_abs and os.path.abspath(cur).startswith(stop_abs + os.sep):
        try: os.rmdir(cur)
        except OSError: break
        cur = os.path.dirname(cur)

def _rojo_sig(project):
    try:
        names = sorted(f for f in os.listdir(project) if f.endswith(".project.json"))
    except OSError:
        return []
    for n in names[:1]:
        with contextlib.suppress(OSError):
            st = os.stat(os.path.join(project, n))
            return [[n, st.st_size, int(st.st_mtime)]]
    return []

def _sync_shadow(project, out_dir):
    shadow, record_path = os.path.join(out_dir, "shadow"), os.path.join(out_dir, "sync.json")
    old_record = rbxpaths.read_json(record_path, {})
    upgrade = bool(old_record) and old_record.get("cleaner") != CLEANER
    seen, now, rels, changed = ({} if upgrade else old_record.get("files", {})), {}, [], 0
    for rel, st in _walk(project):
        rels.append(rel)
        key, dst = "%d:%d" % (st.st_size, int(st.st_mtime)), os.path.join(shadow, rel)
        now[rel] = key
        if seen.get(rel) == key and os.path.exists(dst):
            continue
        try:
            with open(os.path.join(project, rel), encoding="utf-8", errors="replace") as f:
                text = f.read()
        except OSError:
            continue
        if os.path.splitext(rel)[1].lower() in LUAU:
            text = clean_luau(text)
        os.makedirs(os.path.dirname(dst), exist_ok=True)
        with open(dst, "w", encoding="utf-8") as f:
            f.write(text)
        changed += 1
    stale = set(old_record.get("files", ())) - set(now)
    if upgrade and os.path.isdir(shadow):
        stale |= {rel for root, _, fs in os.walk(shadow) for f in fs
                  if (rel := os.path.relpath(os.path.join(root, f), shadow).replace(os.sep, "/")) not in now}
    for rel in stale:
        dst = os.path.join(shadow, rel)
        with contextlib.suppress(OSError):
            os.remove(dst)
            changed += 1
            _prune_empty_parents(dst, shadow)
    rojo = _rojo_sig(project)
    changed += int(bool(old_record) and old_record.get("rojo", []) != rojo)
    os.makedirs(shadow, exist_ok=True)
    rbxpaths.write_json(record_path, {"cleaner": CLEANER, "rojo": rojo, "files": now})
    return len(now), changed, rels

def sync_shadow(project, out_dir):
    return _sync_shadow(project, out_dir)[:2]

# ------------------------------------------------------------------ Graphify runner
def _graphify_env(out_dir):
    out_val = os.path.join(out_dir, "out")
    os.environ["GRAPHIFY_OUT"] = out_val
    out_name = os.path.basename(os.path.normpath(out_val))
    for name, mod in list(sys.modules.items()):
        if name == "graphify" or name.startswith("graphify."):
            for attr, val in (("GRAPHIFY_OUT", out_val), ("_GRAPHIFY_OUT", out_val), ("GRAPHIFY_OUT_NAME", out_name)):
                if hasattr(mod, attr):
                    setattr(mod, attr, val)
    os.environ.update({
        "GRAPHIFY_BACKEND": "none", "GRAPHIFY_QUERY_LOG_DISABLE": "1", "GRAPHIFY_NO_CTA": "1",
        "GRAPHIFY_NO_TIPS": "1", "GRAPHIFY_NO_AUTO_REFRESH": "1", "GRAPHIFY_VIZ_NODE_LIMIT": "0",
        "GRAPHIFY_MAX_WORKERS": "1", "PYTHONHASHSEED": os.environ.get("PYTHONHASHSEED", "0"),
    })
    for k in ("GEMINI_API_KEY", "GOOGLE_API_KEY", "MOONSHOT_API_KEY", "DEEPSEEK_API_KEY", "ANTHROPIC_API_KEY", "OPENAI_API_KEY"):
        os.environ.pop(k, None)

def run_graphify(argv):
    from graphify.__main__ import _run_cli
    buf, old, code = io.StringIO(), sys.argv, 0
    sys.argv = ["graphify"] + list(argv)
    try:
        with redirect_stdout(buf), redirect_stderr(buf):
            _run_cli()
    except SystemExit as e:
        code = e.code if isinstance(e.code, int) else (0 if e.code is None else 1)
    finally:
        sys.argv = old
    return code, buf.getvalue()

# ------------------------------------------------------------------ Roblox require() & remotes
def _rojo_roots(project):
    roots = {}
    cands = sorted((f for f in os.listdir(project) if f.endswith(".project.json")),
                   key=lambda f: (f != "default.project.json", f)) if os.path.isdir(project) else []
    for name in cands[:1]:
        def walk(node, inst):
            if isinstance(node, dict):
                if isinstance(node.get("$path"), str):
                    roots[os.path.normpath(node["$path"]).replace(os.sep, "/").strip("./") or "."] = inst
                for k, v in node.items():
                    if not k.startswith("$"):
                        walk(v, inst + [k])
        walk(rbxpaths.read_json(os.path.join(project, name), {}).get("tree") or {}, [])
    if roots:
        return roots
    for base in ("src", "."):
        d = os.path.join(project, base)
        if os.path.isdir(d) and (svcs := [s for s in os.listdir(d) if s in SERVICES and os.path.isdir(os.path.join(d, s))]):
            return {(s if base == "." else base + "/" + s): [s] for s in svcs}
    return {}

def instance_path(rel, roots):
    cands = [(f, inst) for f, inst in roots.items() if f == "." or rel == f or rel.startswith(f + "/")]
    if not cands:
        return None
    folder, inst = max(cands, key=lambda x: len(x[0]))
    parts = [p for p in (rel if folder == "." else rel[len(folder):].lstrip("/")).split("/") if p]
    if not parts:
        return list(inst)
    name = re.sub(r"(\.server|\.client)?\.(luau|lua)$", "", parts[-1])
    return list(inst) + parts[:-1] + ([] if name == "init" else [name])

class _Chains:
    def __init__(self, toks, me):
        self.t = [x for x in toks if x.kind != "eof"] + [toks[-1]]
        self.me, self.vars, self.requires, self.remotes = me, {}, [], []

    def at(self, i, text): return self.t[i].text == text and self.t[i].kind in ("op", "name")

    def chain(self, i):
        t = self.t
        if t[i].kind != "name" or (i > 0 and t[i - 1].text in (".", ":")):
            return None
        base, known = t[i].text, True
        if base == "game": path = []
        elif base == "workspace": path = ["Workspace"]
        elif base == "script": path = list(self.me) if self.me else ["?"]
        elif base in self.vars and self.vars[base][0] == "inst": path = list(self.vars[base][1])
        elif base in SERVICES: path = [base]
        else: path, known = ["?"], False
        steps, i = [base], i + 1
        while True:
            if self.at(i, ".") and t[i + 1].kind == "name":
                n, i = t[i + 1].text, i + 2
            elif self.at(i, ":") and t[i + 1].kind == "name" and t[i + 1].text in ("WaitForChild", "FindFirstChild", "GetService") \
                    and self.at(i + 2, "(") and t[i + 3].kind == "str":
                n, i, depth = t[i + 3].text[1:-1], i + 4, 1
                while depth and t[i].kind != "eof":
                    depth += 1 if self.at(i, "(") else (-1 if self.at(i, ")") else 0)
                    i += 1
            elif self.at(i, "[") and t[i + 1].kind == "str" and self.at(i + 2, "]"):
                n, i = t[i + 1].text[1:-1], i + 3
            else:
                break
            steps.append(n)
            if n == "Parent":
                if path and path[-1] != "?": path.pop()
                else: path.append("?")
            elif n == "PlayerGui": path, known = ["StarterGui"], True
            elif n == "PlayerScripts": path, known = ["StarterPlayer", "StarterPlayerScripts"], True
            elif n in ("LocalPlayer", "Character", "Backpack"): path = ["?"]
            else: path.append(n)
        return path, i, steps, known

    def scan(self):
        t, i = self.t, 0
        while t[i].kind != "eof":
            tok = t[i]
            if tok.kind == "name" and tok.text == "local" and t[i + 1].kind == "name" and t[i + 1].text != "function":
                names, j = [], i + 1
                while t[j].kind == "name":
                    names.append(t[j].text)
                    j += 1
                    if not self.at(j, ","):
                        break
                    j += 1
                if self.at(j, "="):
                    self._bind(names[0], j + 1)
                i = j
                continue
            if tok.kind == "name" and t[i + 1].kind == "op" and t[i + 1].text == "=" \
                    and (i == 0 or t[i - 1].text not in (".", ":", ",", "{", ";", "local")):
                self._bind(tok.text, i + 2)
            if tok.kind == "name" and tok.text == "require" and self.at(i + 1, "("):
                if (c := self.chain(i + 2)) and c[0] and c[0] != ["?"]:
                    self.requires.append((c[0], tok.line))
            if tok.kind == "name" and t[i - 1].text in (":", ".") and (tok.text in _FIRE or tok.text in _ANSWER):
                how = "fires" if tok.text in _FIRE else "answers"
                if ((how == "fires" and t[i - 1].text == ":" and self.at(i + 1, "(")) or
                        (how == "answers" and t[i - 1].text == "." and (self.at(i + 1, ":") or self.at(i + 1, "=")))):
                    if who := self._subject(i - 1):
                        self.remotes.append((who[0], how, tok.line, who[1]))
            i += 1
        return self

    def _bind(self, name, j):
        t, line, found, k = self.t, self.t[j].line, None, j
        while t[k].kind != "eof" and t[k].line == line:
            if t[k].kind == "name" and t[k].text == "require" and self.at(k + 1, "("):
                if (c := self.chain(k + 2)) and c[3]:
                    found = ("inst", c[0])
                k += 2
                continue
            if (c := self.chain(k)) and c[1] > k + 1 and (c[3] or len(c[2]) > 1):
                if c[3]: found = ("inst", c[0])
                elif c[2][-1] != "Parent": found = ("name", c[2][-1])
                k = c[1]
                continue
            if t[k].kind == "str" and t[k - 1].text in ("(", ",") and _NAME.fullmatch(t[k].text[1:-1] or "-"):
                found = ("name", t[k].text[1:-1])
            k += 1
        if found is None: self.vars.pop(name, None)
        else: self.vars[name] = found

    def _subject(self, k):
        t, j = self.t, k - 1
        if self.at(j, "]") and t[j - 1].kind == "str":
            return t[j - 1].text[1:-1], False
        if self.at(j, ")"):
            depth, j2 = 0, j
            while j2 > 0:
                depth += 1 if self.at(j2, ")") else (-1 if self.at(j2, "(") else 0)
                if depth == 0:
                    break
                j2 -= 1
            inner = [x for x in t[j2 + 1:j] if x.text.strip()]
            if inner and inner[0].kind == "str" and t[j2 - 1].kind == "name":
                return inner[0].text[1:-1], False
            if len(inner) == 1 and inner[0].kind == "name":
                return self._named(inner[0].text)
            c = self.chain(j2 + 1) if t[j2 + 1].kind == "name" else None
            return (c[2][-1], False) if c and len(c[2]) > 1 and not any(x.text.strip() for x in t[c[1]:j]) else None
        if t[j].kind == "name":
            return (t[j].text, False) if self.at(j - 1, ".") else self._named(t[j].text)
        return None

    def _named(self, var):
        v = self.vars.get(var)
        if v and v[0] == "name": return v[1], False
        if v and v[0] == "inst" and v[1] and v[1][-1] != "?": return v[1][-1], False
        return var, True

def _resolve(path, by_path, inst):
    if "?" not in path and (hit := by_path.get(tuple(path))):
        return hit[0]
    tail = path[len(path) - path[::-1].index("?"):] if "?" in path else path
    for n in (len(tail), 2, 1):
        if 0 < n <= len(tail) and len(hits := [rels[0] for p, rels in by_path.items() if p[-n:] == tuple(tail[-n:])]) == 1:
            return hits[0]
    return None

def roblox_links(project, rels):
    roots = _rojo_roots(project)
    inst = {r: (instance_path(r, roots) if roots else None) for r in rels if os.path.splitext(r)[1].lower() in LUAU}
    by_path = {}
    for rel, p in inst.items():
        if p:
            by_path.setdefault(tuple(p), []).append(rel)
    requires, raw = [], []
    for rel in inst:
        try:
            with open(os.path.join(project, rel), encoding="utf-8", errors="replace") as f:
                toks = tokenize(clean_luau(f.read()))
        except OSError:
            continue
        c = _Chains(toks, inst[rel]).scan()
        requires += [(rel, to, line) for path, line in c.requires if (to := _resolve(path, by_path, inst)) and to != rel]
        raw += [(rel, name, how, line, guessed) for name, how, line, guessed in c.remotes]
    lower, remotes = {n.lower(): n for _, n, _, _, g in raw if not g}, {}
    for rel, name, how, line, guessed in raw:
        if guessed and not (name := lower.get(name.lower()) or lower.get(_REMOTE_SUFFIX.sub("", name).lower())):
            continue
        remotes.setdefault(name, {"fires": {}, "answers": {}})[how].setdefault(rel, line)
    return sorted(set(requires)), {n: s for n, s in remotes.items() if s["fires"] or s["answers"]}

# ------------------------------------------------------------------ graph augmentation, slim map & build
def add_roblox(graph, requires, remotes):
    nodes = [n for n in graph.get("nodes", []) if n.get("_origin") != "fridae"]
    links = [l for l in graph.get("links", []) if l.get("_origin") != "fridae"]
    ids = {n["id"]: n for n in nodes}
    luau_ids = {n["id"] for n in nodes if os.path.splitext(n.get("source_file") or "")[1].lower() in LUAU}
    links = [l for l in links if not (l.get("relation") == "imports" and l.get("source") in luau_ids
                                      and ids.get(l.get("target"), {}).get("file_type") == "concept")]
    used = {l["source"] for l in links} | {l["target"] for l in links}
    nodes = [n for n in nodes if not (n.get("file_type") == "concept" and n.get("type") == "external" and n["id"] not in used)]
    graph["nodes"], graph["links"] = nodes, links
    files = {}
    for n in nodes:
        if (sf := n.get("source_file")) and n.get("label") == os.path.basename(sf):
            files.setdefault(sf, n["id"])

    def file_id(rel):
        if rel not in files:
            fid = "fridae_file_" + re.sub(r"[^a-z0-9]+", "_", rel.lower()).strip("_")
            nodes.append({"id": fid, "label": os.path.basename(rel), "file_type": "code",
                          "source_file": rel, "source_location": "L1", "_origin": "fridae"})
            files[rel] = fid
        return files[rel]

    def link(a, b, rel_, sf, line):
        links.append({"source": a, "target": b, "relation": rel_, "confidence": "EXTRACTED", "confidence_score": 1.0,
                      "source_file": sf, "source_location": "L%d" % line, "weight": 1.0, "_origin": "fridae"})

    for a, b, line in requires:
        link(file_id(a), file_id(b), "requires", a, line)
    for name, sides in remotes.items():
        rid = "fridae_remote_" + re.sub(r"[^a-z0-9]+", "_", name.lower()).strip("_")
        primary = sides["answers"] or sides["fires"]
        where = next(iter(primary))
        nodes.append({"id": rid, "label": name + " (remote)", "file_type": "code", "node_kind": "remote",
                      "source_file": where, "source_location": "L%d" % primary[where], "_origin": "fridae"})
        for rel, line in sides["fires"].items(): link(file_id(rel), rid, "fires", rel, line)
        for rel, line in sides["answers"].items(): link(rid, file_id(rel), "handled_by", rel, line)
    return graph

def slim(graph):
    by_id, files, pairs, degree = {n["id"]: n for n in graph.get("nodes", [])}, {}, {}, {}
    for n in graph.get("nodes", []):
        if (sf := n.get("source_file")) and n.get("file_type") == "code" and n.get("node_kind") != "remote":
            files[sf] = files.get(sf, 0) + 1
    def owner(nid):
        n = by_id.get(nid) or {}
        if n.get("node_kind") == "remote":
            return "remote:" + n["label"].replace(" (remote)", "")
        return n.get("source_file") if n.get("source_file") in files else None
    for l in graph.get("links", []):
        if l.get("relation") != "contains" and (a := owner(l.get("source"))) and (b := owner(l.get("target"))) and a != b:
            key = (a, b) if a < b else (b, a)
            pairs[key] = ((pairs[key][0] + 1) if key in pairs else 1, "remote" if a.startswith("remote:") or b.startswith("remote:") else "uses")
    for (a, b), (w, _) in pairs.items():
        degree[a], degree[b] = degree.get(a, 0) + w, degree.get(b, 0) + w
    keep_files = sorted(files, key=lambda f: (-degree.get(f, 0), -files[f], f))[:DRAW_FILES]
    keep = set(keep_files) | {k for k in degree if k.startswith("remote:")}
    out_files = ([{"id": f, "label": os.path.basename(f), "size": files[f]} for f in keep_files]
                 + [{"id": k, "label": k[7:], "kind": "remote"} for k in sorted(keep) if k.startswith("remote:")])
    return {"files": out_files, "links": [[a, b, w, kind] for (a, b), (w, kind) in sorted(pairs.items()) if a in keep and b in keep],
            "total_files": len(files)}

def _write_json(path, data, compact=False):
    rbxpaths.write_json(path, data, ensure_ascii=False, **({"separators": (",", ":")} if compact else {}))

class _Lock:
    def __init__(self, out_dir):
        os.makedirs(out_dir, exist_ok=True)
        self.f = open(os.path.join(out_dir, "build.lock"), "a+")

    def __enter__(self):
        if os.name == "nt":
            import msvcrt
            give_up = time.monotonic() + 900
            while True:
                try:
                    self.f.seek(0)
                    msvcrt.locking(self.f.fileno(), msvcrt.LK_LOCK, 1)
                    return self
                except OSError:
                    if time.monotonic() > give_up:
                        self.f.close()
                        raise
                    time.sleep(0.5)
        import fcntl
        fcntl.flock(self.f.fileno(), fcntl.LOCK_EX)
        return self

    def __exit__(self, *exc):
        try:
            if os.name == "nt":
                import msvcrt
                self.f.seek(0)
                msvcrt.locking(self.f.fileno(), msvcrt.LK_UNLCK, 1)
            else:
                import fcntl
                fcntl.flock(self.f.fileno(), fcntl.LOCK_UN)
        finally:
            self.f.close()

def build(project, out_dir):
    with _Lock(out_dir):
        return _build(project, out_dir)

def _build(project, out_dir):
    project, started = os.path.abspath(project), time.time()
    os.makedirs(out_dir, exist_ok=True)
    state = {"project": project, "ok": False, "started": int(started)}
    _graphify_env(out_dir)
    try:
        if not os.path.isdir(project):
            raise RuntimeError("The project folder is not on this computer.")
        total, changed, rels = _sync_shadow(project, out_dir)
        shadow = os.path.join(out_dir, "shadow")
        graph_path, files_path, state_path = (os.path.join(out_dir, "out", "graph.json"),
                                              os.path.join(out_dir, "files.json"), os.path.join(out_dir, "state.json"))
        if changed == 0 and total > 0 and os.path.exists(graph_path) and os.path.exists(files_path):
            prev = rbxpaths.read_json(state_path)
            if isinstance(prev, dict) and prev.get("ok") is True and prev.get("cleaner") == CLEANER:
                prev.update(started=int(started), built=int(time.time()), changed=0, seconds=round(time.time() - started, 2))
                _write_json(state_path, prev)
                return prev
        rbxpaths.rm_quiet(os.path.join(out_dir, "out", ".graph.tmp.json"))
        if total == 0:
            graph = {"nodes": [], "links": []}
        else:
            code, said = run_graphify(["update", shadow])
            if code != 0 or not os.path.exists(graph_path):
                code, said = run_graphify(["update", shadow, "--force"])
            if code != 0 or not os.path.exists(graph_path):
                raise RuntimeError("Graphify could not read the code: " + said.strip()[-400:])
            graph = json.loads(rbxpaths.slurp(graph_path))
        has_luau = any(os.path.splitext(r)[1].lower() in LUAU for r in rels)
        if has_luau or any(x.get("_origin") == "fridae" for x in graph.get("nodes", []) + graph.get("links", [])):
            requires, remotes = roblox_links(project, rels) if has_luau else ([], {})
            graph = add_roblox(graph, requires, remotes)
            if has_luau:
                state["requires"], state["remotes"] = len(requires), len(remotes)
            if total:
                _write_json(graph_path, graph, compact=True)
        _write_json(files_path, slim(graph))
        state.update(ok=True, cleaner=CLEANER, files=total, nodes=len(graph.get("nodes", [])),
                     links=len(graph.get("links", [])), changed=changed)
    except Exception as e:
        state["error"] = str(e) or e.__class__.__name__
    state.update(built=int(time.time()), seconds=round(time.time() - started, 2))
    _write_json(os.path.join(out_dir, "state.json"), state)
    return state

def ask(out_dir, what, text, to=None, budget=1500):
    graph = os.path.join(out_dir, "out", "graph.json")
    if what == "report":
        try: return rbxpaths.slurp(os.path.join(out_dir, "out", "GRAPH_REPORT.md"))[:12000]
        except OSError: return "This project has no code map yet."
    if not os.path.exists(graph):
        return "This project has no code map yet."
    _graphify_env(out_dir)
    argvs = {"query": ["query", text, "--graph", graph, "--budget", str(budget)], "path": ["path", text, to or "", "--graph", graph],
             "explain": ["explain", text, "--graph", graph], "affected": ["affected", text, "--graph", graph]}
    if what not in argvs:
        return "Unknown question kind '%s': use query, path, explain, affected or report." % what
    said = run_graphify(argvs[what])[1].strip()
    return said[:20000] if said else ("Nothing in the map matches '%s'." % text)

def _cmd_build(a):
    rbxpaths.lower_priority(qos=True)
    st = build(a.project, a.out)
    print(json.dumps(st))
    if not st.get("ok"):
        sys.exit(1)

def register(sub):
    s = sub.add_parser("codemap", help="the project's code map (built by Graphify from the code alone)").add_subparsers(dest="codemap_cmd", required=True)
    b = s.add_parser("build", help="build or update a project's map")
    b.add_argument("--project", required=True)
    b.add_argument("--out", required=True, help="the map's own folder (never inside the project)")
    b.set_defaults(fn=_cmd_build)
    k = s.add_parser("ask", help="ask a project's map")
    for flag, kw in (("--out", {"required": True}), ("--what", {"required": True, "choices": ["query", "path", "explain", "affected", "report"]}),
                     ("--text", {"default": ""}), ("--to", {"default": None}), ("--budget", {"type": int, "default": 1500})):
        k.add_argument(flag, **kw)
    k.set_defaults(fn=lambda a: print(ask(a.out, a.what, a.text, a.to, a.budget)))
