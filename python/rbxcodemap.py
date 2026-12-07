"""Code map: a map of a project's code (which file uses which, and what each one holds) that every chat can ask
before it opens files, and that Overview > Chats draws around the project.

  rbx.py codemap build --project <folder> --out <map folder>
  rbx.py codemap ask --out <map folder> --what query|path|explain|affected|report --text "..." [--to "..."]

The map is built by Graphify (github.com/Graphify-Labs/graphify, Apache-2.0; see THIRD_PARTY.md) from the code
alone: no AI, no tokens. It never writes into the project: a copy of the project's code and notes is kept in the
map folder (the app's own folder, one per project), and Graphify reads that copy. Roblox code gets a pass of its
own first (Graphify reads Luau with a plain Lua reader, which stops at Luau's types), and afterwards the map gets
what Graphify cannot see in a Roblox game: which script require()s which module (from the Rojo project file or the
service folders), and which scripts fire or answer each RemoteEvent and RemoteFunction.

The map folder holds:
  shadow/     the copy Graphify reads (Luau cleaned, line numbers kept)
  out/        Graphify's own files (graph.json, GRAPH_REPORT.md, its cache)
  files.json  the slim per-file map Overview draws
  state.json  when it was built, how big it is, or why it failed
"""
import fnmatch, io, json, os, re, sys, threading, time
from collections import deque
from contextlib import redirect_stdout, redirect_stderr

import rbxpaths

CLEANER = 4                     # bump when clean_luau or walk filters change, so copies stay in step
MAX_FILES = 3000                # files copied into the map
MAX_DOCS = 80                   # markdown/doc cap (shallowest first) so doc vaults do not crowd out code
MAX_BYTES = 512 * 1024          # a bigger file is left out (generated or data)
DRAW_FILES = 140                # files Overview draws, the most connected first
SKIP_DIRS = {"node_modules", "Packages", "DevPackages", "ServerPackages", "venv", ".venv", "env", "__pycache__",
             "build", "dist", "target", "out", "art", "promo", "store_art", "work", "mockups", "vendor",
             "graphify-out", "site-packages", "Pods", "DerivedData",
             "build-out", "_internal", "coverage", "obj", "bin", "Intermediate", "Saved", "Library",
             "logs", "tmp", "temp", "__pypackages__", "storybook-static", "wheels", "htmlcov"}
SKIP_DIR_SUFFIXES = (".egg-info", ".dist-info", ".app", ".framework", ".xcframework", ".dSYM",
                     ".xcarchive", ".xcodeproj", ".xcworkspace", ".bundle")
MINIFIED_SUFFIXES = (".min.js", ".min.mjs", ".min.cjs", ".bundle.js", ".bundle.mjs", ".chunk.js")
DOC_EXTS = {".md", ".mdx"}
LEAVE_OUT = {".json", ".yaml", ".yml", ".txt", ".css", ".sql", ".sln", ".csproj", ".xaml", ".html"}
LUAU = {".lua", ".luau"}


def code_exts():
    try:
        from graphify.detect import CODE_EXTENSIONS
        return set(CODE_EXTENSIONS) - LEAVE_OUT
    except Exception:
        return {".py", ".ts", ".tsx", ".js", ".jsx", ".mjs", ".go", ".rs", ".java", ".c", ".h", ".cpp", ".hpp",
                ".cs", ".rb", ".swift", ".kt", ".lua", ".luau", ".php", ".dart", ".vue", ".svelte", ".sh"}


# ---------------------------------------------------------------------------------------------------------------
# Luau -> Lua the reader understands. Every newline stays where it was, so line numbers in the map are the real ones.

_NAME = re.compile(r"[A-Za-z_][A-Za-z0-9_]*")
_NUM = re.compile(r"0[xX][0-9A-Fa-f_]+|0[bB][01_]+|(\d[\d_]*\.?[\d_]*|\.\d[\d_]*)([eE][+-]?\d+)?")
_OPS = ["...", "..=", "//=", "::", "->", "==", "~=", "<=", ">=", "..", "+=", "-=", "*=", "/=", "%=", "^=", "//"]
_EXPR_BEFORE = {"=", "(", ",", "{", "[", "return", "and", "or", "not", "==", "~=", "<", ">", "<=", ">=", "..", "+",
                "-", "*", "/", "//", "%", "^", "#", "then", "else", "do", "in", ":", ";"}


class Tok:
    __slots__ = ("kind", "text", "pre", "line")

    def __init__(self, kind, text, pre, line):
        self.kind, self.text, self.pre, self.line = kind, text, pre, line

    def __repr__(self):
        return "Tok(%s,%r)" % (self.kind, self.text)


def _long_bracket(src, i):
    """At '[', the end of a [[...]] or [==[...]==] long bracket, or -1."""
    m = re.match(r"\[(=*)\[", src[i:])
    if not m:
        return -1
    close = "]" + m.group(1) + "]"
    j = src.find(close, i + len(m.group(0)))
    return len(src) if j < 0 else j + len(close)


def _istr_end(src, i):
    """At a backtick: the end of its string, an interpolation's {...} (with strings and backticks of its own) inside."""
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
                    continue
                if c in "\"'":
                    k = j + 1
                    while k < n and src[k] != c and src[k] != "\n":
                        k += 2 if src[k] == "\\" else 1
                    j = k + 1
                    continue
                depth += 1 if c == "{" else -1 if c == "}" else 0
                j += 1
        else:
            j += 1
    return min(j + 1, n)


def tokenize(src):
    """Lua/Luau tokens; comments and spaces ride along in each token's .pre, so join(pre+text) gives the file back."""
    toks, i, n, pre, line = [], 0, len(src), "", 1
    while i < n:
        c = src[i]
        if c in " \t\r\n\f\v":
            j = i
            while j < n and src[j] in " \t\r\n\f\v":
                j += 1
            pre += src[i:j]
            i = j
            continue
        if src.startswith("--", i):
            j = _long_bracket(src, i + 2) if src.startswith("[", i + 2) else -1
            if j < 0:
                j = src.find("\n", i)
                j = n if j < 0 else j
            pre += src[i:j]
            i = j
            continue
        line += pre.count("\n")
        start = i
        if c in "\"'":
            j = i + 1
            while j < n and src[j] != c and src[j] != "\n":
                j += 2 if src[j] == "\\" else 1
            i, kind = min(j + 1, n), "str"
        elif c == "`":
            i, kind = _istr_end(src, i), "istr"
        elif c == "[" and _long_bracket(src, i) > 0:
            i, kind = _long_bracket(src, i), "str"
        elif (c.isalpha() or c == "_") and _NAME.match(src, i):
            i, kind = _NAME.match(src, i).end(), "name"
        elif (c.isdigit() or (c == "." and i + 1 < n and src[i + 1].isdigit())) and _NUM.match(src, i):
            i, kind = _NUM.match(src, i).end(), "num"
        else:
            for op in _OPS:
                if src.startswith(op, i):
                    i += len(op)
                    break
            else:
                i += 1
            kind = "op"
        toks.append(Tok(kind, src[start:i], pre, line))
        line += src[start:i].count("\n")
        pre = ""
    toks.append(Tok("eof", "", pre, line + pre.count("\n")))
    toks += [Tok("eof", "", "", toks[-1].line) for _ in range(4)]  # room to look a few tokens past the end
    return toks


def _blank(text):
    return re.sub(r"[^\n]", " ", text)


class _Cleaner:
    def __init__(self, toks):
        self.t = toks

    def kill(self, a, b):
        """Blank tokens a..b-1 (their comments and spaces stay)."""
        for k in range(a, b):
            if self.t[k].kind != "eof":
                self.t[k].text = _blank(self.t[k].text)

    def at(self, i, text):
        return i < len(self.t) and self.t[i].text == text and self.t[i].kind in ("op", "name")

    def split(self, i):
        """'>=' read as one token closes a generic: make it '>' then '='."""
        tok = self.t[i]
        tok.text = ">"
        self.t.insert(i + 1, Tok("op", "=", "", tok.line))

    def balanced(self, i, open_, close):
        depth = 0
        while i < len(self.t) and self.t[i].kind != "eof":
            if self.at(i, open_):
                depth += 1
            elif self.at(i, close) or (close == ">" and depth == 1 and self.at(i, ">=")):
                if self.t[i].text == ">=":
                    self.split(i)
                depth -= 1
                if depth == 0:
                    return i + 1
            i += 1
        return i

    def skip_type(self, i):
        """The index just past a type starting at i."""
        t = self.t
        if self.at(i, "|") or self.at(i, "&"):
            i += 1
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
            if self.at(i, "->"):
                i += 1
                continue
            if self.at(i, "|") or self.at(i, "&"):
                i += 1
                continue
            return i
        return i

    def names(self, i, stop_paren=False):
        """A name list with optional ': type' after each (local, for, parameters); blanks the types."""
        t = self.t
        while i < len(t):
            if t[i].kind == "name" or self.at(i, "..."):
                i += 1
                if self.at(i, ":"):
                    j = self.skip_type(i + 1)
                    self.kill(i, j)
                    i = j
                if self.at(i, "<") and t[i + 1].kind == "name" and self.at(i + 2, ">"):  # <const>/<close> attribs
                    i += 3
                if self.at(i, ","):
                    i += 1
                    continue
            return i
        return i

    def function(self, i):
        """At 'function': blank generics, parameter types and the return type."""
        t = self.t
        i += 1
        while t[i].kind == "name" or self.at(i, ".") or self.at(i, ":"):
            i += 1
        if self.at(i, "<"):
            j = self.balanced(i, "<", ">")
            self.kill(i, j)
            i = j
        if not self.at(i, "("):
            return
        i = self.names(i + 1)
        if self.at(i, ")"):
            i += 1
            if self.at(i, ":"):
                self.kill(i, self.skip_type(i + 1))

    def type_statement(self, i):
        """At 'type' (or 'export'): blank the whole 'type Name<...> = ...' declaration."""
        t = self.t
        j = i + (1 if t[i].text == "export" else 0)
        if not (self.at(j, "type") and t[j + 1].kind == "name"):
            return False
        k = j + 2
        if self.at(k, "<"):
            k = self.balanced(k, "<", ">")
        if self.at(k, "="):
            self.kill(i, self.skip_type(k + 1))
            return True
        return False

    def run(self):
        t = self.t
        # if-expressions open, each waiting for its 'then' or 'else'; and ["block", depth] for a function written inside
        # one, whose own if..then..else..end statements are left alone until its 'end'
        ifx = []
        prev = None
        i = 0
        while i < len(t) and t[i].kind != "eof":
            tok = t[i]
            if tok.kind == "op" and tok.text == "@" and t[i + 1].kind == "name":  # @native, @checked
                self.kill(i, i + 2)
                i += 2
                continue
            if tok.kind == "name":
                first = prev is None or "\n" in tok.pre or (prev.kind == "op" and prev.text == ";")
                if tok.text in ("type", "export") and first and self.type_statement(i):
                    while i < len(t) and t[i].text.strip() == "" and t[i].kind != "eof":
                        i += 1
                    continue
                if tok.text == "local" and not self.at(i + 1, "function"):
                    i = self.names(i + 1)
                    prev = t[i - 1]
                    continue
                if tok.text == "for":
                    i = self.names(i + 1)
                    prev = t[i - 1]
                    continue
                if tok.text == "function":
                    self.function(i)
                # Luau's continue statement (a statement of its own, ending there); never a variable called continue
                if tok.text == "continue" and (prev is None or "\n" in tok.pre or prev.text in ("then", "do", "else", ";", "end")) \
                        and ("\n" in t[i + 1].pre or t[i + 1].kind == "eof" or t[i + 1].text in ("end", ";", "else", "elseif", "until")):
                    tok.text = "break"
                block = bool(ifx) and isinstance(ifx[-1], list)
                expr_if = tok.text == "if" and prev is not None and prev.text in _EXPR_BEFORE and prev.text not in (
                    "then", "else", "do", ";") and not ("\n" in tok.pre and prev.text in (")",))
                if expr_if:
                    tok.text = "  "
                    ifx.append("then")
                elif tok.text == "function" and ifx:
                    if block:
                        ifx[-1][1] += 1
                    else:
                        ifx.append(["block", 1])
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
                    i += 3  # a plain Lua label, ::name::
                    prev = t[i - 1]
                    continue
                if tok.text == "::":
                    j = self.skip_type(i + 1)
                    self.kill(i, j)
                    i = j
                    continue
                if tok.text in ("+=", "-=", "*=", "/=", "%=", "^=", "//=", "..="):
                    tok.text = {"..=": '= "" ..', "+=": "= 0 +", "-=": "= 0 -"}.get(tok.text, "= 1 " + tok.text[0])
            elif tok.kind == "istr":
                tok.text = "[[" + _blank(tok.text[1:-1]) + "]]" if len(tok.text) >= 2 else '""'  # may span lines
            elif tok.kind == "num" and ("_" in tok.text or tok.text[:2] in ("0b", "0B")):
                s = tok.text.replace("_", "")
                if s[:2] in ("0b", "0B"):
                    try:
                        s = str(int(s[2:] or "0", 2))
                    except ValueError:
                        s = "0"
                tok.text = s
            if tok.text.strip():
                prev = tok
            i += 1
        return "".join(x.pre + x.text for x in t)


def clean_luau(src):
    """Luau source the plain Lua reader can read: types, casts, generics, compound assignment, continue, if-expressions
    and backtick strings made into plain Lua. Every line stays on its line."""
    out = _Cleaner(tokenize(src)).run()
    if out.count("\n") != src.count("\n"):  # never move a line: keep the original if anything went wrong
        return src
    return out


# ---------------------------------------------------------------------------------------------------------------
# The copy Graphify reads

def _is_minified(path, name, ext, size):
    """Skip generated/minified JS bundles that bloat AST extraction without helping code navigation."""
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
    newlines = sample.count("\n")
    if newlines == 0 or (len(sample) / (newlines + 1)) > 400:
        return True
    return any(len(line) > 2000 for line in sample.splitlines())


def _load_gitignore(dirpath):
    """Parse one .gitignore file into (negated, dir_only, has_slash, pattern) rules."""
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
                negated = line.startswith("!")
                if negated:
                    line = line[1:]
                dir_only = line.endswith("/")
                if dir_only:
                    line = line.rstrip("/")
                anchored = line.startswith("/")
                if anchored:
                    line = line.lstrip("/")
                if not line:
                    continue
                has_slash = anchored or ("/" in line)
                rules.append((negated, dir_only, has_slash, line))
    except OSError:
        return ()
    return tuple(rules)


def _match_pattern(target, pat):
    fn = fnmatch.fnmatchcase if os.name != "nt" else fnmatch.fnmatch
    if fn(target, pat):
        return True
    if pat.startswith("**/") and fn(target, pat[3:]):
        return True
    if pat.endswith("/**"):
        prefix = pat[:-3]
        if target == prefix or target.startswith(prefix + "/"):
            return True
    return False


def _gitignored(rel_from_root, is_dir, rule_stack):
    """Whether `rel_from_root` is ignored by the active .gitignore stack (last matching rule wins)."""
    if not rule_stack:
        return False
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
            if dir_only and not is_dir:
                continue
            target = sub if has_slash else base
            if _match_pattern(target, pat):
                ignored = not negated
    return ignored


def _walk(project):
    """Breadth-first project scan returning [(rel, os.stat_result)], bounded by MAX_FILES and MAX_DOCS."""
    exts = code_exts() | DOC_EXTS
    found = []
    docs_count = 0
    q = deque([("", ())])
    while q:
        rel_dir, stack = q.popleft()
        cur_dir = project if not rel_dir else os.path.join(project, rel_dir)
        rules = _load_gitignore(cur_dir)
        if rules:
            stack = stack + ((rel_dir, rules),)
        try:
            with os.scandir(cur_dir) as it:
                entries = sorted(it, key=lambda e: e.name)
        except OSError:
            continue
        subdirs = []
        for e in entries:
            name = e.name
            if name.startswith("."):
                continue
            try:
                if e.is_symlink():
                    continue
                is_dir = e.is_dir(follow_symlinks=False)
            except OSError:
                continue
            rel = name if not rel_dir else (rel_dir + "/" + name)
            if is_dir:
                if name in SKIP_DIRS or name.endswith(SKIP_DIR_SUFFIXES):
                    continue
                if _gitignored(rel, True, stack):
                    continue
                subdirs.append((rel, stack))
                continue
            ext = os.path.splitext(name)[1].lower()
            if ext not in exts:
                continue
            if ext in DOC_EXTS and docs_count >= MAX_DOCS:
                continue
            if _gitignored(rel, False, stack):
                continue
            try:
                st = e.stat(follow_symlinks=False)
            except OSError:
                continue
            if st.st_size > MAX_BYTES:
                continue
            if _is_minified(e.path, name, ext, st.st_size):
                continue
            if ext in DOC_EXTS:
                docs_count += 1
            found.append((rel, st))
            if len(found) >= MAX_FILES:
                return found
        for item in subdirs:
            q.append(item)
    return found


def _prune_empty_parents(path, stop_dir):
    cur = os.path.dirname(path)
    stop_abs = os.path.abspath(stop_dir)
    while os.path.abspath(cur) != stop_abs and os.path.abspath(cur).startswith(stop_abs + os.sep):
        try:
            os.rmdir(cur)
        except OSError:
            break
        cur = os.path.dirname(cur)


def _rojo_sig(project):
    try:
        names = sorted(f for f in os.listdir(project) if f.endswith(".project.json"))
    except OSError:
        return []
    out = []
    for n in names[:1]:
        try:
            st = os.stat(os.path.join(project, n))
            out.append([n, st.st_size, int(st.st_mtime)])
        except OSError:
            pass
    return out


def _sync_shadow(project, out_dir):
    """Bring shadow/ up to date with the project's code and notes. Returns (total, changed, rels)."""
    shadow = os.path.join(out_dir, "shadow")
    record_path = os.path.join(out_dir, "sync.json")
    try:
        with open(record_path, encoding="utf-8") as f:
            old_record = json.load(f)
    except (OSError, ValueError):
        old_record = {}
    upgrade = bool(old_record) and old_record.get("cleaner") != CLEANER
    record = {} if upgrade else old_record
    prev_files = set(old_record.get("files", ()))
    seen = record.get("files", {})
    now, rels, changed = {}, [], 0
    for rel, st in _walk(project):
        rels.append(rel)
        key = "%d:%d" % (st.st_size, int(st.st_mtime))
        now[rel] = key
        dst = os.path.join(shadow, rel)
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
    stale = set(prev_files) - set(now)
    if upgrade and os.path.isdir(shadow):
        for root, _, fs in os.walk(shadow):
            for f in fs:
                p = os.path.join(root, f)
                rel = os.path.relpath(p, shadow).replace(os.sep, "/")
                if rel not in now:
                    stale.add(rel)
    for rel in stale:
        dst = os.path.join(shadow, rel)
        try:
            os.remove(dst)
            changed += 1
            _prune_empty_parents(dst, shadow)
        except OSError:
            pass
    rojo = _rojo_sig(project)
    if old_record and old_record.get("rojo", []) != rojo:
        changed += 1
    os.makedirs(shadow, exist_ok=True)
    tmp = "%s.%d.%d.tmp" % (record_path, os.getpid(), threading.get_ident())
    with open(tmp, "w", encoding="utf-8") as f:
        json.dump({"cleaner": CLEANER, "rojo": rojo, "files": now}, f)
    # (another build saving its record at the same moment makes Windows refuse for an instant: retried there)
    rbxpaths.replace(tmp, record_path)
    return len(now), changed, rels


def sync_shadow(project, out_dir):
    """Bring shadow/ up to date with the project's code and notes. Returns (files copied in total, files changed)."""
    total, changed, _ = _sync_shadow(project, out_dir)
    return total, changed


# ---------------------------------------------------------------------------------------------------------------
# Running Graphify (in this process, quietly; never its installer, its update check or its query log)

def _graphify_env(out_dir):
    out_val = os.path.join(out_dir, "out")
    os.environ["GRAPHIFY_OUT"] = out_val
    out_name = os.path.basename(os.path.normpath(out_val))
    for name, mod in list(sys.modules.items()):
        if name == "graphify" or name.startswith("graphify."):
            if hasattr(mod, "GRAPHIFY_OUT"):
                setattr(mod, "GRAPHIFY_OUT", out_val)
            if hasattr(mod, "_GRAPHIFY_OUT"):
                setattr(mod, "_GRAPHIFY_OUT", out_val)
            if hasattr(mod, "GRAPHIFY_OUT_NAME"):
                setattr(mod, "GRAPHIFY_OUT_NAME", out_name)
    for k, v in {"GRAPHIFY_BACKEND": "none", "GRAPHIFY_QUERY_LOG_DISABLE": "1", "GRAPHIFY_NO_CTA": "1",
                 "GRAPHIFY_NO_TIPS": "1", "GRAPHIFY_NO_AUTO_REFRESH": "1", "GRAPHIFY_VIZ_NODE_LIMIT": "0",
                 "GRAPHIFY_MAX_WORKERS": "1", "PYTHONHASHSEED": os.environ.get("PYTHONHASHSEED", "0")}.items():
        os.environ[k] = v
    for k in ("GEMINI_API_KEY", "GOOGLE_API_KEY", "MOONSHOT_API_KEY", "DEEPSEEK_API_KEY", "ANTHROPIC_API_KEY",
              "OPENAI_API_KEY"):
        os.environ.pop(k, None)  # the map is built from the code alone: no AI is ever asked


def run_graphify(argv):
    """Graphify's own command line, run here; returns (exit code, what it printed)."""
    from graphify.__main__ import _run_cli
    buf = io.StringIO()
    old = sys.argv
    sys.argv = ["graphify"] + list(argv)
    code = 0
    try:
        with redirect_stdout(buf), redirect_stderr(buf):
            _run_cli()
    except SystemExit as e:
        code = e.code if isinstance(e.code, int) else (0 if e.code is None else 1)
    finally:
        sys.argv = old
    return code, buf.getvalue()


# ---------------------------------------------------------------------------------------------------------------
# Roblox: which script requires which module, and who fires and answers each remote

SERVICES = {"ReplicatedStorage", "ServerScriptService", "StarterGui", "StarterPlayer", "ServerStorage",
            "ReplicatedFirst", "Workspace", "StarterPack", "Lighting", "SoundService", "Teams", "Chat"}
_FIRE = {"FireServer", "FireClient", "FireAllClients", "InvokeServer", "InvokeClient"}
_ANSWER = {"OnServerEvent", "OnClientEvent", "OnServerInvoke", "OnClientInvoke"}
_REMOTE_SUFFIX = re.compile(r"(Remote|RemoteEvent|RemoteFunction|Event|Function|RE|RF)$")


def _rojo_roots(project):
    """{folder relative to the project: instance path} from a Rojo project file, or the service folders."""
    roots = {}
    cands = [f for f in os.listdir(project) if f.endswith(".project.json")] if os.path.isdir(project) else []
    cands.sort(key=lambda f: (f != "default.project.json", f))
    for name in cands[:1]:
        try:
            with open(os.path.join(project, name), encoding="utf-8") as f:
                tree = json.load(f).get("tree") or {}
        except (OSError, ValueError, AttributeError):
            continue

        def walk(node, inst):
            if not isinstance(node, dict):
                return
            p = node.get("$path")
            if isinstance(p, str):
                roots[os.path.normpath(p).replace(os.sep, "/").strip("./") or "."] = inst
            for k, v in node.items():
                if not k.startswith("$"):
                    walk(v, inst + [k])
        walk(tree, [])
    if roots:
        return roots
    for base in ("src", "."):
        d = os.path.join(project, base)
        if os.path.isdir(d):
            svcs = [s for s in os.listdir(d) if s in SERVICES and os.path.isdir(os.path.join(d, s))]
            if svcs:
                return {(s if base == "." else base + "/" + s): [s] for s in svcs}
    return {}


def instance_path(rel, roots):
    """A Luau file's place in the game (ReplicatedStorage/Shared/Config.luau -> ReplicatedStorage.Shared.Config)."""
    best = None
    for folder, inst in roots.items():
        if folder == "." or rel == folder or rel.startswith(folder + "/"):
            if best is None or len(folder) > len(best[0]):
                best = (folder, inst)
    if best is None:
        return None
    folder, inst = best
    rest = rel if folder == "." else rel[len(folder):].lstrip("/")
    parts = [p for p in rest.split("/") if p]
    if not parts:
        return list(inst)
    name = re.sub(r"(\.server|\.client)?\.(luau|lua)$", "", parts[-1])
    parts = parts[:-1] + ([] if name == "init" else [name])
    return list(inst) + parts


class _Chains:
    """Reads one Luau file's tokens: what each local names in the game, its require()s and its remotes."""

    def __init__(self, toks, me):
        self.t = [x for x in toks if x.kind != "eof"] + [toks[-1]]
        self.me = me            # this script's instance path (or None)
        self.vars = {}          # local name -> ("inst", path) | ("name", remote name)
        self.requires = []      # (instance path with '?' for unknown, line)
        self.remotes = []       # (remote name or var name, 'fires'|'answers', line, guessed)

    def at(self, i, text):
        return self.t[i].text == text and self.t[i].kind in ("op", "name")

    def chain(self, i):
        """Evaluate a chain like game:GetService("X").Y:WaitForChild("Z") at i. Returns (path, end, steps) or None.
        path uses '?' for a start it cannot place; steps lists every step name (for remotes)."""
        t = self.t
        if t[i].kind != "name" or (i > 0 and t[i - 1].text in (".", ":")):
            return None
        base = t[i].text
        known = True
        if base == "game":
            path = []
        elif base == "workspace":
            path = ["Workspace"]
        elif base == "script":
            path = list(self.me) if self.me else ["?"]
        elif base in self.vars and self.vars[base][0] == "inst":
            path = list(self.vars[base][1])
        elif base in SERVICES:
            path = [base]
        else:
            path, known = ["?"], False
        steps = [base]
        i += 1
        while True:
            if self.at(i, ".") and t[i + 1].kind == "name":
                n = t[i + 1].text
                i += 2
            elif self.at(i, ":") and t[i + 1].kind == "name" and t[i + 1].text in (
                    "WaitForChild", "FindFirstChild", "GetService") and self.at(i + 2, "(") and t[i + 3].kind == "str":
                n = t[i + 3].text[1:-1]
                i += 4
                depth = 1
                while depth and t[i].kind != "eof":
                    depth += 1 if self.at(i, "(") else -1 if self.at(i, ")") else 0
                    i += 1
            elif self.at(i, "[") and t[i + 1].kind == "str" and self.at(i + 2, "]"):
                n = t[i + 1].text[1:-1]
                i += 3
            else:
                break
            steps.append(n)
            if n == "Parent":
                if path and path[-1] != "?":
                    path.pop()
                else:
                    path.append("?")
            elif n == "PlayerGui":
                path, known = ["StarterGui"], True
            elif n == "PlayerScripts":
                path, known = ["StarterPlayer", "StarterPlayerScripts"], True
            elif n in ("LocalPlayer", "Character", "Backpack"):
                path = ["?"]
            else:
                path.append(n)
        return path, i, steps, known

    def scan(self):
        t = self.t
        i = 0
        while t[i].kind != "eof":
            tok = t[i]
            # local a, b = <rhs>: bind each name to what the rhs names in the game
            if tok.kind == "name" and tok.text == "local" and t[i + 1].kind == "name" and t[i + 1].text != "function":
                names, j = [], i + 1
                while t[j].kind == "name":
                    names.append(t[j].text)
                    j += 1
                    if self.at(j, ","):
                        j += 1
                    else:
                        break
                if self.at(j, "="):
                    self._bind(names[0], j + 1)
                i = j
                continue
            if tok.kind == "name" and t[i + 1].kind == "op" and t[i + 1].text == "=" and (
                    i == 0 or t[i - 1].text not in (".", ":", ",", "{", ";")) and not (i > 0 and t[i - 1].text == "local"):
                self._bind(tok.text, i + 2)  # plain assignment (e.g. a module-level variable set later)
            if tok.kind == "name" and tok.text == "require" and self.at(i + 1, "("):
                c = self.chain(i + 2)
                if c and len(c[0]) and c[0] != ["?"]:
                    self.requires.append((c[0], tok.line))
            # remotes: <x>:FireServer(...), <x>.OnServerEvent:Connect(...), <x>.OnServerInvoke = ...
            if tok.kind == "name" and t[i - 1].text in (":", ".") and (tok.text in _FIRE or tok.text in _ANSWER):
                how = "fires" if tok.text in _FIRE else "answers"
                if (how == "fires" and t[i - 1].text == ":" and self.at(i + 1, "(")) or (
                        how == "answers" and t[i - 1].text == "." and (self.at(i + 1, ":") or self.at(i + 1, "="))):
                    who = self._subject(i - 1)
                    if who:
                        self.remotes.append((who[0], how, tok.line, who[1]))
            i += 1
        return self

    def _bind(self, name, j):
        """Bind name to the last chain on the rhs's first line that names something (a game path or a remote)."""
        t = self.t
        line, found = t[j].line, None
        k = j
        while t[k].kind != "eof" and t[k].line == line:
            if t[k].kind == "name" and t[k].text == "require" and self.at(k + 1, "("):
                c = self.chain(k + 2)
                if c and c[3]:
                    found = ("inst", c[0])
                k += 2
                continue
            c = self.chain(k)
            if c and c[1] > k + 1 and (c[3] or len(c[2]) > 1):
                if c[3]:
                    found = ("inst", c[0])
                elif c[2][-1] not in ("Parent",):
                    found = ("name", c[2][-1])
                k = c[1]
                continue
            if t[k].kind == "str" and t[k - 1].text in ("(", ","):
                s = t[k].text[1:-1]
                if _NAME.fullmatch(s or "-"):
                    found = ("name", s)  # remote("RemoteEvent", "Throw") and the like: the last plain-name string
            k += 1
        if found is None:
            self.vars.pop(name, None)
        else:
            self.vars[name] = found

    def _subject(self, k):
        """What sits before the '.' or ':' at k: (remote name, guessed)."""
        t = self.t
        j = k - 1
        if self.at(j, "]") and t[j - 1].kind == "str":
            return t[j - 1].text[1:-1], False                 # Remotes["Throw"]:FireServer()
        if self.at(j, ")"):
            depth, j2 = 0, j
            while j2 > 0:
                depth += 1 if self.at(j2, ")") else -1 if self.at(j2, "(") else 0
                if depth == 0:
                    break
                j2 -= 1
            inner = [x for x in t[j2 + 1:j] if x.text.strip()]
            if inner and inner[0].kind == "str" and t[j2 - 1].kind == "name":
                return inner[0].text[1:-1], False             # Remotes:WaitForChild("Throw"):FireServer()
            if len(inner) == 1 and inner[0].kind == "name":
                return self._named(inner[0].text)            # (remote :: RemoteFunction):InvokeServer()
            c = self.chain(j2 + 1) if self.t[j2 + 1].kind == "name" else None
            if c and len(c[2]) > 1 and not [x for x in t[c[1]:j] if x.text.strip()]:
                return c[2][-1], False                        # (remotes:WaitForChild("Buy") :: RemoteFunction):...
            return None
        if t[j].kind == "name":
            if self.at(j - 1, "."):
                return t[j].text, False                       # Remotes.Throw.OnServerEvent
            return self._named(t[j].text)
        return None

    def _named(self, var):
        v = self.vars.get(var)
        if v and v[0] == "name":
            return v[1], False
        if v and v[0] == "inst" and v[1] and v[1][-1] != "?":
            return v[1][-1], False
        return var, True


def roblox_links(project, rels):
    """(requires, remotes) for the project's Luau files. requires: [(from rel, to rel, line)];
    remotes: {name: {"fires": {rel: line}, "answers": {rel: line}}}."""
    roots = _rojo_roots(project)
    inst = {}
    for rel in rels:
        if os.path.splitext(rel)[1].lower() in LUAU:
            p = instance_path(rel, roots) if roots else None
            inst[rel] = p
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
        for path, line in c.requires:
            to = _resolve(path, by_path, inst)
            if to and to != rel:
                requires.append((rel, to, line))
        for name, how, line, guessed in c.remotes:
            raw.append((rel, name, how, line, guessed))
    # a remote is a name some script reaches by name; a guessed one (a variable's own name) counts only when it
    # matches one of those, ignoring case and a Remote/Event ending (trickResultRemote -> TrickResult)
    sure = {n for _, n, _, _, g in raw if not g}
    lower = {n.lower(): n for n in sure}
    remotes = {}
    for rel, name, how, line, guessed in raw:
        if guessed:
            name = lower.get(name.lower()) or lower.get(_REMOTE_SUFFIX.sub("", name).lower())
            if not name:
                continue
        side = remotes.setdefault(name, {"fires": {}, "answers": {}})[how]
        side.setdefault(rel, line)
    remotes = {n: s for n, s in remotes.items() if s["fires"] or s["answers"]}
    return sorted(set(requires)), remotes


def _resolve(path, by_path, inst):
    if "?" not in path:
        hit = by_path.get(tuple(path))
        if hit:
            return hit[0]
    tail = path[len(path) - path[::-1].index("?"):] if "?" in path else path
    for n in (len(tail), 2, 1):
        if n <= 0 or n > len(tail):
            continue
        want = tuple(tail[-n:])
        hits = [rels[0] for p, rels in by_path.items() if p[-n:] == want]
        if len(hits) == 1:
            return hits[0]
    return None


# ---------------------------------------------------------------------------------------------------------------
# Adding the Roblox links to Graphify's map, and the slim map Overview draws

def _file_nodes(graph):
    """{source file: id of its file node}."""
    out = {}
    for n in graph.get("nodes", []):
        sf = n.get("source_file")
        if sf and n.get("label") == os.path.basename(sf) and sf not in out:
            out[sf] = n["id"]
    return out


def add_roblox(graph, requires, remotes):
    nodes = [n for n in graph.get("nodes", []) if n.get("_origin") != "fridae"]
    links = [l for l in graph.get("links", []) if l.get("_origin") != "fridae"]
    ids = {n["id"]: n for n in nodes}
    # Graphify reads require(Shared:WaitForChild("X")) as an import of a thing called "waitforchild": drop those
    luau_ids = {n["id"] for n in nodes if os.path.splitext(n.get("source_file") or "")[1].lower() in LUAU}
    links = [l for l in links if not (l.get("relation") == "imports" and l.get("source") in luau_ids
                                       and ids.get(l.get("target"), {}).get("file_type") == "concept")]
    used = {l["source"] for l in links} | {l["target"] for l in links}
    nodes = [n for n in nodes if not (n.get("file_type") == "concept" and n.get("type") == "external"
                                       and n["id"] not in used)]
    graph["nodes"], graph["links"] = nodes, links
    files = _file_nodes(graph)

    def file_id(rel):
        if rel not in files:
            fid = "fridae_file_" + re.sub(r"[^a-z0-9]+", "_", rel.lower()).strip("_")
            nodes.append({"id": fid, "label": os.path.basename(rel), "file_type": "code", "source_file": rel,
                          "source_location": "L1", "_origin": "fridae"})
            files[rel] = fid
        return files[rel]

    def link(a, b, rel_, sf, line):
        links.append({"source": a, "target": b, "relation": rel_, "confidence": "EXTRACTED", "confidence_score": 1.0,
                      "source_file": sf, "source_location": "L%d" % line, "weight": 1.0, "_origin": "fridae"})

    for a, b, line in requires:
        link(file_id(a), file_id(b), "requires", a, line)
    for name, sides in remotes.items():
        rid = "fridae_remote_" + re.sub(r"[^a-z0-9]+", "_", name.lower()).strip("_")
        where = next(iter(sides["answers"] or sides["fires"]))
        nodes.append({"id": rid, "label": name + " (remote)", "file_type": "code", "node_kind": "remote",
                      "source_file": where, "source_location": "L%d" % (sides["answers"] or sides["fires"])[where],
                      "_origin": "fridae"})
        for rel, line in sides["fires"].items():
            link(file_id(rel), rid, "fires", rel, line)
        for rel, line in sides["answers"].items():
            link(rid, file_id(rel), "handled_by", rel, line)
    return graph


def slim(graph):
    """The per-file map Overview draws: files (and remotes), and which file uses which."""
    by_id = {n["id"]: n for n in graph.get("nodes", [])}
    files = {}
    for n in graph.get("nodes", []):
        sf = n.get("source_file")
        if sf and n.get("file_type") == "code" and n.get("node_kind") != "remote":
            files.setdefault(sf, 0)
            files[sf] += 1

    def owner(nid):
        n = by_id.get(nid) or {}
        if n.get("node_kind") == "remote":
            return "remote:" + n["label"].replace(" (remote)", "")
        sf = n.get("source_file")
        return sf if sf in files else None

    pairs = {}
    for l in graph.get("links", []):
        if l.get("relation") == "contains":
            continue
        a, b = owner(l.get("source")), owner(l.get("target"))
        if not a or not b or a == b:
            continue
        kind = "remote" if a.startswith("remote:") or b.startswith("remote:") else "uses"
        key = (a, b) if a < b else (b, a)
        cur = pairs.get(key)
        pairs[key] = (cur[0] + 1 if cur else 1, kind)
    degree = {}
    for (a, b), (w, _) in pairs.items():
        degree[a] = degree.get(a, 0) + w
        degree[b] = degree.get(b, 0) + w
    keep_files = sorted(files, key=lambda f: (-degree.get(f, 0), -files[f], f))[:DRAW_FILES]
    keep = set(keep_files) | {k for k in degree if k.startswith("remote:")}
    out_files = [{"id": f, "label": os.path.basename(f), "size": files[f]} for f in keep_files]
    out_files += [{"id": k, "label": k[7:], "kind": "remote"} for k in sorted(keep) if k.startswith("remote:")]
    out_links = [[a, b, w, kind] for (a, b), (w, kind) in sorted(pairs.items()) if a in keep and b in keep]
    return {"files": out_files, "links": out_links, "total_files": len(files)}


def _write_json(path, data, compact=False):
    tmp = "%s.%d.%d.tmp" % (path, os.getpid(), threading.get_ident())
    try:
        with open(tmp, "w", encoding="utf-8") as f:
            if compact:
                json.dump(data, f, ensure_ascii=False, separators=(",", ":"))
            else:
                json.dump(data, f, ensure_ascii=False)
        rbxpaths.replace(tmp, path)
    except BaseException:
        try:
            os.remove(tmp)
        except OSError:
            pass
        raise


class _Lock:
    """One build at a time in a map folder, across processes (the app's own build, and a chat's tool building a map
    that is not there yet): the second waits for the first, then only brings the map up to date."""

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
                    if time.monotonic() > give_up:      # not for ever: the file is closed and the error raised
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
    """Build (or bring up to date) the project's map, one build at a time per map folder. Returns the state."""
    with _Lock(out_dir):
        return _build(project, out_dir)


def _build(project, out_dir):
    project = os.path.abspath(project)
    os.makedirs(out_dir, exist_ok=True)
    started = time.time()
    state = {"project": project, "ok": False, "started": int(started)}
    _graphify_env(out_dir)  # before anything imports Graphify: it reads where to write once, when first imported
    try:
        if not os.path.isdir(project):
            raise RuntimeError("The project folder is not on this computer.")
        total, changed, rels = _sync_shadow(project, out_dir)
        shadow = os.path.join(out_dir, "shadow")
        graph_path = os.path.join(out_dir, "out", "graph.json")
        files_path = os.path.join(out_dir, "files.json")
        state_path = os.path.join(out_dir, "state.json")
        if changed == 0 and total > 0 and os.path.exists(graph_path) and os.path.exists(files_path):
            try:
                with open(state_path, encoding="utf-8") as f:
                    prev_state = json.load(f)
            except (OSError, ValueError):
                prev_state = None
            if isinstance(prev_state, dict) and prev_state.get("ok") is True and prev_state.get("cleaner") == CLEANER:
                prev_state["started"] = int(started)
                prev_state["built"] = int(time.time())
                prev_state["changed"] = 0
                prev_state["seconds"] = round(time.time() - started, 2)
                _write_json(state_path, prev_state)
                return prev_state
        tmp_graph = os.path.join(out_dir, "out", ".graph.tmp.json")
        if os.path.exists(tmp_graph):
            try:
                os.remove(tmp_graph)
            except OSError:
                pass
        if total == 0:
            graph = {"nodes": [], "links": []}
        else:
            code, said = run_graphify(["update", shadow])
            if code != 0 or not os.path.exists(graph_path):
                code, said = run_graphify(["update", shadow, "--force"])
            if code != 0 or not os.path.exists(graph_path):
                raise RuntimeError("Graphify could not read the code: " + said.strip()[-400:])
            with open(graph_path, encoding="utf-8") as f:
                graph = json.load(f)
        has_luau = any(os.path.splitext(r)[1].lower() in LUAU for r in rels)
        had_fridae = any(n.get("_origin") == "fridae" for n in graph.get("nodes", [])) or any(
            l.get("_origin") == "fridae" for l in graph.get("links", []))
        if has_luau or had_fridae:
            requires, remotes = roblox_links(project, rels) if has_luau else ([], {})
            graph = add_roblox(graph, requires, remotes)
            if has_luau:
                state["requires"], state["remotes"] = len(requires), len(remotes)
            if total:
                _write_json(graph_path, graph, compact=True)
        s = slim(graph)
        _write_json(files_path, s)
        state.update(ok=True, cleaner=CLEANER, files=total, nodes=len(graph.get("nodes", [])),
                     links=len(graph.get("links", [])), changed=changed)
    except Exception as e:  # the map is a help, never a reason for a chat to fail: say why and carry on
        state["error"] = str(e) or e.__class__.__name__
    state["built"] = int(time.time())
    state["seconds"] = round(time.time() - started, 2)
    _write_json(os.path.join(out_dir, "state.json"), state)
    return state


def ask(out_dir, what, text, to=None, budget=1500):
    """Ask the map. Returns plain text for a chat."""
    graph = os.path.join(out_dir, "out", "graph.json")
    if what == "report":
        try:
            with open(os.path.join(out_dir, "out", "GRAPH_REPORT.md"), encoding="utf-8") as f:
                return f.read()[:12000]
        except OSError:
            return "This project has no code map yet."
    if not os.path.exists(graph):
        return "This project has no code map yet."
    _graphify_env(out_dir)
    if what == "query":
        argv = ["query", text, "--graph", graph, "--budget", str(budget)]
    elif what == "path":
        argv = ["path", text, to or "", "--graph", graph]
    elif what == "explain":
        argv = ["explain", text, "--graph", graph]
    elif what == "affected":
        argv = ["affected", text, "--graph", graph]
    else:
        return "Unknown question kind '%s': use query, path, explain, affected or report." % what
    code, said = run_graphify(argv)
    said = said.strip()
    return said[:20000] if said else ("Nothing in the map matches '%s'." % text)


def _cmd_build(a):
    rbxpaths.lower_priority(qos=True)
    st = build(a.project, a.out)
    print(json.dumps(st))
    if not st.get("ok"):
        sys.exit(1)


def _cmd_ask(a):
    print(ask(a.out, a.what, a.text, a.to, a.budget))


def register(sub):
    g = sub.add_parser("codemap", help="the project's code map (built by Graphify from the code alone)")
    s = g.add_subparsers(dest="codemap_cmd", required=True)
    b = s.add_parser("build", help="build or update a project's map")
    b.add_argument("--project", required=True)
    b.add_argument("--out", required=True, help="the map's own folder (never inside the project)")
    b.set_defaults(fn=_cmd_build)
    k = s.add_parser("ask", help="ask a project's map")
    k.add_argument("--out", required=True)
    k.add_argument("--what", required=True, choices=["query", "path", "explain", "affected", "report"])
    k.add_argument("--text", default="")
    k.add_argument("--to", default=None)
    k.add_argument("--budget", type=int, default=1500)
    k.set_defaults(fn=_cmd_ask)
