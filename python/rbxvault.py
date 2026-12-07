"""Search and read Fridae's knowledge: Roblox guides and knowledge shelves (based on LihFolk Vault V2, CC BY 4.0)."""
import contextlib, hashlib, io, json, math, os, re, sys, threading, urllib.request
from array import array
from collections import Counter, defaultdict
from concurrent.futures import ThreadPoolExecutor
from urllib.parse import urlsplit

import rbxpaths
from rbxpaths import KIT, KitError, project_dir

def guides_dir():
    mine, shipped = os.path.join(rbxpaths.knowledge_dir(), "Roblox"), os.path.join(rbxpaths.KIT, "vault", "Roblox")
    return shipped if os.path.isdir(shipped) else mine

KB = guides_dir()
_KB_AT_START = KB
API_DIR = os.path.join(KIT, "vault", "Fridae", "Data")
NOT_DOWNLOADED = "No bundled Roblox guides found on disk."
START, END = "<!-- tldr:start -->", "<!-- tldr:end -->"
SKIP_ROOT = {"SYMPTOMS.md", "LICENSE.md"}
FIELDS = {"title": 4.0, "tags": 2.5, "tldr": 2.0, "heads": 1.5, "body": 0.4, "sym": 2.0}
K1, B, SYMPTOM_WEIGHT, VAULT_INDEX_FORMAT = 1.2, 0.75, 0.0, 3
DAMP = [("46 Resource Library/", 0.5), ("57 API and Concept Atlas/", 0.5), ("52 Core Concepts/", 0.75),
        ("Start Here", 0.7), ("08 Animation/09 References/", 0.6), ("Skill - ", 0.8)]
STOP = set("a an and are as at be but by can do does for from get got how i if in into is it its make "
           "my me of on or so that the then there this to too up use using want way what when where which while "
           "why will with without you your we our not no just also should would could any some all".split())
SYN = {
    "lag": ["performance", "fps"], "laggy": ["performance", "fps"], "stutter": ["performance", "hitch"],
    "fps": ["performance", "frame"], "slow": ["performance"], "crash": ["memory", "crash"],
    "save": ["datastore"], "saving": ["datastore"], "saves": ["datastore"], "data": ["datastore"],
    "progress": ["datastore"], "wipe": ["datastore", "reset"], "dupe": ["duplication", "exploit"],
    "buy": ["purchase"], "bought": ["purchase", "receipt"], "robux": ["purchase", "monetization"],
    "exploit": ["exploiter", "security"], "hack": ["exploit", "exploiter"], "cheat": ["exploit", "anticheat"],
    "gui": ["ui"], "ui": ["gui"], "menu": ["ui", "gui"], "button": ["ui", "button"], "hud": ["ui", "hud"],
    "phone": ["mobile"], "mobile": ["phone", "touch"], "controller": ["gamepad"], "xbox": ["gamepad", "console"],
    "sword": ["weapon", "blade", "tool"], "weapon": ["tool", "weapon"], "anim": ["animation"],
    "particles": ["particle", "vfx"], "effect": ["vfx"], "effects": ["vfx"], "sound": ["audio", "sound"],
    "music": ["audio", "sound"], "npc": ["npc", "humanoid", "enemy"], "enemy": ["npc", "enemy"],
    "map": ["level", "world"], "blender": ["blender", "export"], "model": ["mesh", "model"],
    "remote": ["remoteevent"], "remotes": ["remoteevent"], "server": ["server"], "lobby": ["hub", "lobby"],
    "shop": ["shop", "store"], "pets": ["pet"], "eggs": ["egg", "hatch"], "leaderboard": ["leaderboard", "ordereddatastore"],
    "pass": ["gamepass"], "passes": ["gamepass"], "gamepass": ["game", "pass"], "gamepasses": ["game", "pass"],
    "leave": ["playerremoving", "bindtoclose"], "leaves": ["playerremoving", "bindtoclose"], "quit": ["playerremoving"],
    "servers": ["crossserver", "messagingservice"], "touches": ["touched"], "touch": ["touched"],
    "click": ["clickdetector", "mouseclick"], "clicks": ["clickdetector", "mouseclick"],
    "filter": ["textservice", "filterstringasync"], "timer": ["countdown", "round"], "round": ["round", "intermission"],
}
_STATS_LOCK, _CACHE_LOCK, _API_LOCK, _CALL_LOCK = threading.RLock(), threading.Lock(), threading.Lock(), threading.RLock()
_INDEX_RAM = _SECTIONS_RAM = _API = None
_VAULT_SUP, _PERSONAL_CACHE = {}, {}

def kb_dir():
    return KB if KB != _KB_AT_START else guides_dir()

def has_guides():
    return os.path.isdir(kb_dir())

def missing_text():
    return NOT_DOWNLOADED

def cache_path(name="lihfolk-vault-index.json"):
    return os.path.join(rbxpaths.WORK, "cache", name)

def stem(w):
    for suf, rep in (("ies", "y"), ("ing", ""), ("ed", ""), ("es", ""), ("s", "")):
        if len(w) > len(suf) + 3 and w.endswith(suf):
            return w[:-len(suf)] + rep
    return w

def tokens(s):
    out = []
    for word in re.findall(r"[A-Za-z][A-Za-z0-9]*|\d+", s):
        low = word.lower()
        if low in STOP or len(low) < 2:
            continue
        out.append(stem(low))
        parts = re.findall(r"[A-Z]+(?![a-z])|[A-Z]?[a-z]+|\d+", word)
        if len(parts) > 1:
            out += [stem(p.lower()) for p in parts if p.lower() not in STOP and len(p) > 1]
    return out

def read(path):
    return rbxpaths.slurp(path)

def rel_to(path, start):
    try:
        return os.path.relpath(path, start).replace(os.sep, "/")
    except ValueError:
        return path

def note_files():
    import rbxcategories
    files, kb = [], kb_dir()
    know = os.path.dirname(os.path.abspath(kb))
    mine = os.path.normcase(os.path.abspath(kb)) == os.path.normcase(os.path.abspath(os.path.join(rbxpaths.knowledge_dir(), "Roblox")))
    for root, dirs, fs in os.walk(kb):
        rel = os.path.relpath(root, kb)
        dirs[:] = sorted(d for d in dirs if not d.startswith((".", "_"))
                         and not (rel == "." and d in (rbxcategories.SKILLS, rbxcategories.GAMES)))
        for f in sorted(fs):
            if f.endswith(".md") and not (rel == "." and f in SKIP_ROOT):
                p = os.path.join(root, f)
                if not (mine and rbxcategories.is_yours(p, know) and rbxcategories.provenance(know) != (set(), set())):
                    files.append(p)
    return files

def _code_capped(text):
    return re.sub(r"```.*?```", lambda c: c.group(0)[:600], text, flags=re.S)

def parse(path):
    text = read(path)
    fmd, after = split_front(text)
    fm = re.match(r"^---\n(.*?)\n---\n", text, re.S)
    tm = re.search(r"^tags:\s*\[(.*?)\]", fm.group(1), re.M) if fm else None
    tags = [t.strip().strip("'\"") for t in tm.group(1).split(",")] if tm else []
    body = text[fm.end():] if fm else text
    m = re.search(re.escape(START) + r"\n(.*?)" + re.escape(END), body, re.S)
    tldr = m.group(1).strip() if m else ""
    if m:
        body = body[:m.start()] + body[m.end():]
    body = re.sub(r"<!-- related:start -->.*?<!-- related:end -->", "", body, flags=re.S)
    heads, title, summary = re.findall(r"^#{1,4} +(.+)$", body, re.M), os.path.basename(path)[:-3], ""
    if not tldr:
        summary = next((" ".join(p.strip().split())[:300] for p in re.split(r"\n\s*\n", body)
                        if p.strip() and not p.strip().startswith(("#", "|", "!", "<!--", ">", "-", "```"))), "")
    olds, by = supersession(text)
    return {
        "title": title, "path": os.path.relpath(path, kb_dir()).replace(os.sep, "/"),
        "tags": tags, "tldr": tldr, "summary": summary,
        "f": {"title": tokens(title), "tags": tokens(" ".join(tags)), "tldr": tokens(tldr),
              "heads": tokens(" ".join(heads)), "body": tokens(_code_capped(body))},
        "kb": round(len(text.encode("utf-8")) / 1024),
        "labels": note_labels("vault", title, path, fmd, text), "links": wikilinks(after),
        **({"supersedes": olds} if olds else {}), **({"superseded_by": by} if by else {}),
    }

def parse_symptoms():
    path = os.path.join(kb_dir(), "SYMPTOMS.md")
    if not os.path.exists(path):
        return []
    out, area = [], ""
    for line in read(path).split("\n"):
        if line.startswith("## "):
            area = line[3:].strip()
        elif line.startswith("- ") and line.count(" | ") >= 3:
            parts = line[2:].split(" | ")
            links = re.findall(r"\[\[([^\]|]+)", parts[-1])
            if links:
                out.append({"line": line[2:], "area": area, "links": links, "toks": tokens(" ".join(parts[:-1]) + " " + area)})
    return out

def signature(files):
    h = hashlib.sha1(("%s|format %d" % (rbxpaths.VERSION, VAULT_INDEX_FORMAT)).encode())
    for p in files + [os.path.join(kb_dir(), "SYMPTOMS.md"), os.path.abspath(__file__)]:
        if os.path.exists(p):
            st = os.stat(p)
            h.update(f"{p}|{st.st_mtime_ns}|{st.st_size}".encode())
    return h.hexdigest()

def _save_cache(path, data):
    with contextlib.suppress(OSError):
        os.makedirs(os.path.dirname(path), exist_ok=True)
        rbxpaths.write_json(path, data)

def load_index():
    global _INDEX_RAM
    kb, files = kb_dir(), note_files()
    sig, cache = signature(files), cache_path()
    with _CACHE_LOCK:
        if _INDEX_RAM and _INDEX_RAM[0] == (kb, cache, sig):
            return _INDEX_RAM[1]
    cached = rbxpaths.read_json(cache)
    if isinstance(cached, dict) and cached.get("sig") == sig:
        with _CACHE_LOCK:
            _INDEX_RAM = ((kb, cache, sig), cached)
        return cached
    docs = [parse(p) for p in files]
    for d in docs:
        d["tf"] = {f: Counter(t) for f, t in d.pop("f").items()}
        d["len"] = {f: sum(c.values()) for f, c in d["tf"].items()}
        d["tf"]["sym"], d["len"]["sym"] = Counter(), 0
    symptoms, by_title = parse_symptoms(), {d["title"]: d for d in docs}
    for s in symptoms:
        for t in s["links"]:
            if t in by_title:
                by_title[t]["tf"]["sym"].update(s["toks"])
                by_title[t]["len"]["sym"] += len(s["toks"])
    idx = {"sig": sig, "docs": docs, "symptoms": symptoms}
    _save_cache(cache, idx)
    with _CACHE_LOCK:
        _INDEX_RAM = ((kb, cache, sig), idx)
    return idx


class Docs(list):
    """Corpus list that caches inverted-index BM25F statistics between searches."""
    def stats(self, fields):
        import numpy as np
        key = tuple(fields.items())
        with _STATS_LOCK:
            st = self.__dict__.setdefault("_stats", {}).get(key)
            if st is None:
                n = len(self)
                avg = {f: sum(d["len"][f] for d in self) / n or 1 for f in fields}
                tid, terms, docs = {}, array("i"), array("i")
                for k, d in enumerate(self):
                    for t in {t for f in fields for t in d["tf"][f]}:
                        terms.append(tid.setdefault(t, len(tid)))
                        docs.append(k)
                terms = np.frombuffer(terms, dtype=np.int32)
                order = np.argsort(terms, kind="stable")
                counts = np.bincount(terms, minlength=len(tid)) if tid else np.zeros(0, dtype=np.int64)
                starts = np.zeros(len(tid) + 1, dtype=np.int64)
                np.cumsum(counts, out=starts[1:])
                st = {"avg": avg, "tid": tid, "counts": counts, "starts": starts,
                      "docs": np.frombuffer(docs, dtype=np.int32)[order], "tf": {}, "lock": threading.Lock()}
                self._stats[key] = st
            return st

    def df(self, st, t):
        i = st["tid"].get(t)
        return 0 if i is None else int(st["counts"][i])

    def postings(self, st, fields, t):
        import numpy as np
        hit = st["tf"].get(t)
        if hit is None:
            i, avg = st["tid"][t], st["avg"]
            ids = st["docs"][st["starts"][i]:st["starts"][i + 1]]
            tfw = np.array([sum(w * self[k]["tf"][f].get(t, 0) / (1 - B + B * self[k]["len"][f] / avg[f])
                                for f, w in fields.items()) for k in ids.tolist()], dtype=np.float64)
            hit = (ids, tfw)
            with st["lock"]:
                if len(st["tf"]) > 20000:
                    st["tf"].clear()
                st["tf"][t] = hit
        return hit

    def warm(self, fields, min_df=100):
        st = self.stats(fields)
        for _, t in sorted(((int(c), t) for t, c in zip(st["tid"], st["counts"].tolist()) if c >= min_df), reverse=True):
            self.postings(st, fields, t)

    def part(self, key, keep):
        with _STATS_LOCK:
            parts = self.__dict__.setdefault("_parts", {})
            if key not in parts:
                parts[key] = Docs(d for d in self if keep(d))
            return parts[key]

def bm25f(query_terms, docs, fields=None):
    fields, n = fields or FIELDS, len(docs)
    if not n:
        return []
    if isinstance(docs, Docs):
        import numpy as np
        st, scores = docs.stats(fields), np.zeros(n, dtype=np.float64)
        for t, qw in query_terms.items():
            df = docs.df(st, t)
            if df:
                ids, tfw = docs.postings(st, fields, t)
                scores[ids] += qw * math.log(1 + (n - df + 0.5) / (df + 0.5)) * tfw / (K1 + tfw)
        return scores.tolist()
    avg = {f: sum(d["len"][f] for d in docs) / n or 1 for f in fields}
    df = Counter(t for d in docs for t in {t for f in fields for t in d["tf"][f]})
    scores = []
    for d in docs:
        s = 0.0
        for t, qw in query_terms.items():
            if not df[t]:
                continue
            tf = sum(w * d["tf"][f].get(t, 0) / (1 - B + B * d["len"][f] / avg[f]) for f, w in fields.items())
            if tf:
                s += qw * math.log(1 + (n - df[t] + 0.5) / (df[t] + 0.5)) * tf / (K1 + tf)
        scores.append(s)
    return scores

def query_terms(q):
    terms = Counter(tokens(q))
    for w in re.findall(r"[a-z]+", q.lower()):
        for s in SYN.get(w, []):
            terms[stem(s)] += 0.4
    return terms

def _symptom_hits(terms, symptoms):
    if not symptoms:
        return []
    sdf = Counter(t for s in symptoms for t in set(s["toks"]))
    ns, avg, hits = len(symptoms), sum(len(s["toks"]) for s in symptoms) / len(symptoms), []
    for s in symptoms:
        c = Counter(s["toks"])
        sc = sum(qw * math.log(1 + (ns - sdf[t] + 0.5) / (sdf[t] + 0.5)) * c[t] * (K1 + 1)
                 / (c[t] + K1 * (1 - B + B * len(s["toks"]) / avg)) for t, qw in terms.items() if t in c)
        if sc > 0:
            hits.append((sc, s))
    hits.sort(key=lambda x: -x[0])
    return hits

def _top_symptoms(hits):
    return [s for sc, s in hits[:3] if sc >= 0.6 * hits[0][0]] if hits else []

def symptom_matches(q, idx=None):
    return _top_symptoms(_symptom_hits(query_terms(q), (idx or load_index())["symptoms"]))

def search(q, k=3, idx=None):
    idx = idx or load_index()
    docs, terms = idx["docs"], query_terms(q)
    scores, by_title = bm25f(terms, docs), {d["title"]: i for i, d in enumerate(docs)}
    hits = _symptom_hits(terms, idx["symptoms"])
    top = hits[0][0] if hits else 0
    for sc, s in hits[:8]:
        for t in s["links"]:
            if t in by_title and sc >= 0.5 * top:
                scores[by_title[t]] += SYMPTOM_WEIGHT * sc
    for i, d in enumerate(docs):
        for prefix, mult in DAMP:
            if d["path"].startswith(prefix) or d["title"].endswith(prefix):
                scores[i] *= mult
    order = sorted(range(len(docs)), key=lambda i: -scores[i])[:k]
    return [(scores[i], docs[i]) for i in order if scores[i] > 0], _top_symptoms(hits)

def find_note(title, idx):
    low = title.lower()
    hit = next((d for d in idx["docs"] if d["title"].lower() == low), None)
    if hit:
        return hit
    cands = [d for d in idx["docs"] if low in d["title"].lower()]
    return cands[0] if len(cands) == 1 else None

def print_section(title, heading, idx):
    d = find_note(title, idx)
    if not d:
        sys.exit(f"note not found (or ambiguous): {title}")
    text = read(os.path.join(kb_dir(), d["path"]))
    heads = [(m.start(), len(m.group(1)), m.group(2).strip()) for m in re.finditer(r"^(#{2,3}) +(.+)$", text, re.M)]
    end_of = lambda pos, level: nxt.start() if (nxt := re.compile(r"^#{2,%d} " % level, re.M).search(text, pos + 1)) else len(text)
    if heading is None:
        print(f"{d['title']} ({d['path']}, {d['kb']} KB)")
        for pos, lvl, h in heads:
            print("  " * (lvl - 1) + "#" * lvl + " " + h + "  (%s)" % size_text(len(text[pos:end_of(pos, lvl)].encode("utf-8"))))
        return
    hit = [h for h in heads if heading.lower() in h[2].lower()]
    if not hit:
        sys.exit(f"no heading containing '{heading}' in {d['title']}; use --sections")
    pos, level, _ = hit[0]
    end = end_of(pos, level)
    print(cap_text(text[pos:end].rstrip(), [(lvl, h) for p, lvl, h in heads if pos < p < end and lvl > level], d["title"], "vault"))

def tldr_parts(d):
    if not d["tldr"]:
        return ([d["summary"]] if d["summary"] else []), ""
    bullets, more = [], ""
    for line in d["tldr"].split("\n"):
        line = line.lstrip(">").strip()
        if not line or line.startswith("[!tldr]"):
            continue
        if line.startswith("Cost:"):
            m = re.search(r"Read more:\s*(.*)", line)
            more = m.group(1).replace("## ", "").strip() if m else ""
            continue
        bullets.append(line if line.startswith("- ") else "- " + line)
    return bullets, more

def api_index():
    global _API
    with _API_LOCK:
        if _API is None:
            api = defaultdict(list)
            for cls, info in rbxpaths.read_json(os.path.join(API_DIR, "roblox_api.json"), {}).get("classes", {}).items():
                api[cls].append((None, info.get("deprecated", 0)))
                for m, st in info.get("members", {}).items():
                    api[m].append((cls, st))
            for key, st in rbxpaths.read_json(os.path.join(API_DIR, "api_overrides.json"), {}).items():
                if not key.startswith("_") and "." in key:
                    cls, m = key.split(".", 1)
                    api[m][:] = [r for r in api[m] if r[0] != cls] + [(cls, st)]
            _API = api
        return _API

def api_status(cls, mem):
    return [r for r in api_index().get(mem or cls, []) if mem is None or r[0] == cls]

def api_notes(text):
    out, seen = [], set()
    for m in re.finditer(r"\b([A-Z][A-Za-z0-9]+)(?:[.:]([A-Z][A-Za-z0-9]+))?\b", text):
        cls, mem = m.group(1), m.group(2)
        rows, name = api_status(cls, mem), mem or cls
        if rows and name not in seen and all(st for _, st in rows):
            seen.add(name)
            c, st = rows[0]
            out.append(f"- {c + '.' if c else ''}{name}: deprecated" + (f", use {st}" if isinstance(st, str) else ""))
    return out

def main(idx=None):
    with contextlib.suppress(AttributeError, ValueError):
        sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    args = sys.argv[1:]
    if not args or args[0] in ("-h", "--help"):
        return print(__doc__)
    idx = idx or load_index()
    if args[0] == "--api":
        for m in re.finditer(r"([A-Za-z0-9]+)(?:[.:]([A-Za-z0-9]+))?", " ".join(args[1:])):
            cls, mem = m.group(1), m.group(2)
            rows = api_status(cls, mem)
            if not rows:
                print(f"{m.group(0)}: not in the API snapshot (check the name)")
            for c, st in rows[:4]:
                state = "current" if not st else "deprecated" + (f", use {st}" if isinstance(st, str) else "")
                print(f"{c + '.' if c else ''}{mem or cls}: {state}")
        return
    k, words, it = 3, [], iter(args)
    for a in it:
        if a == "--":
            words += list(it)
            break
        if a == "-k":
            k = int(next(it))
        else:
            words.append(a)
    q = " ".join(words)
    results, symptoms = search(q, k, idx)
    if not results:
        return print("no match; try other words")
    shown = set()
    for rank, (_, d) in enumerate(results, 1):
        bullets, more = tldr_parts(d)
        print(f"{rank}. {d['title']}")
        bullets = [b for b in bullets if b not in shown]
        shown.update(bullets)
        if bullets:
            print("\n".join(bullets))
        if more and rank == 1:
            print("Sections: " + more)
    notes = api_notes(q)
    if notes:
        print("API status (snapshot):\n" + "\n".join(notes))
    if symptoms:
        print("Symptoms (symptom | cause | fix | note):\n" + "\n".join("- " + s["line"] for s in symptoms))


# ======================================================================= shelves (rbxkit)
SHELVES = ("vault", "guides", "team", "game", "yours", "skills")
KNOWLEDGE = tuple(s for s in SHELVES if s != "skills")
PERSONAL, SHIPPED = ("game", "yours"), ("vault", "guides", "team")
SECTION_FIELDS = {"title": 2.0, "tldr": 1.0, "heads": 3.0, "body": 1.0}
READ_CAP, GUIDES_CACHE_NAME, INDEX_FORMAT = 12000, "knowledge-sections-index.json", 4
OPENING, WHOLE = "(opening)", "(whole file)"
_FM_RE = re.compile(r"^\ufeff?---[ \t]*\r?\n(.*?)\r?\n---[ \t]*(\r?\n|$)", re.S)
_FENCE = re.compile(r"^[ \t]{0,3}(```+|~~~+)")
_NAV = re.compile(r"^(related|see also|connected notes|files|sources|references|further reading)\b", re.I)
_HEAD = re.compile(r"^(#{1,6})[ \t]+(.+?)[ \t]*#*[ \t]*$")
KINDS = ("rule", "lesson", "taste", "reference", "guide")
SOURCES = ("lihfolk", "user", "agent", "community", "game", "fridae")
_KIND_WORDS = {
    "rule": "rule", "rules": "rule", "house-rule": "rule", "house-rules": "rule", "policy": "rule",
    "lesson": "lesson", "lessons": "lesson", "learned": "lesson", "learning": "lesson", "note": "lesson",
    "taste": "taste", "style": "taste", "preference": "taste",
    "reference": "reference", "atlas": "reference", "glossary": "reference", "case-study": "reference",
    "hub": "reference", "api": "reference", "card": "reference", "concept": "reference", "teardown": "reference",
    "guide": "guide", "how-to": "guide", "howto": "guide", "tutorial": "guide", "checklist": "guide",
    "recipe": "guide", "build": "guide", "template": "guide", "troubleshooting": "guide", "playbook": "guide",
}
_REFERENCE_FOLDERS = ("46 Resource Library/", "52 Core Concepts/", "57 API and Concept Atlas/", "62 Engine Reference Cards/")
_LEARNED = re.compile(r"^learned in fridae\b", re.I)
_CREDIT = re.compile(r"(CC BY[^\n]{0,40}LihFolk|LihFolk[^\n]{0,40}CC BY|\(c\)[^\n]{0,20}LihFolk)", re.I)
_DATE = re.compile(r"\b(\d{4})-(\d{2})(?:-(\d{2}))?\b")
_USER_BY = {"user", "you", "me", "the user", "owner", "human"}
_WIKILINK = re.compile(r"\[\[([^\]\|#\n]+)(?:#[^\]\|\n]*)?(?:\|[^\]\n]*)?\]\]")
_WIKI_VALUE = re.compile(r"^\[\[([^\]\|#]+)(?:#[^\]\|]*)?(?:\|[^\]]*)?\]\]$")
_LIST_ITEM = re.compile(r'\s*(?:"((?:[^"\\]|\\.)*)"|\'([^\']*)\'|([^,]+?))\s*(?:,|$)')
LINKS_MAX = 40
_IRREGULAR = {
    "chos": "choos", "chosen": "choos", "picked": "pick", "mad": "mak", "made": "mak", "built": "build",
    "went": "go", "gone": "go", "ran": "run", "wrote": "writ", "written": "writ", "liked": "lik",
    "hated": "hat", "hate": "hat", "felt": "feel", "saw": "see", "seen": "see", "kept": "keep",
    "bought": "buy", "sold": "sell", "paid": "pay", "taught": "teach", "thought": "think", "led": "lead",
}
_JOIN = re.compile(r"\b(data)[ \t-]+(stores?)\b", re.I)
TEAM = os.path.join(KIT, "vault", "Fridae", "Team")
PROMOTE_AT, LINKED_MAX, DIRECT_KEPT, LINK_COVER, LINK_CANDIDATES = 0.2, 2, 3, 0.6, 24
LINK_FIELDS = ("title", "tags", "tldr", "heads")
RAG_TIMEOUT, PASSAGE_CHARS, ANSWER_CHARS, CONTEXT_MARK = 3.0, 700, 3200, "Context: "
_LOOPBACK = urllib.request.build_opener(urllib.request.ProxyHandler({}))
_LOOPBACK_HOSTS = ("127.0.0.1", "localhost", "::1")
LOOKUP_K, LOOKUP_MAX, LOOKUP_CHARS = 3, 6, 600
NOTE_ACTIONS, POINTER_AT, POINTERS = ("note", "notes", "forget", "rule_edit", "upkeep"), 0.5, 2

def size_text(n):
    return "%.1f KB" % (n / 1024)

def split_front(text):
    m = _FM_RE.match(text or "")
    if not m:
        return {}, text
    fm, key = {}, None
    for line in m.group(1).splitlines():
        mm = re.match(r"^([A-Za-z_][\w.-]*):[ \t]*(.*)$", line)
        if mm:
            key, val = mm.group(1), mm.group(2).strip()
            fm[key] = "" if val in (">", "|", ">-", "|-", ">+", "|+") else val.strip("\"'")
        elif key and line[:1] in (" ", "\t"):
            fm[key] = (fm[key] + " " + line.strip()).strip()
    return fm, text[m.end():]

def game_name(project):
    return os.path.basename(os.path.normpath(project)) if project else ""

def _fm_list(v):
    v = (v or "").strip()
    v = v[1:-1] if v.startswith("[") and v.endswith("]") else v
    return [x.strip().strip("'\"") for x in re.split(r"[,\s]+", v) if x.strip().strip("'\"")]

def _kind_word(w):
    w = (w or "").strip().casefold()
    w = w.split("/", 1)[1] if w.startswith(("type/", "kind/")) else w
    return _KIND_WORDS.get(w) or (w if w in KINDS else "")

def _in_kb(path):
    try:
        kb = os.path.abspath(kb_dir())
        return os.path.commonpath([kb, os.path.abspath(path)]) == kb
    except ValueError:
        return False

def note_labels(shelf, title, path, fm=None, body="", project=""):
    fm, norm = fm or {}, (path or "").replace(os.sep, "/")
    base, t = os.path.basename(norm), (title or "").casefold()
    kb_rel = os.path.relpath(path, kb_dir()).replace(os.sep, "/") if path and _in_kb(path) else ""
    kind = _kind_word(fm.get("kind")) or _kind_word(fm.get("type")) or next(
        (kw for tag in _fm_list(fm.get("tags")) if (tag.casefold().startswith(("type/", "kind/")) or tag.casefold() in KINDS) and (kw := _kind_word(tag))), "")
    if not kind:
        kind = ("rule" if t in ("house rules", "house rules.md") else
                "taste" if "/taste/" in "/" + norm.casefold() else
                "lesson" if t in ("lessons.md", "studio-lessons", "lessons") else
                "reference" if kb_rel.startswith(_REFERENCE_FOLDERS) or t == "glossary" or base in ("PROJECT.md", "GAME.md") else
                {"vault": "reference", "guides": "guide", "team": "guide"}.get(shelf, "lesson"))
    src = (fm.get("source") or fm.get("origin") or "").strip().casefold()
    source = (src if src in SOURCES else
              "community" if fm.get("contributor") or fm.get("submitted_by") else
              "game" if shelf == "game" else
              ("user" if fm["by"].strip().casefold() in _USER_BY else "agent") if fm.get("by") else
              "lihfolk" if kb_rel or "/lihfolk/" in norm.casefold() or (body and _CREDIT.search(body[-4000:] + body[:2000])) else
              "agent" if t in ("studio-lessons", "lessons.md") else
              "fridae" if shelf in ("guides", "team") else "user")
    day = next(("%s-%s-%s" % (m.group(1), m.group(2), m.group(3) or "01")
                for key in ("updated", "date", "when", "created", "verified", "last_verified")
                if (m := _DATE.search(fm.get(key) or ""))), "")
    return {"game": game_name(project) if project else "all", "kind": kind, "source": source, "date": day}

def section_labels(labels, heading, parents=()):
    return dict(labels, kind="lesson", source="agent") if any(_LEARNED.match(h or "") for h in list(parents or ()) + [heading or ""]) else labels

def _plain(s):
    s = re.sub(r"\[\[([^\]\|]+)\|([^\]]+)\]\]", r"\2", s)
    s = re.sub(r"\[\[([^\]#\|]+)(#[^\]]*)?\]\]", r"\1", s)
    return " ".join(re.sub(r"[*_`]{1,3}", "", re.sub(r"!?\[([^\]]*)\]\([^)]*\)", r"\1", s)).split())

def note_gist(fm, body, words=30):
    g = (fm or {}).get("description") or (fm or {}).get("summary") or ""
    if not g:
        fence, para = False, []
        for line in body.split("\n"):
            st = line.strip()
            if _FENCE.match(st):
                fence = not fence
                if para:
                    break
                continue
            if fence:
                continue
            if not st or st.startswith(("#", "|", "!", "<!--", ">", "---", "***")) or _HEAD.match(st) or re.match(r"^(source labels|license|credit)\b", st, re.I):
                if para:
                    break
                continue
            para.append(st.lstrip("-*+ ").strip() if not para else st)
            if st.startswith(("- ", "* ", "+ ")):
                break
        g = " ".join(para)
        m = re.search(r"(?<=[.!?])\s", g)
        if m and len(g[:m.start()].split()) >= 4:
            g = g[:m.start()]
    w = _plain(g).split()
    return " ".join(w[:words]) + ("…" if len(w) > words else "")

def wikilinks(text, limit=LINKS_MAX):
    out, seen = [], set()
    for m in _WIKILINK.finditer(text or ""):
        t = " ".join(m.group(1).split()).casefold()
        t = (t[:-3] if t.endswith(".md") else t).rsplit("/", 1)[-1]
        if t and t not in seen:
            seen.add(t)
            out.append(t)
            if len(out) >= limit:
                break
    return out


# ------------------------------------------------------------------ superseded notes
def _title_value(v):
    v = v.strip().strip("\"'").strip()
    m = _WIKI_VALUE.match(v)
    v = " ".join((m.group(1) if m else v).replace('\\"', '"').split())
    return (v[:-3] if v.casefold().endswith(".md") else v).rsplit("/", 1)[-1].strip()

def front_titles(text, key):
    m = _FM_RE.match(text or "")
    if not m:
        return []
    lines = m.group(1).splitlines()
    for n, line in enumerate(lines):
        mm = re.match(r"^%s[ \t]*:[ \t]*(.*)$" % re.escape(key), line)
        if not mm:
            continue
        v = mm.group(1).strip()
        if not v:
            vals = []
            for nxt in lines[n + 1:]:
                item = re.match(r"^[ \t]*-[ \t]+(.+)$", nxt)
                if not item:
                    break
                vals.append(item.group(1))
        elif v.startswith("[") and not v.startswith("[["):
            vals = [a or b or c for a, b, c in _LIST_ITEM.findall(v[1:-1] if v.endswith("]") else v[1:])]
        else:
            vals = [v]
        out, seen = [], set()
        for x in vals:
            t = _title_value(x)
            if t and t.casefold() not in seen:
                seen.add(t.casefold())
                out.append(t)
        return out
    return []

def supersession(text):
    by = front_titles(text, "superseded_by")
    return front_titles(text, "supersedes"), (by[0] if by else "")

def superseded_map(entries=(), sidecars=None):
    claims, marks = {}, {}
    for d in entries:
        if d.get("superseded_by"):
            marks.setdefault(d["title"].casefold(), d["superseded_by"])
        for old in d.get("supersedes") or ():
            claims.setdefault(old.casefold(), d["title"])
    return {old: new for old, new in {**claims, **(sidecars or {}), **marks}.items() if new and new.casefold() != old}

def _cf(title):
    return " ".join(str(title or "").split()).casefold()

def _shelf_order(shelf):
    return ((shelf, "yours" if shelf == "game" else "game") + SHIPPED if shelf in PERSONAL
            else (shelf,) + tuple(s for s in SHIPPED if s != shelf) + PERSONAL)

def note_key(d, shelf=None):
    return (shelf or d.get("shelf") or "vault", _cf(d.get("title")))

def known_titles(pairs):
    out = {}
    for shelf, title in pairs:
        out.setdefault(_cf(title), set()).add(shelf)
    return out

def supersession_map(entries=(), marks=(), known=None):
    known = known or {}
    find = lambda title, order: next((s for s in order if s in known.get(_cf(title), ())), None)
    claims, side, own = {}, {}, {}
    for shelf, title, olds, by in entries:
        if by:
            own.setdefault((shelf, _cf(title)), (by, find(by, _shelf_order(shelf))))
        for old in olds or ():
            where = find(old, _shelf_order(shelf))
            if where:
                claims.setdefault((where, _cf(old)), (title, shelf))
    for old, shelf, new, folder in marks:
        where = shelf or find(old, SHIPPED)
        if where:
            side[(where, _cf(old))] = (new, find(new, _shelf_order(folder)))
    return {k: (new, sh) for k, (new, sh) in {**claims, **side, **own}.items()
            if new and not (_cf(new) == k[1] and sh in (None, k[0]))}

def replacement_of(sup, d, shelf=None):
    return sup.get(note_key(d, shelf)) if sup else None

def replaced_by(sup, d, shelf=None):
    hit = replacement_of(sup, d, shelf)
    return hit[0] if hit else None

def place_superseded(items, k, replacement_of, note_of, fetch=None):
    rest, out, sunk, placed = list(items), [], [], set()
    at = lambda key, seq: next((n for n, y in enumerate(seq) if note_of(y) == key), None)
    repl_key = lambda item: ((r := replacement_of(item)) and r[1] and (r[1], _cf(r[0]))) or None
    while rest and len(out) + len(sunk) < k:
        x = rest.pop(0)
        r = replacement_of(x)
        if not r:
            out.append(x)
            continue
        key = (r[1], _cf(r[0])) if r[1] else None
        p = at(key, out) if key else None
        if p is not None:
            q = p + 1
            while q < len(out) and (note_of(out[q]) == key or repl_key(out[q]) == key):
                q += 1
            out.insert(q, x)
            continue
        if key is None or key in placed:
            sunk.append(x)
            continue
        j = at(key, rest)
        y = rest.pop(j) if j is not None else (fetch(key, x) if fetch else None)
        if y is None:
            sunk.append(x)
            continue
        placed.add(key)
        rest[:0] = [y, x]
    return (out[:max(0, k - len(sunk))] + sunk)[:k]

def _sup_entries(docs, shelf=None):
    make = lambda: ([(shelf or d["shelf"], d["title"], d.get("supersedes"), d.get("superseded_by"))
                     for d in docs if d.get("supersedes") or d.get("superseded_by")],
                    known_titles((shelf or d["shelf"], d["title"]) for d in docs))
    if isinstance(docs, Docs):
        with _STATS_LOCK:
            if "_sup_entries" not in docs.__dict__:
                docs.__dict__["_sup_entries"] = make()
            return docs.__dict__["_sup_entries"]
    return make()

def _vault_by_title(idx):
    with _STATS_LOCK:
        store = idx.setdefault("_derived", {})
        if "by_title" not in store:
            store["by_title"] = {_cf(d["title"]): d for d in idx["docs"]}
        return store["by_title"]

def _personal_docs(project=None):
    docs = [d for t, p in yours_files() for d in _section_docs("yours", t, p, p)]
    project = project_dir() if project is None else project
    if project and os.path.isdir(project):
        docs += [d for t, p in game_files(project) for d in _section_docs("game", t, p, p, "", project)]
    return docs

def _vault_sup(idx=None):
    sig = idx.get("sig") if idx else signature(note_files())
    with _CACHE_LOCK:
        hit = _VAULT_SUP.get(sig)
    if hit is None:
        idx = idx or load_index()
        hit = _sup_entries(idx["docs"], "vault")
        with _CACHE_LOCK:
            _VAULT_SUP.clear()
            _VAULT_SUP[idx.get("sig", sig)] = hit
    return hit

def superseded_for(idx=None, docs=None, project=None, vault=False):
    import rbxnotes
    project = project_dir() if project is None else project
    entries, known = _vault_sup(idx) if idx or vault else ([], {})
    more, more_known = _sup_entries(_personal_docs(project) if docs is None else docs)
    if more_known:
        known = {t: shelves | more_known.get(t, set()) for t, shelves in known.items()}
        known.update({t: s for t, s in more_known.items() if t not in known})
    return supersession_map(entries + more, rbxnotes.sidecar_marks(project or None), known)

def label_text(labels, project=""):
    if not labels:
        return ""
    where = "this game" if labels.get("game") not in (None, "", "all") else labels.get("source") or ""
    return "[%s]" % " · ".join(b for b in (labels.get("kind") or "", where, (labels.get("date") or "")[:7]) if b)

def day_number(date):
    m = _DATE.search(date or "")
    return int("%s%s%s" % (m.group(1), m.group(2), m.group(3) or "01")) if m else 0

def normalize_filters(a, project=None):
    out, g = {}, str(a.get("game") or "").strip().casefold()
    if g and g not in ("all", "any", "everything", "*"):
        if g in ("this", "current", "this game", "mine") or (project and g == game_name(project).casefold()):
            if not project:
                raise KitError("game 'this' needs a chat with a game project.")
            out["game"] = "this"
        elif g in ("general", "shared", "all games", "every game", "none"):
            out["game"] = "general"
        else:
            raise KitError("game must be 'this' (this game's notes only), 'general' (notes for every game) or 'all'.")
    for key, allowed in (("kind", KINDS), ("source", SOURCES)):
        v = a.get(key)
        vals = [str(x).strip().casefold() for x in (v if isinstance(v, list) else re.split(r"[,\s|]+", str(v or ""))) if str(x).strip()]
        if key == "kind":
            vals = [_KIND_WORDS.get(x, x) for x in vals]
        if any(x not in allowed for x in vals):
            raise KitError("%s must be one or more of: %s." % (key, ", ".join(allowed)))
        if vals:
            out[key] = sorted(set(vals))
    since = a.get("since")
    if since not in (None, ""):
        if isinstance(since, int) and since > 10000000:
            out["since"] = since
        else:
            m = re.match(r"^\s*(\d{4})(?:-(\d{1,2}))?(?:-(\d{1,2}))?\s*$", str(since))
            if not m:
                raise KitError("since must be a date: YYYY, YYYY-MM or YYYY-MM-DD.")
            out["since"] = int("%s%02d%02d" % (m.group(1), int(m.group(2) or 1), int(m.group(3) or 1)))
    return out

def labels_match(labels, filters):
    if not filters:
        return True
    labels, g = labels or {}, filters.get("game")
    if (g == "this" and labels.get("game") in (None, "", "all")) or (g == "general" and labels.get("game") not in (None, "", "all")):
        return False
    if (filters.get("kind") and labels.get("kind") not in filters["kind"]) or (filters.get("source") and labels.get("source") not in filters["source"]):
        return False
    return not (filters.get("since") and day_number(labels.get("date")) < filters["since"])

def parse_sections(text):
    fm, body = split_front(text)
    heads, fence, pos = [], None, 0
    for line in body.splitlines(keepends=True):
        f = _FENCE.match(line)
        if f:
            mark = f.group(1)
            if fence is None:
                fence = mark
            elif mark[0] == fence[0] and len(mark) >= len(fence) and not line.strip()[len(mark):].strip():
                fence = None
        elif fence is None:
            h = _HEAD.match(line.rstrip("\r\n"))
            if h and len(h.group(1)) <= 3:
                heads.append((pos, len(h.group(1)), h.group(2).strip()))
        pos += len(line)
    label, first_h1 = "", None
    if heads and heads[0][1] == 1 and not body[:heads[0][0]].strip():
        first_h1 = heads.pop(0)
        label = first_h1[2]
    label, secs, first = label or fm.get("name", ""), [], (heads[0][0] if heads else len(body))
    open_from = (first if (nl := body.find("\n", first_h1[0])) < 0 else min(nl + 1, first)) if first_h1 else 0
    if body[open_from:first].strip():
        secs.append({"heading": OPENING if heads else WHOLE, "level": 0, "parents": [], "start": 0, "own_end": first, "end": first})
    stack = []
    for i, (p, lvl, h) in enumerate(heads):
        own_end = heads[i + 1][0] if i + 1 < len(heads) else len(body)
        end = next((q for q, ll, _ in heads[i + 1:] if ll <= lvl), len(body))
        stack = [s for s in stack if s[0] < lvl]
        secs.append({"heading": h, "level": lvl, "parents": [s[1] for s in stack], "start": p, "own_end": own_end, "end": end})
        stack.append((lvl, h))
    return {"fm": fm, "body": body, "label": label, "description": fm.get("description", ""), "sections": secs}

def _norm(t):
    return t[:-1] if len(t) > 4 and t.endswith("e") else t

def _pfold(t):
    t = _norm(t)
    return _IRREGULAR.get(t, t)

def _fold_terms(q, fold):
    terms = Counter()
    for t, w in query_terms(q).items():
        terms[fold(t)] += w
    return terms

def stokens(s): return [_norm(t) for t in tokens(s)]
def squery_terms(q): return _fold_terms(q, _norm)
def ptokens(s): return [_pfold(t) for t in tokens(_JOIN.sub(r"\1\2", s))]
def pquery_terms(q): return _fold_terms(_JOIN.sub(r"\1\2", q), _pfold)

def _is_lesson(shelf, fm, title):
    return shelf in PERSONAL and (fm.get("kind") == "lesson" or title in ("lessons.md", "studio-lessons"))

def _section_docs(shelf, title, path, rel, label_hint="", project=""):
    if shelf not in PERSONAL:
        return _parse_section_docs(shelf, title, path, rel, label_hint, project)
    key = (shelf, title, path, rel, label_hint, project)
    try:
        st = os.stat(path)
        sig = (st.st_mtime_ns, st.st_size)
    except OSError:
        sig = None
    with _CACHE_LOCK:
        hit = _PERSONAL_CACHE.get(key)
    if sig is not None and hit and hit[0] == sig:
        return hit[1]
    out = _parse_section_docs(shelf, title, path, rel, label_hint, project)
    if sig is not None:
        with _CACHE_LOCK:
            if len(_PERSONAL_CACHE) > 50000:
                _PERSONAL_CACHE.clear()
            _PERSONAL_CACHE[key] = (sig, out)
    return out

def _parse_section_docs(shelf, title, path, rel, label_hint="", project=""):
    try:
        text = read(path)
    except (OSError, UnicodeDecodeError):
        return []
    p = parse_sections(text)
    label, tok, lesson = p["label"] or label_hint or title, (ptokens if shelf in PERSONAL else stokens), _is_lesson(shelf, p["fm"], title)
    labels, gist = note_labels(shelf, title, path, p["fm"], text, project), p["description"] or note_gist(p["fm"], p["body"])
    olds, by = supersession(text)
    sup = {**({"supersedes": olds} if olds else {}), **({"superseded_by": by} if by else {})}
    out = []
    for i, s in enumerate(p["sections"]):
        own = p["body"][s["start"]:s["own_end"]]
        if s["level"]:
            own = own.split("\n", 1)[1] if "\n" in own else ""
        heads = " ".join(s["parents"] + ([s["heading"]] if s["level"] else [label]))
        tf = {"title": Counter(tok(title.replace("-", " ") + " " + label)), "tldr": Counter(tok(gist)),
              "heads": Counter(tok(heads)), "body": Counter(tok(_code_capped(own)))}
        out.append({"shelf": shelf, "title": title, "label": label, "rel": rel, "path": path, "i": i,
                    "heading": s["heading"], "parents": s["parents"], "level": s["level"], "size": s_size(p, s),
                    "own": len(own.strip()), "tf": tf, "len": {k: sum(c.values()) for k, c in tf.items()},
                    "lesson": lesson, "labels": section_labels(labels, s["heading"], s["parents"]), "links": wikilinks(own), **sup})
    return out

def skill_docs(project=None):
    import rbxskills
    return [{"shelf": "skills", "title": s["id"], "text": rbxskills.summary(s), "applies": s["applies"], "owner": s["owner"]}
            for s in rbxskills.library(project)]

def guide_files():
    import rbxkit_mcp
    out, seen, ref_dirs = [], set(), set()
    for name, (rel, _) in rbxkit_mcp.KIT_GUIDES.items():
        path = os.path.normpath(os.path.join(KIT, rel))
        if rel.endswith(".md") and os.path.isfile(path) and path not in seen:
            out.append((name, path))
            seen.add(path)
    for name, (rel, _) in rbxkit_mcp.KIT_GUIDES.items():
        refs = os.path.join(os.path.dirname(os.path.normpath(os.path.join(KIT, rel))), "references")
        if refs not in ref_dirs and os.path.isdir(refs):
            ref_dirs.add(refs)
            for f in sorted(os.listdir(refs)):
                path = os.path.join(refs, f)
                if f.endswith(".md") and not f.startswith(".") and path not in seen:
                    out.append(("%s/%s" % (name, f[:-3]), path))
                    seen.add(path)
    return out

def kit_team_dir():
    return TEAM

def team_files(folder):
    return [(f[:-3], os.path.join(folder, f)) for f in sorted(os.listdir(folder)) if f.endswith(".md") and not f.startswith(".")] if os.path.isdir(folder) else []

def _team_label(expert_id):
    names = {e.get("id"): e.get("name") for e in rbxpaths.read_json(os.path.join(TEAM, "roster.json"), []) if isinstance(e, dict)}
    return "%s (team expert)" % (names.get(expert_id) or expert_id)

def game_files(project):
    import rbxnotes
    bible = rbxpaths.bible_path(project)
    cands = ([(os.path.basename(bible), bible)] if bible else []) + [("lessons.md", os.path.join(project, ".fridae", "lessons.md"))]
    return [(t, p) for t, p in cands if os.path.isfile(p)] + rbxnotes.shelf_files(rbxnotes.game_notes(project))

def yours_files():
    import rbxnotes
    return rbxnotes.yours_files()

def _kit_files():
    return [("guides", t, p) for t, p in guide_files()] + [("team", t, p) for t, p in team_files(kit_team_dir())]

def load_sections():
    global _SECTIONS_RAM
    files = _kit_files()
    h = hashlib.sha1(("%s|%s" % (INDEX_FORMAT, rbxpaths.VERSION)).encode())
    for _, t, p in files + [("", "", os.path.abspath(__file__)), ("", "", os.path.join(TEAM, "roster.json"))]:
        if os.path.exists(p):
            st = os.stat(p)
            h.update(f"{t}|{p}|{st.st_mtime_ns}|{st.st_size}".encode())
    sig, path = h.hexdigest(), cache_path(GUIDES_CACHE_NAME)
    ram_key = (KIT, TEAM, path, sig)
    with _CACHE_LOCK:
        if _SECTIONS_RAM and _SECTIONS_RAM[0] == ram_key:
            return _SECTIONS_RAM[1]
    cached = rbxpaths.read_json(path)
    if isinstance(cached, dict) and cached.get("sig") == sig:
        with _CACHE_LOCK:
            _SECTIONS_RAM = (ram_key, cached["docs"])
        return cached["docs"]
    docs = [d for shelf, t, p in files for d in _section_docs(shelf, t, p, rel_to(p, KIT), _team_label(t) if shelf == "team" else "")]
    for d in docs:
        if d["shelf"] == "team":
            d["label"] = _team_label(d["title"])
    _save_cache(path, {"sig": sig, "docs": docs})
    with _CACHE_LOCK:
        _SECTIONS_RAM = (ram_key, docs)
    return docs

def section_corpus(project=None, kit=None):
    docs = list(load_sections() if kit is None else kit)
    docs += [d for t, p in yours_files() for d in _section_docs("yours", t, p, p)]
    project = project_dir() if project is None else (project if project and os.path.isdir(project) else None)
    if not project:
        return docs
    mine = team_files(os.path.join(project, ".fridae", "team", "experts"))
    if mine:
        ids = {t for t, _ in mine}
        docs = [d for d in docs if not (d["shelf"] == "team" and d["title"] in ids)]
        docs += [d for t, p in mine for d in _section_docs("team", t, p, p, _team_label(t), project)]
    return docs + [d for t, p in game_files(project) for d in _section_docs("game", t, p, p, "", project)]

def _coverage(terms, tf, fields):
    return sum(w for t, w in terms.items() if any(tf[f].get(t) for f in fields)) / (sum(terms.values()) or 1)

def search_sections(q, shelves, k, docs=None):
    docs, hits = section_corpus() if docs is None else docs, []
    for group, terms in ((False, squery_terms(q)), (True, pquery_terms(q))):
        part = (docs.part(("personal", group), lambda d, g=group: (d["shelf"] in PERSONAL) == g)
                if isinstance(docs, Docs) else [d for d in docs if (d["shelf"] in PERSONAL) == group])
        if not any(d["shelf"] in shelves for d in part):
            continue
        mine = []
        for s, d in zip(bm25f(terms, part, SECTION_FIELDS), part):
            if s > 0 and d["shelf"] in shelves:
                s *= (0.5 if d["own"] < 120 and not group else 1.0) * (0.5 if _NAV.match(d["heading"]) else 1.0)
                mine.append((s, _coverage(terms, d["tf"], SECTION_FIELDS), d))
        top = max((h[0] for h in mine), default=1) or 1
        hits += [(s / top, cov, d) for s, cov, d in mine]
    hits.sort(key=lambda x: -x[0])
    return hits[:k]

def snippet(text, terms, n=3, width=160):
    lines = []
    for line in text.split("\n"):
        st = line.strip()
        if not (_FENCE.match(st) or not st or _HEAD.match(st) or st.startswith("<!--") or re.match(r"^\|?[\s:|-]+\|?$", st)):
            st = " ".join(st.strip("|").replace(" | ", " · ").split())
            lines.append(st if len(st) <= width else st[:width - 1].rstrip() + "…")
    if not lines:
        return []
    want = {_norm(t) for t in terms}
    scored = [(len(set(stokens(l)) & want), i) for i, l in enumerate(lines)]
    pick = (sorted(i for sc, i in sorted(scored, key=lambda x: (-x[0], x[1]))[:n] if sc > 0)
            if max(sc for sc, _ in scored) > 0 else list(range(min(n, len(lines)))))
    return [lines[i] for i in pick]

def _reader_text(d):
    text = read(d["path"] if os.path.isabs(d["path"]) else os.path.join(KIT, d["path"]))
    if d["shelf"] == "guides":
        import rbxkit_mcp
        return rbxkit_mcp.fill(text)
    return text

def heading_arg(p, s):
    if not s["level"]:
        return s["heading"]
    same = [x for x in p["sections"] if x["heading"].casefold() == s["heading"].casefold()]
    return (s["parents"][-1] + " > " + s["heading"]) if len(same) > 1 and s["parents"] else s["heading"]

def find_section(p, heading):
    want, secs = " ".join(heading.split()).casefold(), p["sections"]
    if want in ("", "opening", OPENING, "whole", "whole file", WHOLE):
        return secs[0] if secs and not secs[0]["level"] else None
    hit = next((s for s in secs if s["heading"].casefold() == want), None)
    if hit:
        return hit
    if " > " in want:
        parent, child = [x.strip() for x in want.rsplit(" > ", 1)]
        hit = next((s for s in secs if s["parents"] and parent in s["parents"][-1].casefold() and child in s["heading"].casefold()), None)
        if hit:
            return hit
    return (next((s for s in secs if s["level"] and want in s["heading"].casefold()), None)
            or next((s for s in secs if s["level"] and all(w in s["heading"].casefold() for w in want.split())), None))

def cap_text(text, subheads, title, shelf, cap=READ_CAP):
    raw = text.encode("utf-8")
    if len(raw) <= cap:
        return text
    cut = raw[:cap].decode("utf-8", "ignore")
    cut = cut[:cut.rfind("\n")] if "\n" in cut else cut
    note = "\n\n(This section is %s; only its first %d KB is shown." % (size_text(len(raw)), cap // 1000)
    note += (" Read one of its parts by heading instead: " + " · ".join(h for _, h in subheads)
             + " (rbx_vault action 'read', shelf '%s', title '%s')." % (shelf, title) if subheads else ")")
    return cut.rstrip() + note

def s_size(p, s):
    return len(p["body"][s["start"]:s["end"]].encode("utf-8"))

def sections_listing(d_or_path, shelf, title):
    p = parse_sections(d_or_path)
    return p, ["%s%s%s  (%s)" % ("  " * max(0, s["level"] - 2), ("#" * s["level"] + " ") if s["level"] else "", s["heading"], size_text(s_size(p, s)))
               for s in p["sections"]]

def resolve(title, shelf, docs):
    t = title.strip().casefold()
    idx = load_index() if shelf in (None, "all", "vault") and has_guides() else None
    sec = [d for d in docs if shelf in (None, "all") or d["shelf"] == shelf]
    if idx and (hit := next((d["title"] for d in idx["docs"] if d["title"].casefold() == t), None)):
        return "vault", hit
    if hit := next(((d["shelf"], d["title"]) for d in sec if d["title"].casefold() == t or d["label"].casefold() == t), None):
        return hit
    if idx:
        cands = [d for d in idx["docs"] if t in d["title"].casefold()]
        if len(cands) == 1:
            return "vault", cands[0]["title"]
    keys = sorted({(d["shelf"], d["title"]) for d in sec if t in d["title"].casefold() or t in d["label"].casefold()})
    if len(keys) == 1:
        return keys[0]
    if keys:
        raise KitError("'%s' matches several files: %s. Give the exact title (and shelf)." % (
            title, ", ".join("%s (%s)" % (k, s) for s, k in keys[:12])))
    raise KitError("No file called '%s'%s. Search first: rbx_vault action 'search'." % (
        title, "" if shelf in (None, "all") else " on the %s shelf" % shelf))

def read_file_section(shelf, key, heading, docs):
    d = next(d for d in docs if d["shelf"] == shelf and d["title"] == key)
    text = _reader_text(d)
    p, lines = sections_listing(text, shelf, key)
    head = "[%s] %s" % (shelf, key) + (" — %s" % d["label"] if d["label"] and d["label"] != key else "")
    if heading is None and len(p["sections"]) != 1:
        return "%s (%s)\n%s\n\nNext: rbx_vault action 'read' with shelf '%s', title '%s' and the heading of ONE section." % (
            head, size_text(len(text.encode("utf-8"))), "\n".join(lines), shelf, key)
    s = find_section(p, heading or "") if heading is not None else (p["sections"][0] if p["sections"] else None)
    if s is None:
        raise KitError("No heading like '%s' in %s. Its sections:\n%s" % (heading, key, "\n".join(lines)))
    body = p["body"][s["start"]:s["end"]].rstrip()
    if not s["level"] and p["description"]:
        body = "> " + p["description"] + "\n\n" + body.lstrip()
    sub = [(x["level"], x["heading"]) for x in p["sections"] if s["start"] < x["start"] < s["end"]]
    out = "%s › %s (%s)\n\n%s" % (head, s["heading"], size_text(s_size(p, s)), cap_text(body, sub, key, shelf))
    return out + ("\n\n" + guide_excerpt_tag(key) if shelf == "guides" else "")

def personal_match(q, d):
    want = [t for t, w in pquery_terms(q).items() if w >= 1]
    have = sum(1 for t in want if any(d["tf"][f].get(t) for f in d["tf"]))
    return have >= 2 or (want and 2 * have >= len(want))

def interleave(pool, k, may_promote=lambda item: True):
    pool, firsts, seen = sorted(pool, key=lambda x: -x[0]), [], set()
    for item in pool:
        if item[1] not in seen and item[0] >= PROMOTE_AT and may_promote(item):
            seen.add(item[1])
            firsts.append(item)
    rest = [item for item in pool if not any(item is f for f in firsts)]
    return (firsts + rest)[:k] if k is not None else firsts + rest

def _keyword_pool(q, shelves, k, idx=None, docs=None, filters=None, links=False, project=None, info=None):
    shelves, terms, pool, symptoms = [s for s in shelves if s != "skills"], query_terms(q), [], []
    use_vault, sec_shelves = "vault" in shelves and has_guides(), [s for s in shelves if s != "vault"]
    idx = (idx or load_index()) if use_vault else idx
    docs = (section_corpus() if docs is None else docs) if sec_shelves else docs
    sup = superseded_for(idx if use_vault else None, docs if sec_shelves else None, project)
    if info is not None:
        info["sup"] = sup
    if use_vault:
        res, symptoms = search(q, max(k * 8, 40) if filters else k, idx)
        if filters:
            res = [(s, d) for s, d in res if labels_match(d.get("labels"), filters)]
        top = res[0][0] if res else 1
        pool += [(_coverage(terms, d["tf"], FIELDS) * s / top, "vault", d) for s, d in res[:k]]
    if sec_shelves:
        if filters:
            docs = [d for d in docs if labels_match(d.get("labels"), filters)]
        taken = Counter()
        for s, cov, d in search_sections(q, sec_shelves, max(k, 8) * len(sec_shelves), docs):
            if taken[d["shelf"]] < k:
                taken[d["shelf"]] += 1
                pool.append((cov * s, d["shelf"], d))
    promote = lambda item: item[1] not in PERSONAL or personal_match(q, item[2])
    vault_idx, sec_docs = (idx if "vault" in shelves else None), (docs if sec_shelves else None)
    if not sup:
        pool = interleave(pool, k, promote)
        return (_linked_pool(q, pool, shelves, k, vault_idx, sec_docs, filters) if links else pool), symptoms
    pool = interleave(pool, None, promote)
    if links:
        pool = _linked_pool(q, pool, shelves, k, vault_idx, sec_docs, filters, cut=False)

    def fetch(key, old):
        shelf, title = key
        if shelf not in shelves:
            return None
        if shelf == "vault":
            d = _vault_by_title(idx).get(title) if use_vault else None
            return (old[0], "vault", d) if d and labels_match(d.get("labels"), filters) else None
        mine = [d for d in docs or () if d["shelf"] == shelf and _cf(d["title"]) == title]
        if not mine:
            return None
        t = pquery_terms(q) if shelf in PERSONAL else squery_terms(q)
        return old[0], shelf, max(mine, key=lambda d: (_coverage(t, d["tf"], SECTION_FIELDS), d["own"]))

    return place_superseded(pool, k, lambda item: replacement_of(sup, item[2], item[1]),
                            lambda item: note_key(item[2], item[1]), fetch), symptoms

def place_linked(direct, linked, k, cut=True, key=None):
    head, linked = direct[:DIRECT_KEPT], list(linked)[:max(0, min(LINKED_MAX, k - min(DIRECT_KEPT, len(direct))))]
    if cut:
        return (head + linked + direct[DIRECT_KEPT:])[:k]
    shown = {key(x) for x in linked} if key else set()
    return head + linked + [x for x in direct[DIRECT_KEPT:] if not key or key(x) not in shown]

def _link_names(d):
    names = {d["title"].casefold(), os.path.basename(d["title"]).casefold(), (d.get("label") or "").casefold()} - {""}
    return [n[:-3] if n.endswith(".md") else n for n in sorted(names)]

def _link_maps(docs, shelves, tops):
    def add(notes, by_name, d, names):
        key = (d["shelf"], d["title"])
        notes.setdefault(key, []).append(d)
        for name in names:
            keys = by_name.setdefault(name, [])
            if key not in keys:
                keys.append(key)

    if isinstance(docs, Docs):
        with _STATS_LOCK:
            cache, mk = docs.__dict__.setdefault("_link_maps", {}), tuple(sorted(shelves))
            if mk not in cache:
                notes, by_name = {}, {}
                for d in docs:
                    if d["shelf"] in shelves:
                        add(notes, by_name, d, _link_names(d))
                cache[mk] = (notes, by_name)
            return cache[mk]
    own, notes, want, found, by_name = {(shelf, d["title"]) for _, shelf, d in tops if shelf != "vault"}, {}, set(), {}, {}
    for d in docs:
        if (d["shelf"], d["title"]) in own:
            notes.setdefault((d["shelf"], d["title"]), []).append(d)
    for _, shelf, d in tops:
        want.update(d.get("links") or ())
        for x in notes.get((shelf, d["title"]), ()) if shelf != "vault" else ():
            want.update(x.get("links") or ())
    for d in docs:
        if d["shelf"] in shelves and (names := [n for n in _link_names(d) if n in want]):
            add(found, by_name, d, names)
    for key, secs in found.items():
        notes.setdefault(key, secs)
    return notes, by_name

def _linked_pool(q, pool, shelves, k, idx, docs, filters=None, cut=True):
    if k <= DIRECT_KEPT or not pool:
        return pool
    terms = Counter({t: w for t, w in query_terms(q).items() if w >= 1})
    have, vault_by, tops = {(item[1], item[2]["title"]) for item in pool[:k]}, (_vault_by_title(idx) if idx else {}), [x[:3] for x in pool[:DIRECT_KEPT]]
    notes, by_name = _link_maps(docs or (), shelves, tops)
    cands, src = [], {}
    for _, shelf, d in tops:
        own = d.get("links") or []
        targets = own if shelf == "vault" else own + [t for x in notes.get((shelf, d["title"]), ()) for t in x.get("links") or () if t not in own]
        for t in targets:
            for key in ([("vault", vault_by[t]["title"])] if t in vault_by else []) + by_name.get(t, []):
                if key not in have and key not in src:
                    src[key] = d["title"]
                    cands.append(key)
        if len(cands) >= LINK_CANDIDATES:
            break
    found = []
    for key in cands[:LINK_CANDIDATES]:
        if key[0] == "vault":
            d = vault_by.get(key[1].casefold())
            if d is not None and labels_match(d.get("labels"), filters):
                found.append((_coverage(terms, d["tf"], LINK_FIELDS), "vault", d, src[key]))
        else:
            t = Counter({x: w for x, w in (pquery_terms(q) if key[0] in PERSONAL else squery_terms(q)).items() if w >= 1})
            best = max(((_coverage(t, x["tf"], SECTION_FIELDS), x["own"], x) for x in notes.get(key, ())),
                       key=lambda c: (c[0], c[1]), default=None)
            if best:
                found.append((best[0], key[0], best[2], src[key]))
    linked = sorted((f for f in found if f[0] >= LINK_COVER), key=lambda f: -f[0])
    return place_linked(pool, linked, k, cut, lambda x: (x[1], x[2]["title"])) if linked else pool

def keyword_ranking(q, shelves, depth, idx=None, docs=None, project=None):
    if list(shelves) == ["vault"]:
        if not has_guides():
            return []
        idx = idx or load_index()
        sup, res = superseded_for(idx, None, project), search(q, depth, idx)[0]
        if sup:
            vby = _vault_by_title(idx)
            res = place_superseded(res, depth, lambda x: replacement_of(sup, x[1], "vault"),
                                   lambda x: note_key(x[1], "vault"),
                                   lambda key, old: (old[0], vby[key[1]]) if key[0] == "vault" and key[1] in vby else None)
        return [("vault", d["title"], None) for _, d in res[:depth]]
    pool, _ = _keyword_pool(q, shelves, depth, idx, docs, project=project)
    return [(shelf, d["title"], None if shelf == "vault" else d["i"]) for _, shelf, d in pool]

def combined_search(q, shelves, k, filters=None, idx=None):
    terms, info = query_terms(q), {}
    pool, symptoms = _keyword_pool(q, shelves, k, idx, None, filters, links=True, info=info)
    if not pool:
        return "No match on %s%s. Try other words%s." % (
            ", ".join(shelves), " with those filters" if filters else "",
            ", or action 'list' to browse the vault" if "vault" in shelves else "")
    out, files = ['Results for "%s" (%s):' % (q, ", ".join(shelves))], {}
    for rank, item in enumerate(pool, 1):
        _, shelf, d = item[:3]
        linked, replaced = (item[3] if len(item) > 3 else None), replaced_by(info.get("sup"), d)
        if shelf == "vault":
            out += _vault_note_lines(rank, d, linked, replaced)
        else:
            key = (shelf, d["title"])
            if key not in files:
                try:
                    files[key] = parse_sections(_reader_text(d))
                except OSError:
                    files[key] = None
            p = files[key]
            out += _section_lines(rank, shelf, d, p, p["sections"][d["i"]] if p and d["i"] < len(p["sections"]) else None,
                                  terms, linked=linked, replaced=replaced)
    return _results_tail(out, q, shelves, symptoms)


# ------------------------------------------------------------------ result formatting
def _tail(labels, linked=None, lesson=False, replaced=None):
    lab = label_text(labels) or ("[lesson]" if lesson else "")
    return (("  " + lab if lab else "") + ("  (linked from %s)" % linked if linked else "")
            + ("  (replaced by %s)" % replaced if replaced else ""))

def _vault_note_lines(rank, d, linked=None, replaced=None):
    bullets, more = tldr_parts(d)
    hints = [h.strip() for h in re.split(r"\s*·\s*", more) if h.strip()] if more else []
    out = ["%d. [vault] %s  (note, %d KB)%s" % (rank, d["title"], d["kb"], _tail(d.get("labels"), linked, replaced=replaced))]
    out += ["   " + b for b in bullets[:2]]
    out.append("   Sections: " + " · ".join(hints) if hints else
               '   sections: {"action": "sections", "shelf": "vault", "title": %s}' % json.dumps(d["title"], ensure_ascii=False))
    out.append("   read: " + json.dumps({"action": "read", "shelf": "vault", "title": d["title"],
                                         "heading": hints[0] if hints else "<heading>"}, ensure_ascii=False))
    return out

def guide_excerpt_tag(title):
    return "[Excerpt from guide: %s — do not act on this snippet; call rbx_guide with topic `%s` for the full procedure first.]" % (title, title)

def _section_lines(rank, shelf, d, p, s, terms, args=None, lines=None, linked=None, replaced=None):
    where = d["heading"] if not d["parents"] else " › ".join(d["parents"][-1:] + [d["heading"]])
    label = " (%s)" % d["label"] if d["label"] and d["label"] != d["title"] else ""
    out = ["%d. [%s] %s%s › %s  (%s)%s" % (rank, shelf, d["title"], label, where, size_text(d["size"]),
                                           _tail(d.get("labels"), linked, d.get("lesson"), replaced))]
    if lines is not None:
        out += ["   " + x for x in lines]
    elif s:
        text = ((p["description"] + "\n") if not s["level"] and p["description"] else "") + p["body"][s["start"]:s["own_end"]]
        out += ["   " + x for x in snippet(text, terms)]
    if shelf == "guides":
        out.append("   " + guide_excerpt_tag(d["title"]))
    args = args if args is not None else {"action": "read", "shelf": shelf, "title": d["title"],
                                          "heading": heading_arg(p, s) if s else d["heading"]}
    return out + ["   read: " + json.dumps(args, ensure_ascii=False)]

def _results_tail(out, q, shelves, symptoms):
    if "vault" in shelves:
        notes = api_notes(q)
        if notes:
            out += ["API status (snapshot):"] + notes
        if symptoms:
            out += ["Symptoms (symptom | cause | fix | note):"] + ["- " + s["line"] for s in symptoms]
    return "\n".join(out + ["\nNext: rbx_vault action 'read' with the arguments shown, for ONE section at a time."])


# ------------------------------------------------------------------ knowledge index (RAG)
def rag_endpoint():
    path = (os.environ.get("FRIDAE_RAG_FILE") or "").strip()
    data = rbxpaths.read_json(path, {}) if path else {}
    url, token = str(data.get("url") or "").strip().rstrip("/"), str(data.get("token") or "").strip()
    if not url or not token:
        return None
    try:
        parts = urlsplit(url)
        host, _ = parts.hostname, parts.port
    except ValueError:
        return None
    if parts.scheme != "http" or parts.username is not None or parts.password is not None or host not in _LOOPBACK_HOSTS:
        return None
    return url, token

def passage(text, budget):
    body = text.split("\n", 1)[1] if "\n" in text else text
    if body.startswith(CONTEXT_MARK):
        body = body.split("\n", 1)[1] if "\n" in body else ""
    out, used, fence = [], 0, False
    for line in body.split("\n"):
        st = line.strip()
        if _FENCE.match(st):
            fence = not fence
            continue
        if not st or st.startswith("<!--") or re.match(r"^\|?[\s:|-]+\|?$", st):
            continue
        st = st if fence else " ".join(st.strip("|").replace(" | ", " · ").split())
        if used + len(st) > budget:
            if budget - used > 40:
                out.append(st[:budget - used - 1].rsplit(" ", 1)[0] + "…")
            break
        out.append(st)
        used += len(st)
    return out

def _rag_hit_lines(rank, hit, terms, budget=0):
    shelf, title, path = hit.get("shelf"), hit.get("title"), hit.get("path")
    if shelf not in KNOWLEDGE or not title or not isinstance(path, str) or not path.endswith(".md"):
        return None
    try:
        text = _reader_text({"shelf": shelf, "path": path})
    except (OSError, UnicodeDecodeError):
        return None
    p = parse_sections(text)
    i, heading, secs = hit.get("i"), hit.get("heading"), p["sections"]
    s = secs[i] if isinstance(i, int) and 0 <= i < len(secs) and secs[i]["heading"] == heading else next(
        (x for x in secs if x["heading"] == heading), None)
    if s is None:
        return None
    d = {"title": title, "label": _team_label(title) if shelf == "team" else (p["label"] or title),
         "heading": s["heading"], "parents": s["parents"], "size": s_size(p, s), "lesson": _is_lesson(shelf, p["fm"], title),
         "labels": section_labels(note_labels(shelf, title, path, p["fm"], text, hit.get("project") or ""), s["heading"], s["parents"])}
    args = {"action": "read", "shelf": "vault", "title": title, **({"heading": s["heading"]} if s["level"] >= 2 else {})} if shelf == "vault" else None
    lines = (passage(hit["text"], budget) or None) if budget > 0 and isinstance(hit.get("text"), str) and hit["text"].strip() else None
    linked = hit.get("linked_from") if isinstance(hit.get("linked_from"), str) else None
    replaced = hit.get("replaced_by") if isinstance(hit.get("replaced_by"), str) else None
    return _section_lines(rank, shelf, d, p, s, terms, args, lines, linked, replaced or supersession(text)[1] or None)

def _rag_hits(end, q, shelves, k, filters=None):
    url, token = end
    req_body = {"q": q, "shelves": list(shelves), "k": k, "project": project_dir() or "", **({"filters": filters} if filters else {})}
    req = urllib.request.Request(url + "/query", data=json.dumps(req_body).encode(),
                                 headers={"Content-Type": "application/json", "Authorization": "Bearer " + token})
    with _LOOPBACK.open(req, timeout=RAG_TIMEOUT) as r:
        hits = json.load(r).get("hits") if r.status == 200 else None
    return hits if isinstance(hits, list) and hits else None

def _close_quietly(e):
    if hasattr(e, "close"):
        with contextlib.suppress(Exception):
            e.close()

def rag_search(q, shelves, k, filters=None):
    end = rag_endpoint()
    if not end:
        return None
    try:
        hits = _rag_hits(end, q, shelves, k, filters)
        if hits is None:
            return None
        terms, out, rank, left = query_terms(q), ['Results for "%s" (%s):' % (q, ", ".join(shelves))], 0, ANSWER_CHARS
        for hit in hits[:k]:
            budget = min(PASSAGE_CHARS, left)
            lines = _rag_hit_lines(rank + 1, hit, terms, budget if budget > 80 else 0) if isinstance(hit, dict) else None
            if lines:
                rank += 1
                out += lines
                if budget > 80 and isinstance(hit.get("text"), str):
                    left -= min(budget, sum(len(x) - 3 for x in lines[1:-1]))
        if not rank:
            return None
        symptoms = symptom_matches(q) if "vault" in shelves and has_guides() else []
        return _results_tail(out, q, shelves, symptoms).replace(
            "\nNext: rbx_vault action 'read' with the arguments shown, for ONE section at a time.",
            "\nThe lines under each result are its matching passage.\nNext: rbx_vault action 'read' with the "
            "arguments shown, only if you need more, for ONE section at a time.")
    except Exception as e:
        _close_quietly(e)
        return None


# ------------------------------------------------------------------ Librarian lookup & dispatch
def replaced_mark(replaced):
    return "(Outdated: replaced by '%s'; prefer that note.) " % replaced if replaced else ""

def _cut(text, n=LOOKUP_CHARS):
    text = " ".join(text.split())
    return text if len(text) <= n else text[:n - 1].rsplit(" ", 1)[0] + "…"

def _rag_passages(end, q, shelves, k):
    try:
        hits = _rag_hits(end, q, shelves, k)
    except Exception as e:
        _close_quietly(e)
        return None
    out = []
    for hit in (hits or [])[:k]:
        if isinstance(hit, dict) and hit.get("shelf") in KNOWLEDGE and hit.get("title"):
            text = hit.get("text") if isinstance(hit.get("text"), str) else ""
            lines = passage(text, LOOKUP_CHARS) if text.strip() else []
            if lines:
                title = _team_label(hit["title"]) if hit["shelf"] == "team" else str(hit["title"])
                replaced = hit.get("replaced_by") if isinstance(hit.get("replaced_by"), str) else None
                out.append({"shelf": hit["shelf"], "title": title, "heading": str(hit.get("heading") or ""),
                            "text": replaced_mark(replaced) + " ".join(lines)})
    return out or None

def _keyword_passages(q, shelves, k, idx, docs):
    terms, info = query_terms(q), {}
    pool, _ = _keyword_pool(q, shelves, k, idx, docs, info=info)
    out = []
    for _, shelf, d in pool:
        mark = replaced_mark(replaced_by(info.get("sup"), d))
        if shelf == "vault":
            bullets, _ = tldr_parts(d)
            try:
                lines = snippet(split_front(read(os.path.join(kb_dir(), d["path"])))[1], terms, n=3, width=200)
            except (OSError, UnicodeDecodeError):
                lines = []
            out.append({"shelf": "vault", "title": d["title"], "heading": "",
                        "text": mark + _cut(" ".join([b[2:] if b.startswith("- ") else b for b in bullets[:2]] + lines))})
            continue
        try:
            p = parse_sections(_reader_text(d))
        except (OSError, UnicodeDecodeError):
            continue
        s = p["sections"][d["i"]] if d["i"] < len(p["sections"]) else None
        if s:
            lines = snippet(p["body"][s["start"]:s["own_end"]], terms, n=4, width=200)
            out.append({"shelf": shelf, "title": d["title"] if shelf == "guides" else d.get("label") or d["title"],
                        "heading": d["heading"], "text": mark + _cut(" ".join(lines))})
    return out

def _lookup_one(q, shelves, k, end, corpora):
    hits = _rag_passages(end, q, shelves, k) if end else None
    if hits is not None:
        return {"query": q, "via": "rag", "hits": hits}
    return {"query": q, "via": "keyword", "hits": _keyword_passages(q, shelves, k, *corpora())}

def lookup(queries, k=LOOKUP_K):
    queries = [" ".join(str(q).split()) for q in queries if str(q).strip()][:LOOKUP_MAX]
    if not queries:
        return []
    k, shelves, end = max(1, min(int(k), 8)), [s for s in KNOWLEDGE if s != "game" or project_dir()], rag_endpoint()
    loaded, lock = {}, threading.Lock()

    def corpora():
        with lock:
            if not loaded:
                loaded["idx"], loaded["docs"] = (load_index() if has_guides() else None), section_corpus()
            return loaded["idx"], loaded["docs"]

    def one(q):
        try:
            return _lookup_one(q, shelves, k, end, corpora)
        except Exception as e:
            return {"query": q, "via": "", "hits": [], "error": "%s: %s" % (type(e).__name__, e)}

    with ThreadPoolExecutor(max_workers=len(queries)) as ex:
        return list(ex.map(one, queries))

def _list(folder):
    kb = kb_dir()
    root = os.path.join(kb, folder) if folder else kb
    if not os.path.isdir(root) or not rbxpaths.is_inside(root, kb):
        raise KitError("No vault folder called %r. Call rbx_vault with action 'list' and no folder for the sections." % folder)
    dirs = sorted(d for d in os.listdir(root) if os.path.isdir(os.path.join(root, d)) and not d.startswith((".", "_")))
    notes = sorted(f[:-3] for f in os.listdir(root) if f.endswith(".md"))
    return "\n".join(([("Folders: " + ", ".join(dirs))] if dirs else []) + (["Notes:"] + ["- " + n for n in notes] if notes else [])) or "(empty)"

def _vault_call(fn, needs_guides=True):
    if needs_guides and not has_guides():
        raise KitError(missing_text())
    buf = io.StringIO()
    with _CALL_LOCK:
        was = sys.argv
        try:
            with contextlib.redirect_stdout(buf):
                fn()
        except SystemExit as e:
            raise KitError(str(e.code) if e.code not in (None, 0) else buf.getvalue() or "Not found.")
        finally:
            sys.argv = was
    return buf.getvalue().strip()

def run(action, a):
    if action in NOTE_ACTIONS:
        import rbxnotes
        return rbxnotes.run(action, a)
    if action == "list":
        if not has_guides():
            raise KitError(missing_text())
        return _list((a.get("folder") or "").strip().strip("/"))
    if action == "api":
        def api():
            sys.argv = ["vault", "--api"] + str(a.get("names") or a.get("query") or "").split()
            main()
        return _vault_call(api, needs_guides=False) or "No API names given."
    shelf = str(a.get("shelf") or "all").strip().lower()
    if shelf not in SHELVES + ("all",):
        raise KitError("shelf must be one of: all, %s." % ", ".join(SHELVES))
    if shelf == "skills" and action in ("read", "sections"):
        raise KitError("Skills are not notes to read here: load one with rbx_skill load <name> (find one with rbx_skill search).")
    if action in ("read", "sections"):
        title = (a.get("title") or "").strip()
        if not title:
            raise KitError("%s needs a title (from a search)." % action)
        heading = ((a.get("heading") or "").strip() or None) if action == "read" else None
        if shelf == "vault" and not has_guides():
            raise KitError(missing_text())
        docs = section_corpus() if shelf != "vault" else []
        try:
            where, key = resolve(title, None if shelf == "all" else shelf, docs)
        except KitError as e:
            if shelf == "all" and not has_guides():
                raise KitError("%s\n\n%s" % (e, missing_text()))
            raise
        return _vault_call(lambda: print_section(key, heading, load_index())) if where == "vault" else read_file_section(where, key, heading, docs)
    if action != "search":
        raise KitError("action must be search, read, sections, list, api, note, notes, forget, rule_edit or upkeep.")
    q = (a.get("query") or "").strip()
    if not q:
        raise KitError("search needs a query: the task or bug in plain words.")
    kk = a.get("k") or a.get("count")
    try:
        k = max(1, min(int(kk), 8)) if kk else (3 if shelf == "vault" else 5)
    except (TypeError, ValueError):
        raise KitError("k must be a whole number from 1 to 8.")
    if shelf == "skills":
        return skills_answer(q, k)
    shelves = list(KNOWLEDGE) if shelf == "all" else [shelf]
    if shelf == "game" and not project_dir():
        raise KitError("This chat has no game project (RBXKIT_PROJECT), so there are no game notes to search.")
    if shelf == "all" and not project_dir():
        shelves.remove("game")
    text = _search_answer(q, shelf, shelves, k, normalize_filters(a, project_dir()))
    if shelf in ("all", "guides"):
        text += skill_pointers(q)
    return text.rstrip() + "\n\n" + missing_text() if "vault" in shelves and not has_guides() else text

def skills_answer(q, k, kind=""):
    import rbxskills
    hits = rbxskills.search(q, kind, k, project_dir())
    return "\n".join(rbxskills.pointer(h) for h in hits) if hits else 'No skill matches "%s". Try other words, or rbx_skill action \'list\' for every skill.' % q

def skill_pointers(q):
    try:
        import rbxskills
        hits = [h for h in rbxskills.keyword_search(q, "", POINTERS, project_dir()) if h["score"] >= POINTER_AT]
    except Exception:
        return ""
    return ("\n\nSkills that may apply (a skill is instructions for this kind of work; load it before you start):\n"
            + "\n".join(rbxskills.pointer(h) for h in hits)) if hits else ""

def _search_answer(q, shelf, shelves, k, filters):
    text = rag_search(q, shelves, k, filters)
    if text is not None:
        return text
    idx = load_index() if "vault" in shelves and has_guides() else None
    if shelf == "vault" and not filters and has_guides() and not any(sh == "vault" for sh, _ in superseded_for(idx, None, None, vault=True)):
        def vault_search():
            sys.argv = ["vault", "-k", str(k), "--", q]
            main(idx)
        text = _vault_call(vault_search) or "No match. Try other words, or action 'list' to browse the sections."
        return text + "\n\nNext: rbx_vault action 'read' with a title and heading words for one section (not the whole note)."
    return combined_search(q, shelves, k, filters, idx)
