"""Token-aware chunking and corpus discovery for the knowledge index."""
import math, os, re, uuid

import rbxvault
from rbxpaths import KIT

LIMIT = 480
SEP = " › "
GIST_WORDS = 30
LABEL_KEYS = ("game", "kind", "source", "date")
SKILL_KEY = "#skill"
_RELATED = re.compile(r"<!-- related:start -->.*?<!-- related:end -->", re.S)
_TLDR_MARKS = re.compile(r"<!-- tldr:(start|end) -->")

def make_token_counter(tokenizer_json=None):
    if tokenizer_json:
        from tokenizers import Tokenizer
        tok = Tokenizer.from_file(tokenizer_json)
        tok.no_truncation()
        tok.no_padding()
        return lambda text: len(tok.encode(text).ids)
    return lambda text: math.ceil(len(text.encode("utf-8")) / 3)


# ------------------------------------------------------------------ the corpus
def _team(project):
    kit = rbxvault.team_files(rbxvault.kit_team_dir())
    if not project:
        return [(t, p, False) for t, p in kit]
    mine = rbxvault.team_files(os.path.join(project, ".fridae", "team", "experts"))
    ids = {t for t, _ in mine}
    return [(t, p, False) for t, p in kit if t not in ids] + [(t, p, True) for t, p in mine]

def real_path(key):
    return key[:-len(SKILL_KEY)] if key.endswith(SKILL_KEY) else key

def _skills(project):
    import rbxskills
    return [(s["id"], os.path.join(s["dir"], "SKILL.md") + SKILL_KEY, s["origin"] == "project")
            for s in rbxskills.library(project or None) if os.path.isfile(os.path.join(s["dir"], "SKILL.md"))]

def corpus_files(project):
    out = [("vault", os.path.basename(p)[:-3], p) for p in rbxvault.note_files()] if os.path.isdir(rbxvault.KB) else []
    out += [("guides", t, p) for t, p in rbxvault.guide_files()]
    out += [("team", t, p) for t, p, _ in _team(project)]
    out += [("yours", t, p) for t, p in rbxvault.yours_files()]
    if project:
        out += [("game", t, p) for t, p in rbxvault.game_files(project)]
    return out + [("skills", t, k) for t, k, _ in _skills(project)]

def project_files(project):
    if not project:
        return set()
    return ({p for _, p, mine in _team(project) if mine} | {p for _, p in rbxvault.game_files(project)}
            | {k for _, k, mine in _skills(project) if mine})


# ------------------------------------------------------------------ chunks
def chunk_id(shelf, path, i, part):
    return str(uuid.uuid5(uuid.NAMESPACE_URL, "%s|%s|%s|%s" % (shelf, path, i, part)))

def _rel(shelf, path):
    if shelf == "vault":
        return rbxvault.rel_to(path, rbxvault.KB)
    if shelf in ("guides", "team"):
        try:
            if os.path.commonpath([os.path.abspath(KIT), os.path.abspath(path)]) == os.path.abspath(KIT):
                return os.path.relpath(path, KIT).replace(os.sep, "/")
        except ValueError:
            pass
    return path

def _hard_split(line, count, budget):
    out, rest = [], line
    while rest:
        if count(rest) <= budget:
            out.append(rest)
            break
        lo, hi = 1, len(rest)
        while lo < hi:
            mid = (lo + hi + 1) // 2
            if count(rest[:mid]) <= budget:
                lo = mid
            else:
                hi = mid - 1
        cut = lo
        space = rest.rfind(" ", int(cut * 0.8), cut)
        if space > 0:
            cut = space + 1
        out.append(rest[:cut])
        rest = rest[cut:]
    return out

def _units(text, count, budget):
    first = True
    for para in re.split(r"\n[ \t]*\n", text):
        if not para.strip():
            continue
        sep, first = ("" if first else "\n\n"), False
        n = count(para)
        if n <= budget:
            yield sep, para, n
            continue
        for line in para.split("\n"):
            if not line.strip():
                continue
            n = count(line)
            if n <= budget:
                yield sep, line, n
                sep = "\n"
            else:
                for piece in _hard_split(line, count, budget):
                    yield sep, piece, count(piece)
                    sep = "\n"
                sep = "\n"

def split_text(text, prefix, count, limit=LIMIT):
    text = text.strip()
    if count(prefix + text) <= limit:
        return [text]
    budget, bodies, cur, cur_n = max(8, limit - count(prefix)), [], "", 0
    for sep, piece, n in _units(text, count, budget):
        if cur and cur_n + n > budget:
            bodies.append(cur)
            cur, cur_n = "", 0
        cur, cur_n = (cur + sep + piece) if cur else piece, cur_n + n
    if cur:
        bodies.append(cur)
    out = []
    for b in bodies:
        if count(prefix + b) <= limit or budget <= 8:
            out.append(b)
        else:
            out += split_text(b, prefix, count, limit - max(4, (count(prefix + b) - limit) + 4))
    return out

def context_line(shelf, title, label, section, labels, gist):
    path = ""
    if section["parents"] or (label and label != title):
        trail = [label or title] + list(section["parents"]) + ([section["heading"]] if section["level"] else [])
        path = " > ".join(t for n, t in enumerate(trail) if not n or t != trail[n - 1])[:200]
    where = "game %s" % labels["game"] if labels.get("game") not in (None, "", "all") else shelf
    tags = ", ".join(x for x in (labels.get("kind"), labels.get("source"), (labels.get("date") or "")[:7]) if x)
    return rbxvault.CONTEXT_MARK + " | ".join(b for b in ([path, where, tags] + ([gist] if gist else [])) if b) + "\n"

def _prefix(shelf, title, label, s, labels, gist, count_tokens, limit):
    for g, t, h in ((gist, title, s["heading"]), (" ".join(gist.split()[:12]), title, s["heading"]),
                    ("", title[:80], s["heading"][:120])):
        prefix = "%s%s%s\n" % (t, SEP, h) + context_line(shelf, t, label[:80], dict(s, heading=h), labels, g)
        if count_tokens(prefix) <= limit // 4:
            return prefix
    return "%s%s%s\n" % (title[:80], SEP, s["heading"][:120])

def chunks_for_file(shelf, title, path, count_tokens, limit=LIMIT, project="", meta=None):
    if shelf == "skills":
        return _skill_chunks(title, real_path(path), count_tokens, limit, project)
    try:
        text = rbxvault.read(path)
    except (OSError, UnicodeDecodeError):
        return []
    if "\x00" in text:
        return []
    p = rbxvault.parse_sections(text)
    if meta is not None:
        meta["links"] = rbxvault.wikilinks(p["body"])
    rel, labels = _rel(shelf, path), rbxvault.note_labels(shelf, title, path, p["fm"], text, project)
    gist = p["description"] or rbxvault.note_gist(p["fm"], _TLDR_MARKS.sub("", _RELATED.sub("", p["body"])), GIST_WORDS)
    label, out = p["label"] or title, []
    for i, s in enumerate(p["sections"]):
        own = p["body"][s["start"]:s["own_end"]]
        if s["level"]:
            own = own.split("\n", 1)[1] if "\n" in own else ""
        if shelf == "vault":
            own = _TLDR_MARKS.sub("", _RELATED.sub("", own))
        if not s["level"] and p["description"]:
            own = p["description"] + "\n\n" + own
        if not own.strip():
            continue
        lab = rbxvault.section_labels(labels, s["heading"], s["parents"])
        prefix = _prefix(shelf, title, label, s, lab, "" if not s["level"] else gist, count_tokens, limit)
        for part, body in enumerate(split_text(own, prefix, count_tokens, limit)):
            out.append({"id": chunk_id(shelf, path, i, part), "shelf": shelf, "title": title, "heading": s["heading"],
                        "path": path, "rel": rel, "i": i, "part": part, "text": prefix + body, "project": project or "",
                        **{k: lab.get(k) or "" for k in LABEL_KEYS}})
    return out

def _skill_chunks(title, path, count_tokens, limit, project=""):
    import rbxskills
    try:
        fm, _ = rbxskills.front(rbxskills._read(path, 16000))
    except (OSError, ValueError):
        return []
    text = rbxskills.summary(rbxskills.meta(fm, os.path.dirname(path), "user"))
    while count_tokens(text) > limit and len(text) > 40:
        text = text[:int(len(text) * 0.8)].rstrip()
    return [{"id": chunk_id("skills", path, 0, 0), "shelf": "skills", "title": title, "heading": "", "path": path,
             "rel": path, "i": 0, "part": 0, "text": text, "project": project or "", **{k: "" for k in LABEL_KEYS}}]
