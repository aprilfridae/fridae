"""Knowledge index: incremental chunking, dense/sparse/keyword RRF fusion, link-following, and supersession."""
import contextlib, hashlib, json, os, threading, time
from typing import Callable

import rbxpaths
from rbxrag import chunks
from rbxrag.stores import FUSED, QdrantStore

FORMAT, KEYWORD_DEPTH = 3, 20  # 2: context lines/labels + [[links]]; 3: dates from front matter only
DEFAULT_PLAN = {"keyword": True, "sparse": True, "rrf_k": 2, "rerank_depth": FUSED, "rerank_tokens": 0, "rerank": "reorder"}
PLANS = {
    "light": {"keyword": True, "sparse": False, "rrf_k": 60, "rerank_depth": 0, "rerank_tokens": 0, "rerank": "vote"},
    "heavy": {"keyword": True, "sparse": False, "rrf_k": 60, "rerank_depth": 12, "rerank_tokens": 256, "rerank": "vote"},
}
BATCH, CHECKPOINT_BATCHES, RELEASE_AFTER = 1024, 4, 200
LINK_CANDIDATES, LINK_SIM, LINK_COVER = 24, 0.9, 0.5
_APPLIES = {}  # SKILL.md path -> ((mtime_ns, size), applies)

class KeywordRanker:
    """Cached BM25F keyword ranker refreshed periodically in the background."""
    def __init__(self, every=10.0, clock=None, background=True):
        self.every, self.clock, self.background = every, clock or time.monotonic, background
        self._lock, self._first = threading.Lock(), threading.Lock()
        self._at = self._idx = self._kit = self._sig = None
        self._refreshing, self._docs = False, {}

    def _vault(self, have_idx, have_sig):
        import rbxvault
        if not os.path.isdir(rbxvault.kb_dir()):
            return None, {"docs": rbxvault.Docs(), "symptoms": []}
        sig = rbxvault.signature(rbxvault.note_files())
        if have_idx is not None and sig == have_sig:
            return sig, have_idx
        idx = rbxvault.load_index()
        return idx.get("sig", sig), dict(idx, docs=rbxvault.Docs(idx["docs"]))

    def _own_files(self, project):
        import rbxvault
        files = [p for _, p in rbxvault.yours_files()] + (
            [p for _, p in rbxvault.team_files(os.path.join(project, ".fridae", "team", "experts"))]
            + [p for _, p in rbxvault.game_files(project)] if project else [])
        out = []
        for p in files:
            with contextlib.suppress(OSError):
                st = os.stat(p)
                out.append((p, st.st_mtime_ns, st.st_size))
        return tuple(out)

    def _sections(self, project, kit, old=None):
        import rbxvault
        sig = (id(kit), self._own_files(project))
        return old if old is not None and old[0] == sig else (sig, rbxvault.Docs(rbxvault.section_corpus(project or "", kit)))

    def _refresh(self):
        import rbxvault
        try:
            with self._lock:
                have_idx, have_sig, have_kit, have_docs = self._idx, self._sig, self._kit, list(self._docs.items())
            sig, idx = self._vault(have_idx, have_sig)
            kit = rbxvault.load_sections()
            if have_kit is not None and kit == have_kit: kit = have_kit
            docs = {proj: self._sections(proj, kit, old) for proj, old in have_docs[-4:]}
            if self.background and idx is not have_idx: self._warm(idx, docs)
            with self._lock:
                self._sig, self._idx, self._kit, self._docs = sig, idx, kit, docs
        finally:
            with self._lock:
                self._refreshing, self._at = False, self.clock()

    @staticmethod
    def _warm(idx, docs):
        import rbxvault
        with contextlib.suppress(Exception):
            idx["docs"].warm(rbxvault.FIELDS)
            for _, d in docs.values():
                for group in (False, True):
                    d.part(("personal", group), lambda x, g=group: (x["shelf"] in rbxvault.PERSONAL) == g).warm(rbxvault.SECTION_FIELDS)

    def warm(self):
        if self._idx is None: self("warm", ["vault", "guides", "team", "yours"], 1, "")
        with self._lock: idx, docs = self._idx, dict(self._docs)
        if self.background and idx is not None:
            threading.Thread(target=self._warm, args=(idx, docs), name="keyword-warm", daemon=True).start()

    def release(self):
        with self._lock:
            self._idx = self._kit = self._sig = self._at = None
            self._docs = {}

    def __call__(self, q, shelves, depth, project):
        import rbxvault
        project, start = project or "", False
        with self._lock:
            first = self._idx is None
            if not first and not self._refreshing and (self._at is None or self.clock() - self._at >= self.every):
                self._refreshing = start = True
        if first:
            with self._first:
                with self._lock:
                    first = self._idx is None
                    if first: self._refreshing = True
                if first: self._refresh()
        elif start:
            if self.background: threading.Thread(target=self._refresh, name="keyword-refresh", daemon=True).start()
            else: self._refresh()
        with self._lock:
            idx, kit, entry = self._idx, self._kit, self._docs.get(project)
        docs = None
        if any(s != "vault" for s in shelves):
            if entry is None:
                entry = self._sections(project, kit)
                with self._lock:
                    if kit is self._kit: self._docs[project] = entry
            docs = entry[1]
        return rbxvault.keyword_ranking(q, shelves, depth, idx, docs, project)

def _entry(e):
    return {"mtime_ns": e["mtime_ns"], "size": e["size"], "ids": e["ids"], "project": e.get("project", ""),
            **{k: e[k] for k in ("sha1", "links") if e.get(k)}}

def _sha1(path):
    h = hashlib.sha1()
    try:
        with open(path, "rb") as f:
            for block in iter(lambda: f.read(1 << 20), b""): h.update(block)
    except OSError: return None
    return h.hexdigest()

def _rrf(rankings, k0):
    score, first = {}, {}
    for ranking in rankings:
        for pos, c in enumerate(ranking):
            key = c.get("id") or (c.get("path"), c.get("i"), c.get("part"))
            score[key] = score.get(key, 0.0) + 1.0 / (pos + k0)
            first.setdefault(key, c)
    order = sorted(score, key=lambda key: -score[key])
    return [first[key] for key in order], [score[key] for key in order]

def _applies(path):
    import rbxskills
    path = chunks.real_path(path)
    try: st = os.stat(path)
    except OSError: return "both"
    stamp = (st.st_mtime_ns, st.st_size)
    if (hit := _APPLIES.get(path)) and hit[0] == stamp: return hit[1]
    try: fm = rbxskills.front(rbxskills._read(path, 8000))[0]
    except (OSError, ValueError): fm = {}
    val = fm.get("applies") if fm.get("applies") in rbxskills.APPLIES else "both"
    _APPLIES[path] = (stamp, val)
    return val

class NeedsRebuild(Exception):
    """A quick sync found the index unusable."""

class TooBig(Exception):
    """A quick sync found more chunks to embed than allowed."""

def _is_store(x): return all(hasattr(x, a) for a in ("reset", "open", "commit", "rankings", "count_path"))

def _kit_rel(path, shelf=None):
    if shelf is not None and shelf not in ("vault", "guides", "team", "skills"): return None
    real = chunks.real_path(path)
    is_skill = real != path
    if rbxpaths.is_inside(real, rbxpaths.KIT): return os.path.relpath(real, rbxpaths.KIT).replace(os.sep, "/"), is_skill
    norm = real.replace("\\", "/")
    if "/_internal/" in norm: return norm.split("/_internal/", 1)[1], is_skill
    return ("vault/" + norm.split("/vault/", 1)[1], is_skill) if "/vault/" in norm else None

class Engine:
    def __init__(self, store, emb, manifest_path, collection="fridae", corpus=None, project_files=None, keyword=None, plan=None):
        self.keyword, self.plan = keyword, dict(DEFAULT_PLAN, **(plan or {}))
        self.store = store if _is_store(store) else QdrantStore(store, collection)
        self.emb, self.manifest_path = emb, manifest_path
        self.model = str(getattr(emb, "model", "") or type(emb).__name__)
        self._corpus, self._project_files = corpus or chunks.corpus_files, project_files or chunks.project_files
        self._sync_lock, self._projects_lock = threading.Lock(), threading.Lock()
        self.ready, self.synced_projects, self.chunks = False, set(), 0
        self.batch, self.checkpoint_batches = BATCH, CHECKPOINT_BATCHES
        self._names, self._graph, self._heads, self._sup = {}, None, {}, {}

    # ------------------------------------------------------------ manifest
    def _load_manifest(self):
        man = rbxpaths.read_json(self.manifest_path)
        return man if isinstance(man, dict) and isinstance(man.get("files"), dict) else None

    def _write_manifest(self, man): rbxpaths.write_atomic(self.manifest_path, json.dumps(man))

    def _compatible(self, man):
        return man is not None and man.get("format") == FORMAT and man.get("dim") == self.emb.dim and man.get("model") == self.model

    def _man(self, generation, files):
        return {"format": FORMAT, "dim": self.emb.dim, "model": self.model, "generation": generation,
                "files": {p: _entry(e) for p, e in files.items()}}

    # ------------------------------------------------------------ sync
    def is_project_synced(self, project):
        with self._projects_lock: return project in self.synced_projects

    def sync(self, project=None, progress: Callable[[str, float], None] = None, full=False, quick=False, max_embed=None, blocking=True):
        if not self._sync_lock.acquire(blocking=blocking): return None
        try: stats = self._sync(project, progress or (lambda step, fraction: None), full, quick, max_embed)
        finally: self._sync_lock.release()
        self.ready = True
        if project:
            with self._projects_lock: self.synced_projects.add(project)
        return stats

    def _commit(self, man):
        man["generation"] = self.store.commit()
        self._write_manifest(self._man(man["generation"], man["files"]))

    def _invalidate(self):
        man = self._man(None, {})
        self._write_manifest(man)
        return man

    def _sync(self, project, progress, full=False, quick=False, max_embed=None):
        man = self._load_manifest()
        rebuilt = full or not (self._compatible(man) and self.store.open(man))
        if rebuilt and quick: raise NeedsRebuild("the index does not match its manifest")
        if rebuilt:
            man = self._invalidate()
            self.store.reset(self.emb.dim)
            with self._projects_lock: self.synced_projects = set()
        old, mine = man["files"], (self._project_files(project) if project else set())
        listed = list(self._corpus(None)) + ([f for f in self._corpus(project) if f[2] in mine] if project else [])
        files = {}
        for shelf, title, path in listed: files.setdefault(path, (shelf, title))
        progress("scan", 0.0)
        old_kit = {}
        if hasattr(self.store, "repath"):
            for op, oe in old.items():
                if op not in files and not oe.get("project", "") and oe.get("sha1") and (kr := _kit_rel(op)) is not None:
                    old_kit[(kr, oe["sha1"])] = None if (kr, oe["sha1"]) in old_kit else op
        new_entries, work, repathed, restamped = {}, [], {}, False
        for path, (shelf, title) in files.items():
            try: st = os.stat(chunks.real_path(path))
            except OSError: continue
            proj, prev = (project if path in mine else ""), old.get(path)
            if prev and prev.get("mtime_ns") == st.st_mtime_ns and prev.get("size") == st.st_size and prev.get("project", "") == proj:
                new_entries[path] = prev
                continue
            digest = _sha1(chunks.real_path(path))
            if prev and digest and prev.get("sha1") == digest and prev.get("project", "") == proj:
                new_entries[path], restamped = dict(prev, mtime_ns=st.st_mtime_ns, size=st.st_size), True
                continue
            if prev is None and not proj and digest and old_kit and (kr := _kit_rel(path, shelf)) is not None:
                if (cand := old_kit.get((kr, digest))) and cand not in repathed:
                    repathed[cand], new_entries[path] = path, dict(old[cand], mtime_ns=st.st_mtime_ns, size=st.st_size)
                    continue
            work.append((path, shelf, title, proj, st, digest))
        listed_now, metas = set(new_entries) | {w[0] for w in work} | set(repathed), {}
        gone = [p for p, e in old.items() if p not in listed_now and e.get("project", "") in ("", project or "")]
        keep, pre = {p: e for p, e in old.items() if p not in listed_now and p not in gone}, None
        if quick:
            pre, n = {}, 0
            for path, shelf, title, proj, st, _ in work:
                metas[path] = {}
                pre[path] = chunks.chunks_for_file(shelf, title, path, self.emb.count_tokens, project=proj, meta=metas[path])
                n += len(pre[path])
                if max_embed is not None and n > max_embed: raise TooBig("more than %d chunks to embed" % max_embed)
        if not work and not gone and not rebuilt and not repathed:
            merged = dict(keep, **new_entries)
            if restamped: self._write_manifest(self._man(man.get("generation"), merged))
            if self._graph is None or not set(new_entries) <= set(self._names): self._link_graph(files, merged)
            self.chunks = sum(len(e["ids"]) for e in old.values())
            return {"chunks": self.chunks, "files": len(new_entries), "embedded": 0, "removed": 0}
        work_paths = {w[0] for w in work}
        units = {w[0]: (len(pre[w[0]]) if pre is not None else max(1, w[4].st_size)) for w in work}
        total_units, state = sum(units.values()) or 1, {"embedded": 0, "flushed": 0, "batches": 0, "done_units": 0}
        batch, ends, stale, finished = [], [], {}, set()
        sparse_on = bool(self.plan["sparse"] or getattr(self.store, "needs_sparse", True))

        def finish_ready():
            while ends and ends[0][1] <= state["flushed"]:
                path = ends.pop(0)[0]
                if stale.get(path): self.store.delete(stale.pop(path))
                finished.add(path)
                state["done_units"] += units[path]

        def flush(n):
            b = batch[:n]
            del batch[:n]
            texts = [c["text"] for c in b]
            dense, sparse = self.emb.dense(texts), (self.emb.sparse(texts) if sparse_on else [([], [])] * len(b))
            self.store.upsert([(c["id"], dv, sv, c) for c, dv, sv in zip(b, dense, sparse)])
            state["flushed"] += len(b)
            state["embedded"] += len(b)
            finish_ready()
            state["batches"] += 1
            progress("index", min(1.0, state["done_units"] / total_units))
            if self.checkpoint_batches and state["batches"] % self.checkpoint_batches == 0 and len(finished) < len(work_paths):
                self._checkpoint(man, keep, old, new_entries, gone, work_paths, finished)
            if not quick and batch: time.sleep(0.02)

        queued = 0
        for path, shelf, title, proj, st, digest in work:
            meta = metas.setdefault(path, {})
            cs = pre.pop(path) if pre is not None else chunks.chunks_for_file(shelf, title, path, self.emb.count_tokens, project=proj, meta=meta)
            ids = [c["id"] for c in cs]
            new_entries[path] = {"mtime_ns": st.st_mtime_ns, "size": st.st_size, "ids": ids, "project": proj,
                                 "sha1": digest, **({"links": meta["links"]} if meta.get("links") else {})}
            if path in old: stale[path] = sorted(set(old[path].get("ids", [])) - set(ids))
            batch += cs
            queued += len(cs)
            ends.append((path, queued))
            while len(batch) >= self.batch: flush(self.batch)
        if batch: flush(len(batch))
        finish_ready()
        if rest := [i for ids in stale.values() for i in ids] + [i for p in gone for i in old[p].get("ids", [])]:
            self.store.delete(rest)
        if repathed: self.store.repath({chunks.real_path(o): chunks.real_path(n) for o, n in repathed.items()})
        man["files"] = dict(keep, **new_entries)
        self._commit(man)
        self._link_graph(files, man["files"])
        if state["embedded"] > RELEASE_AFTER and hasattr(self.emb, "release"): self.emb.release()
        self.chunks = sum(len(e["ids"]) for e in man["files"].values())
        progress("index", 1.0)
        return {"chunks": self.chunks, "files": len(new_entries), "embedded": state["embedded"], "removed": len(gone)}

    def _link_graph(self, files, entries):
        names = {p: v for p, v in {**self._names, **{p: v for p, v in files.items() if v[0] != "skills"}}.items() if p in entries}
        links, targets = {p: e["links"] for p, e in entries.items() if e.get("links")}, {}
        for path, (shelf, title) in names.items():
            for name in {title.casefold(), title.rsplit("/", 1)[-1].casefold(), os.path.splitext(os.path.basename(path))[0].casefold()}:
                targets.setdefault(name, []).append((shelf, title, path))
        self._names, self._graph = names, (links, targets)
        self._supersession(names, entries)

    def _supersession(self, names, entries):
        import rbxvault
        heads = {}
        for path, (shelf, title) in names.items():
            e = entries.get(path) or {}
            sig, old = (e.get("mtime_ns"), e.get("size")), self._heads.get(path)
            if old and old[0] == sig and old[1] == title and old[5] == shelf and sig[0] not in (None, -1):
                heads[path] = old
                continue
            try:
                with open(path, encoding="utf-8", errors="replace") as f: head = f.read(8192)
            except OSError: head = ""
            olds, by = rbxvault.supersession(head)
            heads[path] = (sig, title, e.get("project", ""), olds, by, shelf)
        self._heads, self._sup = heads, {}

    def _superseded(self, project):
        import rbxnotes, rbxvault
        key, cache = project or "", self._sup
        if (base := cache.get(key)) is None:
            mine = [h for h in self._heads.values() if h[2] in ("", key)]
            base = cache[key] = ([(shelf, t, olds, by) for _, t, _, olds, by, shelf in mine if olds or by],
                                 rbxvault.known_titles((shelf, t) for _, t, _, _, _, shelf in mine))
        return rbxvault.supersession_map(base[0], rbxnotes.sidecar_marks(project or None), base[1])

    def _fetch(self, key, old, dv, flt, shelves):
        import rbxvault
        shelf, _ = key
        if shelf not in shelves or not hasattr(self.store, "best_parts"): return None
        if (title := next((t for s, t in self._names.values() if s == shelf and rbxvault.note_key({"title": t}, s) == key), None)) is None:
            return None
        part = self.store.best_parts(dv, flt, [(shelf, title, None)]).get((shelf, title, None))
        return dict(part[1], score=old["score"]) if part else None

    def _checkpoint(self, man, keep, old, new_entries, gone, work_paths, finished):
        files = {**keep, **{p: old[p] for p in gone}}
        for p, e in new_entries.items():
            files[p] = ({"mtime_ns": -1, "size": -1, "ids": sorted(set(old.get(p, {}).get("ids", [])) | set(e["ids"])),
                         "project": e.get("project", "")} if p in work_paths and p not in finished else e)
        for p in work_paths:
            if p not in new_entries and p in old: files[p] = dict(old[p], mtime_ns=-1, size=-1)
        self._commit(dict(man, files=files))

    # ------------------------------------------------------------ query
    def _filter(self, shelves, project, filters=None):
        import rbxvault
        left_out = set(rbxvault.SHELVES) - set(shelves) - (set() if project else {"game"})
        hide = [t for t, _ in rbxvault.team_files(os.path.join(project, ".fridae", "team", "experts"))] if project else []
        return {"shelves": list(shelves) if left_out else None, "project": project or None, "hide_team": hide,
                **{k: filters[k] for k in ("game", "kind", "source", "since") if (filters or {}).get(k)}}

    def _follow_links(self, q, dv, flt, out, k, shelves, cut=True):
        import rbxvault
        if self._graph is None or k <= rbxvault.DIRECT_KEPT or not out or not hasattr(self.store, "best_parts"): return out
        links, targets = self._graph
        have, keys, src = {(h["shelf"], h["title"]) for h in out[:k]}, [], {}
        for h in out[:rbxvault.DIRECT_KEPT]:
            for t in links.get(h["path"], ()):
                for shelf, title, _ in targets.get(t, ()):
                    key = (shelf, title, None)
                    if shelf in shelves and (shelf, title) not in have and key not in src:
                        src[key] = h["title"]
                        keys.append(key)
            if len(keys) >= LINK_CANDIDATES: break
        if not (keys := keys[:LINK_CANDIDATES]): return out
        direct = [(h["shelf"], h["title"], h["i"]) for h in out[:rbxvault.DIRECT_KEPT]]
        parts = self.store.best_parts(dv, flt, direct + keys)
        sims = [parts[d][0] for d in direct if d in parts]
        bar, want, found = (LINK_SIM * max(sims) if sims and max(sims) > 0 else None), set(rbxvault.tokens(q)), []
        for key in keys:
            if key in parts:
                sim, pay = parts[key]
                words = set(rbxvault.tokens("\n".join(rbxvault.passage(pay.get("text") or "", 4000))))
                cover = len(want & words) / len(want) if want else 0.0
                if cover >= LINK_COVER or (bar is not None and sim >= bar): found.append((sim, cover, pay, src[key]))
        found.sort(key=lambda f: (-f[0], -f[1]))
        linked = [dict(pay, score=float(sim), linked_from=frm) for sim, _, pay, frm in found[:rbxvault.LINKED_MAX]]
        return rbxvault.place_linked(out, linked, k, cut, lambda h: (h["shelf"], h["title"])) if linked else out

    def suggest(self, q, kind, k):
        if not q.strip() or k < 1: return []
        dv, flt = [float(x) for x in self.emb.dense_query(q)], self._filter(["skills"], None)
        near, _, _ = self.store.rankings(dv, ([], []), flt, (), limit=max(k * 3, 20))
        titles = list(dict.fromkeys(p["title"] for p in near if p.get("shelf") == "skills"))
        parts = self.store.best_parts(dv, flt, [("skills", t, None) for t in titles])
        return sorted([{"id": title, "score": round(float(sim), 4)} for (_, title, _), (sim, pay) in parts.items()
                       if not (kind in ("game", "plain") and _applies(pay.get("path") or "") not in ("both", kind))],
                      key=lambda h: -h["score"])[:k]

    def query(self, q, shelves, k, project, filters=None):
        if not shelves or not q.strip(): return []
        plan, dv = self.plan, [float(x) for x in self.emb.dense_query(q)]
        si, sv = self.emb.sparse_query(q) if plan["sparse"] else ([], [])
        keys = []
        if plan["keyword"] and self.keyword is not None:
            with contextlib.suppress(Exception): keys = list(self.keyword(q, list(shelves), KEYWORD_DEPTH, project or ""))
        flt = self._filter(shelves, project, filters)
        dense, sparse, kw = self.store.rankings(dv, (list(si), list(sv)), flt, keys)
        lists = [kw, dense] + ([sparse] if plan["sparse"] else [])
        fused, scores = (x[:FUSED] for x in _rrf(lists, plan["rrf_k"]))
        if not fused: return []
        if depth := min(int(plan["rerank_depth"] or 0), len(fused)):
            top, n = fused[:depth], int(plan["rerank_tokens"] or 0)
            texts = [c["text"] for c in top]
            rs = list(self.emb.rerank(q, texts, max_tokens=n) if n else self.emb.rerank(q, texts))
            order = sorted(range(depth), key=lambda i: -rs[i])
            if plan["rerank"] == "vote":
                fused, scores = _rrf(lists + [[top[i] for i in order]], plan["rrf_k"])
            else:
                fused, scores = [top[i] for i in order] + fused[depth:], [rs[i] for i in order] + scores[depth:]
        out, seen, sup = [], set(), self._superseded(project)
        for c, sc in zip(fused, scores):
            if (key := (c["shelf"], c["path"], c["i"])) not in seen:
                seen.add(key)
                out.append(dict(c, score=float(sc)))
                if len(out) >= k and not sup: break
        with contextlib.suppress(Exception):
            out = self._follow_links(q, dv, flt, out, k, shelves, cut=not sup)
        if sup:
            import rbxvault
            out = rbxvault.place_superseded(out, k, lambda c: rbxvault.replacement_of(sup, c), rbxvault.note_key,
                                            lambda key, old: self._fetch(key, old, dv, flt, shelves))
            for c in out:
                if by := rbxvault.replaced_by(sup, c): c["replaced_by"] = by
        return out
