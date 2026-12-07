"""Vault upkeep: near-duplicates, possible contradictions, stale notes, and broken [[links]]. No model is called."""
import contextlib, json, math, os, re, sys, time
from collections import Counter, defaultdict

import rbxnotes, rbxvault

DUP_JACCARD, DUP_MIN_WORDS, SENT_JACCARD, SENT_SHARED = 0.8, 3, 0.6, 2
TOPIC_RARE, TOPIC_SHARED, TOPIC_JACCARD, STALE_DAYS = 10, 3, 0.25, 180
SHOW_CONFLICTS, SHOW_PAIRS, REPORT_MAX, BUCKET_CAP, LINE_MAX = 3, 2, 200, 300, 200
_WORD = re.compile(r"[A-Za-z][A-Za-z0-9_]*(?:'[A-Za-z]+)?|\d+(?:[.,]\d+)*")
_API = re.compile(r"^(?:[A-Z][a-z0-9]+(?:[A-Z][A-Za-z0-9]*)+|[a-z]+[A-Z][A-Za-z0-9]*)$")
_DOTTED = re.compile(r"\b[A-Z][A-Za-z0-9]*[.:][A-Za-z][A-Za-z0-9]*\b")
_DATES = re.compile(r"\b\d{4}-\d{1,2}(?:-\d{1,2})?\b|\b\d{1,2}:\d{2}\b")
_NEGATORS = {"not", "no", "never", "cannot", "none", "nobody", "nothing", "nor", "neither", "false", "disabled",
             "dont", "doesnt", "didnt", "isnt", "arent", "wasnt", "werent", "cant", "wont", "shouldnt", "mustnt",
             "wouldnt", "couldnt", "hasnt", "havent"}
_POSITIVE = {"yes", "always", "true", "enabled"}
_FENCE, _SPLIT = re.compile(r"^[ \t]{0,3}(```+|~~~+)"), re.compile(r"(?<=[.!?;])\s+")
_STEMS, _CACHE = {}, {}

# ------------------------------------------------------------------ reading notes
class Note:
    __slots__ = ("title", "path", "scope", "root", "date", "words", "sents", "links", "supersedes", "superseded_by", "body")
    def __repr__(self): return "Note(%r, %s)" % (self.title, self.scope)

def _content(word):
    if (hit := _STEMS.get(word)) is None:
        low = word.lower()
        hit = "" if low in rbxvault.STOP or len(low) < 2 else rbxvault.stem(low)
        if len(_STEMS) > 500000: _STEMS.clear()
        _STEMS[word] = hit
    return hit or None

def facts(sentence):
    """(frame words, numbers, yes/no as 0 or 1, API names) of one sentence."""
    s = _DATES.sub(" ", sentence.replace("’", "'"))
    apis, frame, nums, neg = {m.group(0) for m in _DOTTED.finditer(s)}, set(), set(), 0
    for w in _WORD.findall(_DOTTED.sub(" ", s)):
        if w[0].isdigit(): nums.add(w.replace(",", ""))
        elif w.lower() in _NEGATORS or w.lower().endswith("n't"): neg += 1
        elif w.lower() in _POSITIVE: pass
        elif _API.match(w): apis.add(w)
        elif c := _content(w): frame.add(c)
    return frozenset(frame), frozenset(nums), neg % 2, frozenset(apis)

def words(text):
    """Comparable words: stemmed content words, numbers and API names."""
    out = set()
    for w in _WORD.findall(_DATES.sub(" ", text.replace("’", "'"))):
        if w[0].isdigit(): out.add(w.replace(",", ""))
        elif _API.match(w): out.add(w.lower())
        elif (c := _content(w)) and w.lower() not in _NEGATORS: out.add(c)
    return frozenset(out)

def sentences(body):
    """Sentences of a note's body, skipping headings, fenced code, and tables."""
    out, fence = [], False
    for line in body.splitlines():
        st = line.strip()
        if _FENCE.match(st):
            fence = not fence
            continue
        if not fence and st and not st.startswith(("#", "|", "<!--", "---")):
            st = re.sub(r"^(?:[-*+]|\d+[.)])\s+", "", re.sub(r"^(?:>\s*)+", "", st))
            out += [x.strip() for x in _SPLIT.split(rbxvault._plain(st)) if len(x.strip()) > 2]
    return out

def make_note(title, body, scope="all", root="", path=None, fm=None, date=""):
    n = Note()
    n.title, n.path, n.scope, n.root, n.body, n.date = title, path, scope, root, body, date
    n.words, n.sents, n.links = words(title + "\n" + body), [(s, facts(s)) for s in sentences(body)], rbxvault.wikilinks(body)
    n.supersedes, n.superseded_by = [], ""
    return n

def read_note(title, path, scope, root):
    """Read and cache a Note by file stat, or None on read failure."""
    try: st = os.stat(path)
    except OSError: return None
    key, sig = (path, scope, root), (st.st_mtime_ns, st.st_size)
    if (hit := _CACHE.get(key)) and hit[0] == sig and hit[1].title == title: return hit[1]
    try: text = rbxvault.read(path)
    except (OSError, UnicodeDecodeError): return None
    fm, body = rbxvault.split_front(text)
    body = re.sub(r"\A\s*#[ \t]+[^\n]*\n?", "", body, count=1)
    n = make_note(title, body, scope, root, path, fm, rbxvault.note_labels("game" if scope == "game" else "yours", title, path, fm)["date"])
    n.supersedes, n.superseded_by = rbxvault.supersession(text)
    if len(_CACHE) > 50000: _CACHE.clear()
    _CACHE[key] = (sig, n)
    return n

def load_notes(roots):
    """Load every note in [(scope, folder)], excluding the legacy lessons file."""
    lessons = rbxnotes.LESSONS_NAME[:-3].casefold()
    return [n for scope, root in roots for title, path in rbxnotes.note_files(root)
            if title.casefold() != lessons and (n := read_note(title, path, scope, root)) is not None]

def filing_roots(scope, project=None):
    """Folders a note filed in `scope` is checked against."""
    return [(scope, rbxnotes.folder(scope, project))] + ([("all", rbxnotes.folder("all", project))] if scope == "game" else [])

# ------------------------------------------------------------------ comparing two notes
def jaccard(a, b):
    return (inter := len(a & b)) / (len(a) + len(b) - inter) if a and b else 0.0

def conflict(fa, fb):
    """Why two sentences' facts may contradict each other, or None."""
    wa, na, pa, aa = fa
    wb, nb, pb, ab = fb
    shared = len(wa & wb)
    if shared < SENT_SHARED or shared < SENT_JACCARD * (len(wa) + len(wb) - shared): return None
    if na and nb and na != nb: return "numbers"
    if pa != pb: return "yes/no"
    return "API names" if aa and ab and aa != ab else None

def conflicting_pairs(a, b, limit=SHOW_PAIRS):
    """[(sentence of a, sentence of b, why)] up to limit."""
    out = []
    for sa, fa in a.sents:
        for sb, fb in b.sents:
            if why := conflict(fa, fb):
                out.append((sa, sb, why))
                if len(out) >= limit: return out
    return out

def is_duplicate(a, b, by_title=True):
    """Jaccard similarity (1.0 for matching title) if near-duplicates, else None."""
    if by_title and a.title.casefold() == b.title.casefold(): return 1.0
    wa, wb = (a.words, b.words) if by_title else (words(a.body), words(b.body))
    if min(len(wa), len(wb)) < DUP_MIN_WORDS: return None
    j = jaccard(wa, wb)
    return None if j < DUP_JACCARD or conflicting_pairs(a, b, 1) else j

def near_copy(a, b): return is_duplicate(a, b, by_title=False) is not None

def _related(a, b):
    at, bt = a.title.casefold(), b.title.casefold()
    return (bt in {t.casefold() for t in a.supersedes} or at in {t.casefold() for t in b.supersedes}
            or a.superseded_by.casefold() == bt or b.superseded_by.casefold() == at)

# ------------------------------------------------------------------ when a note is filed
def _candidates(scope, project, skip=(), exclude=None):
    skip, ex = {t.casefold() for t in skip}, (os.path.normcase(os.path.abspath(exclude)) if exclude else None)
    return [n for n in load_notes(filing_roots(scope, project))
            if n.title.casefold() not in skip and not (ex and os.path.normcase(os.path.abspath(n.path)) == ex)]

def _replaced_here(scope, project):
    if scope != "game" or not project: return set()
    return {" ".join(old.split()).casefold() for old, v in rbxnotes.sidecar_read(rbxnotes.game_notes(project)).items() if v.get("shelf") == "yours"}

def _current(n, replaced): return not n.superseded_by and not (n.scope == "all" and n.title.casefold() in replaced)

def find_duplicate(text, title, scope, project=None, skip=(), exclude=None, titled=True):
    """(existing note, similarity, by_title, near_copy) or None."""
    new, best, replaced = make_note(title, (text or "").strip(), scope), None, _replaced_here(scope, project)
    for n in _candidates(scope, project, skip, exclude):
        if _current(n, replaced) and (j := is_duplicate(new, n, titled)) is not None:
            if best is None or j > best[1] or (j == best[1] and n.scope == scope != best[0].scope):
                best = (n, j, titled and n.title.casefold() == new.title.casefold())
    return None if best is None else (best[0], best[1], best[2], best[1] < 1.0 or near_copy(new, best[0]))

def find_conflicts(text, title, scope, project=None, skip=(), exclude=None):
    """[(note, [(new sentence, its sentence, why)])] for current notes a new one may contradict."""
    new, replaced = make_note(title, (text or "").strip(), scope), _replaced_here(scope, project)
    found = [(n, pairs) for n in _candidates(scope, project, skip, exclude)
             if _current(n, replaced) and not _related(new, n) and (pairs := conflicting_pairs(new, n))]
    return sorted(found, key=lambda x: (-len(x[1]), -jaccard(new.words, x[0].words)))[:SHOW_CONFLICTS]

def _where(n, scope=None): return "this game" if n.scope == "game" else "everything"
def _line(s): return s if len(s) <= LINE_MAX else s[:LINE_MAX - 1].rstrip() + "…"
def _first_lines(n, count=3): return ["  " + _line(s) for s, _ in n.sents[:count]] or ["  (no text)"]

def duplicate_text(dup, scope, title=""):
    """Refusal text when a note duplicates an existing one."""
    n, j, same, copy = dup
    how = "the same title" if same else "%d%% the same words" % round(100 * j)
    renamed = " under a new title" if (title or "").casefold() == n.title.casefold() else ""
    advice = ("If your note replaces it, file again%s with supersedes: '%s' (the old note is kept, marked replaced). "
              "To keep both, file again with force: true." % (renamed, n.title))
    if same and copy:
        advice += (" If yours is only a corrected copy of it, file again with %sreplace: true and title '%s': this "
                   "overwrites the existing note, no copy is kept." % ("" if n.scope == scope else "scope '%s', " % n.scope, n.title))
    return "\n".join(["Not saved: nothing was filed, a note like this exists already (%s)." % how,
                      "Existing note '%s' (%s, %s):" % (n.title, _where(n), n.date or "no date")] + _first_lines(n) + [advice])

def conflicts_text(found, title):
    """Warning text appended when a filed note may contradict existing notes."""
    out = []
    for n, pairs in found:
        out.append("\n\nPossible contradiction with '%s' (%s, %s):" % (n.title, _where(n), n.date or "no date"))
        out += ["\n  [%s differ]\n  this note: %s\n  '%s': %s" % (why, mine, n.title, theirs) for mine, theirs, why in pairs]
    names = ", ".join("'%s'" % n.title for n, _ in found)
    out.append("\n\nResolve it: if this note replaces %s, file it again with replace: true, title '%s' and supersedes "
               "naming the older note; if the older note is right, file that one again with supersedes: '%s'; if both "
               "hold (different cases), say so and leave them." % (names, title, title))
    return "".join(out)

# ------------------------------------------------------------------ the sweep
def _similar_pairs(sets, t, min_shared=2):
    """(i, j, jaccard) pairs with Jaccard >= t and >= min_shared shared items via prefix filtering."""
    df = Counter(w for s in sets for w in s)
    rank = {w: r for r, (w, _) in enumerate(sorted(df.items(), key=lambda kv: (kv[1], kv[0])))}
    size, index, out = len(rank) + 1, defaultdict(list), []
    for i in sorted(range(len(sets)), key=lambda i: len(sets[i])):
        s, n = sets[i], len(sets[i])
        if n < max(2, min_shared): continue
        toks, seen = sorted(rank[w] for w in s)[:n - math.ceil(t * n - 1e-9) + 2], set()
        for x in range(len(toks)):
            base = toks[x] * size
            for y in range(x + 1, len(toks)):
                bucket = index[base + toks[y]]
                if len(bucket) >= BUCKET_CAP: continue
                for j in bucket:
                    if j not in seen:
                        seen.add(j)
                        sj, m = sets[j], len(sets[j])
                        if m >= t * n and (inter := len(s & sj)) >= min_shared and inter >= t * (n + m - inter):
                            out.append((j, i, inter / (n + m - inter)))
                bucket.append(i)
    return out

def _comparable(a, b): return a.root == b.root or a.scope == "all" or b.scope == "all"

def _days(date):
    try: return time.mktime(time.strptime(date[:10], "%Y-%m-%d")) / 86400
    except (TypeError, ValueError, OverflowError): return None

def _known_targets(notes):
    names = {n.title.casefold() for n in notes} | {rbxnotes.RULES_NAME[:-3].casefold(), rbxnotes.LESSONS_NAME[:-3].casefold(), "game"}
    with contextlib.suppress(Exception):
        if os.path.isdir(rbxvault.KB): names |= {os.path.basename(p)[:-3].casefold() for p in rbxvault.note_files()}
        for t, p in rbxvault.guide_files():
            names |= {t.casefold(), t.rsplit("/", 1)[-1].casefold(), os.path.basename(p)[:-3].casefold()}
        names |= {t.casefold() for t, _ in rbxvault.team_files(rbxvault.kit_team_dir())}
    return names

class _Sets:
    """Union-find over note indexes."""
    def __init__(self): self.up = {}
    def find(self, x):
        self.up.setdefault(x, x)
        while self.up[x] != x:
            self.up[x] = self.up[self.up[x]]
            x = self.up[x]
        return x
    def join(self, a, b): self.up[self.find(a)] = self.find(b)

def analyse(notes, sup, now):
    """Run all upkeep checks over Notes: duplicates, conflicts, linked, stale, broken, alike, old."""
    by_title = defaultdict(list)
    for i, n in enumerate(notes): by_title[n.title.casefold()].append(i)
    old, sets, alike = [bool(n.superseded_by) or n.title.casefold() in sup for n in notes], _Sets(), {}
    for ids in by_title.values():
        for a in ids:
            for b in ids:
                if a < b and _comparable(notes[a], notes[b]):
                    sets.join(a, b)
                    alike[(a, b)] = 1.0
    for a, b, j in _similar_pairs([n.words if len(n.words) >= DUP_MIN_WORDS else frozenset() for n in notes], DUP_JACCARD):
        a, b = min(a, b), max(a, b)
        if _comparable(notes[a], notes[b]) and not conflicting_pairs(notes[a], notes[b], 1):
            sets.join(a, b)
            alike[(a, b)] = max(alike.get((a, b), 0), j)
    groups = defaultdict(list)
    for a, b in alike: groups[sets.find(a)] += [a, b]
    duplicates = sorted([(ids := sorted(set(raw), key=lambda i: notes[i].title.casefold()),
                          max(j for (a, _), j in alike.items() if a in ids)) for raw in groups.values()],
                        key=lambda g: (-len(g[0]), -g[1], notes[g[0][0]].title.casefold()))
    alike_pairs = sorted(alike.items(), key=lambda kv: (-kv[1], kv[0]))

    sents, owner = [], []
    for i, n in enumerate(notes):
        if not old[i]:
            for s, f in n.sents:
                if len(f[0]) >= SENT_SHARED:
                    sents.append((s, f))
                    owner.append(i)
    pairs = defaultdict(list)
    for x, y, _ in _similar_pairs([f[0] for _, f in sents], SENT_JACCARD, SENT_SHARED):
        a, b = owner[x], owner[y]
        if a != b and _comparable(notes[a], notes[b]) and not _related(notes[a], notes[b]) and (why := conflict(sents[x][1], sents[y][1])):
            if a > b: a, b, x, y = b, a, y, x
            if len(pairs[(a, b)]) < SHOW_PAIRS: pairs[(a, b)].append((sents[x][0], sents[y][0], why))
    conflicts = sorted(pairs.items(), key=lambda kv: (-len(kv[1]), notes[kv[0][0]].title.casefold()))
    linked = [(i, t, sup[t]) for i, n in enumerate(notes) if not old[i] for t in n.links
              if sup.get(t) and sup[t].casefold() != n.title.casefold()]

    df = Counter(w for n in notes for w in n.words)
    sig = [sorted((w for w in n.words if df[w] >= 2), key=lambda w: (df[w], w))[:TOPIC_RARE] for n in notes]
    post = defaultdict(list)
    for i, s in enumerate(sig):
        for w in s: post[w].append(i)
    days, cutoff, stale = [_days(n.date) for n in notes], now / 86400 - STALE_DAYS, []
    for i, n in enumerate(notes):
        if old[i] or days[i] is None or days[i] >= cutoff or not sig[i]: continue
        counts, need = Counter(j for w in sig[i] for j in post[w] if j != i), min(TOPIC_SHARED, len(sig[i]))
        if newer := sorted([j for j, c in counts.items() if c >= need and not old[j] and days[j] is not None
                            and days[j] > days[i] and _comparable(n, notes[j]) and jaccard(n.words, notes[j].words) >= TOPIC_JACCARD],
                           key=lambda j: -days[j]):
            stale.append((i, newer[:3], len(newer)))
    stale.sort(key=lambda s: (days[s[0]], notes[s[0]].title.casefold()))
    known = _known_targets(notes)
    return {"duplicates": duplicates, "conflicts": conflicts, "linked": linked, "stale": stale,
            "broken": [(i, t) for i, n in enumerate(notes) for t in n.links if t not in known], "alike": alike_pairs, "old": old}

def _name(n, games):
    return "'%s'" % n.title + ("" if n.scope == "all" or len(games) < 2 else " (game %s)" % games.get(n.root, "?"))

def _shown_link(n, target):
    for m in rbxvault._WIKILINK.finditer(n.body):
        t = " ".join(m.group(1).split())
        t = (t[:-3] if t.casefold().endswith(".md") else t).rsplit("/", 1)[-1]
        if t.casefold() == target: return t
    return target

def report_text(notes, found, now, seconds, games):
    """The sweep's Markdown report."""
    day = time.strftime("%Y-%m-%d", time.localtime(now))
    per = Counter("everything" if n.scope == "all" else "game %s" % games.get(n.root, "?") for n in notes)
    out = ["# Vault upkeep %s" % day, "",
           "Scanned %d notes (%s) in %.1f s. This report only lists what to look at: no note was changed."
           % (len(notes), ", ".join("%s: %d" % kv for kv in sorted(per.items())) or "none", seconds),
           "To act on one: file the note that holds with rbx_vault 'note' and supersedes naming the outdated one "
           "(it stays, ranked below), update a note with replace: true, or move one to the trash with 'forget'.", ""]
    def section(title, rows):
        out.extend(["## %s (%d)" % (title, len(rows)), ""])
        for lines in rows[:REPORT_MAX]: out.extend(lines)
        if not rows: out.append("Nothing found.")
        if len(rows) > REPORT_MAX: out.append("- … and %d more" % (len(rows) - REPORT_MAX))
        out.append("")
    nm = lambda i: _name(notes[i], games)
    section("Near-duplicates", [["- %s: %s" % ("same title" if j >= 1.0 else "%d%% the same words" % round(100 * j),
                                               ", ".join(nm(i) for i in ids))] for ids, j in found["duplicates"]])
    section("Possible contradictions", [["- %s and %s" % (nm(a), nm(b))] + [
        l for sa, sb, why in pairs for l in ("  - %s differ:" % why, '    - %s: "%s"' % (notes[a].title, sa), '    - %s: "%s"' % (notes[b].title, sb))]
        for (a, b), pairs in found["conflicts"]])
    section("Superseded notes still linked", [["- %s links to [[%s]], replaced by '%s'" % (nm(i), _shown_link(notes[i], t), new)]
                                              for i, t, new in found["linked"]])
    section("Old notes with newer ones on the same topic", [["- %s (%s): newer %s%s" % (
        nm(i), notes[i].date, ", ".join("%s (%s)" % (nm(j), notes[j].date) for j in newer),
        " and %d more" % (total - len(newer)) if total > len(newer) else "")] for i, newer, total in found["stale"]])
    section("Broken links", [["- %s links to [[%s]]" % (nm(i), _shown_link(notes[i], t))] for i, t in found["broken"]])
    return "\n".join(out).rstrip() + "\n"

def sweep(projects=(), now=None):
    """Scan user and project notes, write the report, and return counts and settleable pairs."""
    start = time.time()
    now = start if now is None else now
    roots, games = [("all", rbxnotes.folder("all", None))], {}
    for p in projects or ():
        if p and os.path.isdir(p):
            root = rbxnotes.folder("game", p)
            roots.append(("game", root))
            games[root] = rbxvault.game_name(p)
    notes = load_notes(roots)
    sup = rbxvault.superseded_map(
        ({"title": n.title, "supersedes": n.supersedes, "superseded_by": n.superseded_by} for n in notes),
        dict(rbxnotes.sidecars(None), **{k: v for p in projects or () if p for k, v in rbxnotes.sidecars(p).items()}))
    found = analyse(notes, sup, now)
    path = os.path.join(rbxnotes.home_notes(), ".upkeep", time.strftime("%Y-%m-%d", time.localtime(now)) + ".md")
    rbxnotes._atomic_write(path, report_text(notes, found, now, time.time() - start, games))
    return {"path": path, "counts": {"near_duplicates": len(found["duplicates"]), "contradictions": len(found["conflicts"]),
                                     "superseded_linked": len(found["linked"]), "stale": len(found["stale"]),
                                     "broken_links": len(found["broken"])},
            "notes": len(notes), "seconds": round(time.time() - start, 2), "pairs": _pairs(notes, found)}

# ------------------------------------------------------------------ findings the user decides (Setup › Skills)
def _pairs(notes, found):
    old, out, tree = found["old"], [], _Sets()
    mine = lambda i, j: notes[i].scope == notes[j].scope == "all" and not old[i] and not old[j] and not _related(notes[i], notes[j])
    side = lambda n: {"title": n.title, "path": n.path, "date": n.date or ""}
    first = lambda n: _line(n.sents[0][0]) if n.sents else ""
    def add(relation, i, j, reason, la, lb):
        if (notes[i].date or "", notes[i].title.casefold()) > (notes[j].date or "", notes[j].title.casefold()):
            i, j, la, lb = j, i, lb, la
        out.append({"relation": relation, "a": side(notes[i]), "b": side(notes[j]), "reason": reason, "lines": {"a": la, "b": lb}})
    for (i, j), alike in found["alike"]:
        if mine(i, j) and tree.find(i) != tree.find(j):
            tree.join(i, j)
            add("duplicate", i, j, "the same title" if alike >= 1.0 else "%d%% the same words" % round(100 * alike), first(notes[i]), first(notes[j]))
    for (i, j), pairs in found["conflicts"]:
        if mine(i, j): add("conflict", i, j, "%s differ" % pairs[0][2], _line(pairs[0][0]), _line(pairs[0][1]))
    return out

def decisions_from(res):
    """Build note decision records for the user's own notes from a sweep result."""
    home = {os.path.normcase(os.path.realpath(q)) for _, q in rbxnotes.note_files(rbxnotes.home_notes())}
    out, seen = [], set()
    for p in res.get("pairs") or ():
        a, b = p["a"], p["b"]
        if any(os.path.normcase(os.path.realpath(x["path"])) not in home for x in (a, b)): continue
        key = "note:%s:%s" % (p["relation"], "|".join(sorted(os.path.basename(x["path"]).casefold() for x in (a, b))))
        if key not in seen:
            seen.add(key)
            out.append({"kind": "note", "relation": p["relation"], "a": a["title"], "b": b["title"],
                        "a_dir": a["path"], "b_dir": b["path"], "reason": p["reason"], "lines": dict(p["lines"]), "source_key": key})
    return out

def add_decisions(res):
    import rbxskills
    return rbxskills.add_note_decisions(decisions_from(res))

def summary_text(res):
    c = res["counts"]
    return ("Upkeep report written to %s (%d notes, %.1f s): %d near-duplicate cluster(s), %d possible "
            "contradiction(s), %d link(s) to superseded notes, %d old note(s) with newer ones on the same topic, %d "
            "broken link(s). It only lists them; read it, then fix what needs fixing with 'note' (supersedes or "
            "replace) or 'forget'." % (res["path"], res["notes"], res["seconds"], c["near_duplicates"],
                                       c["contradictions"], c["superseded_linked"], c["stale"], c["broken_links"]))

# ------------------------------------------------------------------ rbx upkeep
def cmd_upkeep(a):
    res = sweep(projects=a.project or [])
    if getattr(a, "decisions", False): res["decisions"] = add_decisions(res)
    res.pop("pairs", None)
    if a.json:
        sys.stdout.write(json.dumps(res, ensure_ascii=False) + "\n")
    else:
        print(summary_text(res))
        if "decisions" in res:
            print("%d new note decision(s) for Setup, Skills; %d open in all." % (res["decisions"]["added"], res["decisions"]["open"]))

def register(sub):
    p = sub.add_parser("upkeep", help="check the user's notes (duplicates, contradictions, stale and broken links) "
                                      "and write a report to <notes>/upkeep/YYYY-MM-DD.md")
    p.add_argument("--project", action="append", help="a game folder whose notes are checked too (repeatable)")
    p.add_argument("--json", action="store_true", help="print the result as JSON")
    p.add_argument("--decisions", action="store_true",
                   help="also put each near-duplicate and possible contradiction among your own notes in Setup, Skills "
                        "as a decision (keep, replace, merge or keep both); a pair is never asked about twice")
    p.set_defaults(fn=cmd_upkeep)
