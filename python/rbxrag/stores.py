"""Point stores for the knowledge index: QdrantStore (Heavy), MemStore (Light legacy), and SqliteStore (embedded SQLite + FTS5)."""
import contextlib, json, math, os, shutil, sqlite3, tempfile, threading, uuid, warnings
import rbxpaths

LABEL_FIELDS = ("kind", "source")
PREFETCH, FUSED, RRF_K = 40, 30, 2
DTYPE, BLOCK, COMPACT_DEAD, MAX_DELTAS = "float16", 16384, 0.25, 64
_DOC_KEYS = ("shelf", "title", "path", "rel", "project", "game", "kind", "source", "date")
_ROW_KEYS = set(_DOC_KEYS) | {"id", "heading", "i", "part", "text"}

def day_of(date):
    d = str(date or "").replace("-", "")[:8]
    return int(d) if len(d) == 8 and d.isdigit() else 0

def _extra(extra_json):
    return json.loads(extra_json) if extra_json and extra_json != "{}" else {}

def _payload(pid, shelf, title, heading, path, rel, project, game, kind, source, date, i, part, text, extra_json):
    """One stored row as the payload dict every store returns (field order kept stable for serialized output)."""
    return {"id": pid, "shelf": shelf, "title": title, "heading": heading, "path": path,
            "rel": rel, "project": project, "game": game, "kind": kind, "source": source,
            "date": date, "i": int(i), "part": int(part), "text": text, **_extra(extra_json)}

def _fuse(rankings):
    """Reciprocal-rank fusion of ranked row lists, best first (the same result shape for every store)."""
    fused = {}
    for ranking in rankings:
        for pos, row in enumerate(ranking):
            fused[row] = fused.get(row, 0.0) + 1.0 / (pos + RRF_K)
    return sorted(fused, key=lambda r: -fused[r])[:FUSED]

class _Ranking:
    """Vector and sparse ranking shared by MemStore and SqliteStore; each passes its own snapshot."""

    def _sims(self, s, q):
        np = self.np
        if s.dense.dtype == np.float32:
            return s.dense @ q
        out = np.empty(s.n, dtype=np.float32)
        for a in range(0, s.n, BLOCK):
            out[a:a + BLOCK] = s.dense[a:a + BLOCK].astype(np.float32) @ q
        return out

    def _top(self, scores, allowed, k):
        np, cand = self.np, self.np.flatnonzero(allowed)
        if not len(cand):
            return []
        sc = scores[cand]
        if len(cand) > k:
            part = np.argpartition(-sc, k - 1)[:k]
            cand, sc = cand[part], sc[part]
        return [int(i) for i in cand[np.argsort(-sc, kind="stable")]]

    def _sparse_top(self, s, sparse, mask, limit):
        np = self.np
        if not len(s.terms):
            return []
        acc, touched = np.zeros(s.n, dtype=np.float32), np.zeros(s.n, dtype=bool)
        for t, qv in zip(*sparse):
            k = int(np.searchsorted(s.terms, int(t)))
            if k < len(s.terms) and s.terms[k] == int(t):
                a, b = s.starts[k], s.ends[k]
                rows, df = s.post_rows[a:b], b - a
                np.add.at(acc, rows, np.float32(float(qv) * np.log((s.live - df + 0.5) / (df + 0.5) + 1.0)) * s.post_vals[a:b])
                touched[rows] = True
        return self._top(acc, mask & touched, limit) if touched.any() else []

class QdrantStore:
    needs_sparse = True

    def __init__(self, client, collection="fridae"):
        self.client, self.collection, self._db = client, collection, threading.RLock()

    @staticmethod
    def _m():
        from qdrant_client import models
        return models

    def open(self, manifest):
        with self._db: return self.client.collection_exists(self.collection)

    def reset(self, dim):
        m = self._m()
        with self._db:
            if self.client.collection_exists(self.collection):
                self.client.delete_collection(self.collection)
            self.client.create_collection(
                self.collection, vectors_config={"dense": m.VectorParams(size=dim, distance=m.Distance.COSINE)},
                sparse_vectors_config={"sparse": m.SparseVectorParams(modifier=m.Modifier.IDF)})
            with warnings.catch_warnings():
                warnings.simplefilter("ignore")
                for key in ("shelf", "project", "path", "title") + LABEL_FIELDS:
                    self.client.create_payload_index(self.collection, key, m.PayloadSchemaType.KEYWORD)
                self.client.create_payload_index(self.collection, "day", m.PayloadSchemaType.INTEGER)

    def upsert(self, points):
        m = self._m()
        structs = [m.PointStruct(
            id=pid, payload=dict(payload, day=day_of(payload.get("date"))),
            vector={"dense": [float(x) for x in dense],
                    "sparse": m.SparseVector(indices=[int(i) for i in sp[0]], values=[float(v) for v in sp[1]])},
        ) for pid, dense, sp, payload in points]
        if structs:
            with self._db:
                self.client.upsert(self.collection, points=structs, wait=True)

    def delete(self, ids):
        m, ids = self._m(), list(ids)
        with self._db:
            for n in range(0, len(ids), 512):
                self.client.delete(self.collection, points_selector=m.PointIdsList(points=ids[n:n + 512]), wait=True)

    def repath(self, mapping):
        if not mapping: return 0
        m, changed = self._m(), 0
        with self._db:
            for old_p, new_p in mapping.items():
                if old_p != new_p:
                    self.client.set_payload(
                        self.collection, payload={"path": new_p},
                        points=m.Filter(must=[m.FieldCondition(key="path", match=m.MatchValue(value=old_p))]), wait=True)
                    changed += 1
        return changed

    def commit(self): return None

    def _filter(self, flt):
        m, must = self._m(), []
        fc = lambda k, **kw: m.FieldCondition(key=k, **kw)
        if flt.get("shelves") is not None:
            must.append(fc("shelf", match=m.MatchAny(any=list(flt["shelves"]))))
        project, game = flt.get("project"), flt.get("game")
        if project and game == "this":
            must.append(fc("project", match=m.MatchValue(value=project)))
        elif project and game != "general":
            must.append(m.Filter(should=[fc("project", match=m.MatchValue(value="")), fc("project", match=m.MatchValue(value=project))]))
        else:
            must.append(fc("project", match=m.MatchValue(value="\x00" if game == "this" else "")))
        must += [fc(key, match=m.MatchAny(any=list(flt[key]))) for key in LABEL_FIELDS if flt.get(key)]
        if flt.get("since"):
            must.append(fc("day", range=m.Range(gte=int(flt["since"]))))
        must_not = ([m.Filter(must=[fc("shelf", match=m.MatchValue(value="team")), fc("project", match=m.MatchValue(value="")),
                                    fc("title", match=m.MatchAny(any=list(flt["hide_team"])))])]
                    if project and flt.get("hide_team") else None)
        return m.Filter(must=must, must_not=must_not)

    def search(self, dense, sparse, flt):
        m, f = self._m(), self._filter(flt)
        prefetch = [m.Prefetch(query=[float(x) for x in dense], using="dense", limit=PREFETCH, filter=f)]
        if len(sparse[0]):
            prefetch.append(m.Prefetch(query=m.SparseVector(indices=[int(i) for i in sparse[0]], values=[float(v) for v in sparse[1]]),
                                       using="sparse", limit=PREFETCH, filter=f))
        with self._db:
            res = self.client.query_points(self.collection, prefetch=prefetch, query=m.FusionQuery(fusion=m.Fusion.RRF),
                                           limit=FUSED, with_payload=True)
        return [p.payload for p in res.points if p.payload]

    def rankings(self, dense, sparse, flt, keys=(), limit=PREFETCH):
        m, f, dense = self._m(), self._filter(flt), [float(x) for x in dense]
        with self._db:
            dense_top = [p.payload for p in self.client.query_points(
                self.collection, query=dense, using="dense", query_filter=f, limit=limit, with_payload=True).points if p.payload]
        sparse_top = []
        if len(sparse[0]):
            sq = m.SparseVector(indices=[int(i) for i in sparse[0]], values=[float(v) for v in sparse[1]])
            with self._db:
                sparse_top = [p.payload for p in self.client.query_points(
                    self.collection, query=sq, using="sparse", query_filter=f, limit=limit, with_payload=True).points if p.payload]
        kw, seen = [], set()
        if keys:
            best = self._best(dense, f, keys)
            for key in keys:
                if (hit := best.get(tuple(key))) and hit[1].get("id") not in seen:
                    seen.add(hit[1].get("id"))
                    kw.append(hit[1])
        return dense_top, sparse_top, kw

    def _best(self, dense, f, keys):
        m, titles = self._m(), sorted({k[1] for k in keys})
        if not titles: return {}
        kf = m.Filter(must=[f, m.FieldCondition(key="title", match=m.MatchAny(any=titles))])
        with self._db:
            pts, _ = self.client.scroll(self.collection, scroll_filter=kf, limit=4096, with_payload=True, with_vectors=["dense"])
        dense = [float(x) for x in dense]
        qn, best = math.sqrt(sum(x * x for x in dense)) or 1.0, {}
        for p in pts:
            pay, vec = p.payload or {}, p.vector
            vec = vec.get("dense") if isinstance(vec, dict) else vec
            if not pay or not vec: continue
            sim = sum(a * b for a, b in zip(dense, vec)) / (qn * (math.sqrt(sum(x * x for x in vec)) or 1.0))
            for key in ((pay.get("shelf"), pay.get("title"), None), (pay.get("shelf"), pay.get("title"), pay.get("i"))):
                if key not in best or sim > best[key][0]:
                    best[key] = (sim, pay)
        return best

    def best_parts(self, dense, flt, keys):
        best = self._best(dense, self._filter(flt), keys)
        return {tuple(k): best[tuple(k)] for k in keys if tuple(k) in best}

    def count_path(self, path):
        m = self._m()
        f = m.Filter(must=[m.FieldCondition(key="path", match=m.MatchValue(value=path))])
        with self._db: return self.client.count(self.collection, count_filter=f, exact=True).count


class QdrantHttpStore:
    """Zero-dependency HTTP REST client for a Qdrant server (replaces qdrant_client + grpc + pydantic at runtime)."""

    needs_sparse = True

    def __init__(self, url, api_key=None, collection="fridae", timeout=30.0):
        import urllib.parse
        parsed = urllib.parse.urlparse(str(url).rstrip("/"))
        if parsed.scheme not in ("http", "https") or not parsed.hostname:
            raise ValueError("Invalid Qdrant URL: %r" % (url,))
        self._scheme = parsed.scheme
        self._host = parsed.hostname
        self._port = parsed.port or (443 if parsed.scheme == "https" else 80)
        self._base_path = parsed.path.rstrip("/")
        self._api_key = api_key or None
        self._timeout = float(timeout)
        self.collection = collection
        self._db = threading.RLock()
        self._conn = None

    def _connect(self):
        import http.client
        if self._conn is None:
            cls = http.client.HTTPSConnection if self._scheme == "https" else http.client.HTTPConnection
            self._conn = cls(self._host, self._port, timeout=self._timeout)
        return self._conn

    def close(self):
        with self._db:
            self._close_conn()

    def _close_conn(self):
        if self._conn is not None:
            with contextlib.suppress(Exception):
                self._conn.close()
            self._conn = None

    def _req(self, method, path, body=None):
        import http.client
        full_path = self._base_path + path
        headers = {"Accept": "application/json", "Connection": "keep-alive"}
        if self._api_key:
            headers["api-key"] = self._api_key
        data = None
        if body is not None:
            data = json.dumps(body, separators=(",", ":")).encode("utf-8")
            headers["Content-Type"] = "application/json"
        last_err = None
        for attempt in range(2):
            conn = self._connect()
            try:
                conn.request(method, full_path, body=data, headers=headers)
                resp = conn.getresponse()
                raw = resp.read()
                if resp.status >= 400:
                    raise RuntimeError("Qdrant HTTP %d on %s %s: %s" % (resp.status, method, path, raw[:240].decode("utf-8", "replace")))
                return json.loads(raw) if raw else {}
            except (http.client.HTTPException, OSError) as e:
                last_err = e
                self._close_conn()
                if attempt == 1:
                    raise
        raise last_err

    def ping(self):
        with self._db:
            return self._req("GET", "/collections")

    def open(self, manifest):
        with self._db:
            res = self._req("GET", "/collections/%s/exists" % self.collection)
            return bool((res.get("result") or {}).get("exists"))

    def reset(self, dim):
        with self._db:
            if self.open(None):
                self._req("DELETE", "/collections/%s" % self.collection)
            self._req("PUT", "/collections/%s" % self.collection, {
                "vectors": {"dense": {"size": int(dim), "distance": "Cosine"}},
                "sparse_vectors": {"sparse": {"modifier": "idf"}},
            })
            for key in ("shelf", "project", "path", "title") + LABEL_FIELDS:
                self._req("PUT", "/collections/%s/index?wait=true" % self.collection,
                          {"field_name": key, "field_schema": "keyword"})
            self._req("PUT", "/collections/%s/index?wait=true" % self.collection,
                      {"field_name": "day", "field_schema": "integer"})

    def upsert(self, points):
        structs = [{
            "id": pid,
            "payload": dict(payload, day=day_of(payload.get("date"))),
            "vector": {
                "dense": [float(x) for x in dense],
                "sparse": {"indices": [int(i) for i in sp[0]], "values": [float(v) for v in sp[1]]},
            },
        } for pid, dense, sp, payload in points]
        if structs:
            with self._db:
                self._req("PUT", "/collections/%s/points?wait=true" % self.collection, {"points": structs})

    def delete(self, ids):
        ids = list(ids)
        with self._db:
            for n in range(0, len(ids), 512):
                self._req("POST", "/collections/%s/points/delete?wait=true" % self.collection,
                          {"points": ids[n:n + 512]})

    def repath(self, mapping):
        if not mapping:
            return 0
        changed = 0
        with self._db:
            for old_p, new_p in mapping.items():
                if old_p != new_p:
                    self._req("POST", "/collections/%s/points/payload?wait=true" % self.collection, {
                        "payload": {"path": new_p},
                        "filter": {"must": [{"key": "path", "match": {"value": old_p}}]},
                    })
                    changed += 1
        return changed

    def commit(self):
        return None

    @staticmethod
    def _filter(flt):
        must = []
        if flt.get("shelves") is not None:
            must.append({"key": "shelf", "match": {"any": list(flt["shelves"])}})
        project, game = flt.get("project"), flt.get("game")
        if project and game == "this":
            must.append({"key": "project", "match": {"value": project}})
        elif project and game != "general":
            must.append({"should": [{"key": "project", "match": {"value": ""}},
                                    {"key": "project", "match": {"value": project}}]})
        else:
            must.append({"key": "project", "match": {"value": "\x00" if game == "this" else ""}})
        for key in LABEL_FIELDS:
            if flt.get(key):
                must.append({"key": key, "match": {"any": list(flt[key])}})
        if flt.get("since"):
            must.append({"key": "day", "range": {"gte": int(flt["since"])}})
        out = {"must": must}
        if project and flt.get("hide_team"):
            out["must_not"] = [{"must": [
                {"key": "shelf", "match": {"value": "team"}},
                {"key": "project", "match": {"value": ""}},
                {"key": "title", "match": {"any": list(flt["hide_team"])}},
            ]}]
        return out

    @staticmethod
    def _points(res):
        r = res.get("result")
        if isinstance(r, dict):
            return r.get("points") or []
        return r if isinstance(r, list) else []

    def search(self, dense, sparse, flt):
        f = self._filter(flt)
        prefetch = [{"query": [float(x) for x in dense], "using": "dense", "limit": PREFETCH, "filter": f}]
        if len(sparse[0]):
            prefetch.append({
                "query": {"indices": [int(i) for i in sparse[0]], "values": [float(v) for v in sparse[1]]},
                "using": "sparse", "limit": PREFETCH, "filter": f,
            })
        with self._db:
            res = self._req("POST", "/collections/%s/points/query" % self.collection, {
                "prefetch": prefetch, "query": {"fusion": "rrf"}, "limit": FUSED, "with_payload": True,
            })
        return [p["payload"] for p in self._points(res) if p.get("payload")]

    def rankings(self, dense, sparse, flt, keys=(), limit=PREFETCH):
        f, dense = self._filter(flt), [float(x) for x in dense]
        with self._db:
            res_d = self._req("POST", "/collections/%s/points/query" % self.collection, {
                "query": dense, "using": "dense", "filter": f, "limit": int(limit), "with_payload": True,
            })
        dense_top = [p["payload"] for p in self._points(res_d) if p.get("payload")]
        sparse_top = []
        if len(sparse[0]):
            sq = {"indices": [int(i) for i in sparse[0]], "values": [float(v) for v in sparse[1]]}
            with self._db:
                res_s = self._req("POST", "/collections/%s/points/query" % self.collection, {
                    "query": sq, "using": "sparse", "filter": f, "limit": int(limit), "with_payload": True,
                })
            sparse_top = [p["payload"] for p in self._points(res_s) if p.get("payload")]
        kw, seen = [], set()
        if keys:
            best = self._best(dense, f, keys)
            for key in keys:
                if (hit := best.get(tuple(key))) and hit[1].get("id") not in seen:
                    seen.add(hit[1].get("id"))
                    kw.append(hit[1])
        return dense_top, sparse_top, kw

    def _best(self, dense, f, keys):
        titles = sorted({k[1] for k in keys})
        if not titles:
            return {}
        kf = {"must": [f, {"key": "title", "match": {"any": titles}}]}
        with self._db:
            res = self._req("POST", "/collections/%s/points/scroll" % self.collection, {
                "filter": kf, "limit": 4096, "with_payload": True, "with_vector": ["dense"],
            })
        pts = self._points(res)
        dense = [float(x) for x in dense]
        qn, best = math.sqrt(sum(x * x for x in dense)) or 1.0, {}
        for p in pts:
            pay, vec = p.get("payload") or {}, p.get("vector")
            vec = vec.get("dense") if isinstance(vec, dict) else vec
            if not pay or not vec:
                continue
            sim = sum(a * b for a, b in zip(dense, vec)) / (qn * (math.sqrt(sum(x * x for x in vec)) or 1.0))
            for key in ((pay.get("shelf"), pay.get("title"), None), (pay.get("shelf"), pay.get("title"), pay.get("i"))):
                if key not in best or sim > best[key][0]:
                    best[key] = (sim, pay)
        return best

    def best_parts(self, dense, flt, keys):
        best = self._best(dense, self._filter(flt), keys)
        return {tuple(k): best[tuple(k)] for k in keys if tuple(k) in best}

    def count_path(self, path):
        f = {"must": [{"key": "path", "match": {"value": path}}]}
        with self._db:
            res = self._req("POST", "/collections/%s/points/count" % self.collection, {"filter": f, "exact": True})
            return int((res.get("result") or {}).get("count", 0))

class _Snapshot:
    def __init__(self, np, st, shelves):
        n = self.n = st.n
        self.dense, self.alive, self.doc_of = st.dense[:n], st.alive[:n].copy(), st.doc_of[:n]
        self.i, self.part, self.toff, self.tlen = st.i_col[:n], st.part_col[:n], st.toff[:n], st.tlen[:n]
        self.ids, self.headings, self.docs = st.ids, st.headings, st.docs
        self.extra, self.doc_slots, self.by_title = dict(st.extra), dict(st.doc_slots), dict(st.by_title)
        self.texts, self._fh, self._fh_lock = st.texts_path, None, threading.Lock()
        with contextlib.suppress(OSError):
            if self.texts and os.path.exists(self.texts):
                self._fh = open(self.texts, "rb")
        self.shelf_codes, self.projects = {s: i for i, s in enumerate(shelves)}, [""] + sorted({d[4] for d in self.docs} - {""})
        pcode = {p: i for i, p in enumerate(self.projects)}
        doc_shelf = np.array([self.shelf_codes.get(d[0], -1) for d in self.docs] or [0], dtype=np.int8)
        doc_proj = np.array([pcode[d[4]] for d in self.docs] or [0], dtype=np.int32)
        self.shelf = doc_shelf[self.doc_of] if n else np.zeros(0, dtype=np.int8)
        self.proj = doc_proj[self.doc_of] if n else np.zeros(0, dtype=np.int32)
        self.doc_label = {key: [d[k] if len(d) > k else "" for d in self.docs] for k, key in ((6, "kind"), (7, "source"))}
        self.doc_day = np.array([day_of(d[8] if len(d) > 8 else "") for d in self.docs] or [0], dtype=np.int32)
        if live_sp := [(r, v) for r, v in st.sparse.items() if r < n and self.alive[r]]:
            all_t = np.concatenate([np.asarray(v[0], dtype=np.int64) for _, v in live_sp])
            all_v = np.concatenate([np.asarray(v[1], dtype=np.float32) for _, v in live_sp])
            all_r = np.repeat(np.array([r for r, _ in live_sp], dtype=np.int32), np.array([len(v[0]) for _, v in live_sp], dtype=np.int64))
        else:
            all_t, all_v, all_r = np.zeros(0, dtype=np.int64), np.zeros(0, dtype=np.float32), np.zeros(0, dtype=np.int32)
        order = np.argsort(all_t, kind="stable")
        all_t, self.post_rows, self.post_vals = all_t[order], all_r[order], all_v[order]
        self.terms, self.starts, counts = np.unique(all_t, return_index=True, return_counts=True)
        self.ends, self.live = self.starts + counts, int(self.alive.sum())

    def text(self, r):
        if not self.tlen[r]: return ""
        with self._fh_lock:
            try:
                if self._fh is None: self._fh = open(self.texts, "rb")
                self._fh.seek(int(self.toff[r]))
                return self._fh.read(int(self.tlen[r])).decode("utf-8", "replace")
            except OSError:
                return ""

    def payload(self, r):
        d = self.docs[int(self.doc_of[r])]
        return {"id": self.ids[r], "shelf": d[0], "title": d[1], "heading": self.headings[r], "path": d[2], "rel": d[3],
                "i": int(self.i[r]), "part": int(self.part[r]), "project": d[4], "text": self.text(r),
                **dict(zip(_DOC_KEYS[5:], d[5:])), **self.extra.get(r, {})}

    def slots_of(self, shelf, title):
        return [r for d in self.by_title.get((shelf, title), ()) for r in self.doc_slots.get(d, ())]

    def __del__(self):
        with contextlib.suppress(Exception):
            if self._fh is not None: self._fh.close()

class MemStore(_Ranking):
    needs_sparse = False

    def __init__(self, folder, shelves=None, dtype=DTYPE):
        import numpy as np, rbxvault
        self.np, self.folder, self.shelves, self.dtype = np, folder, tuple(shelves or rbxvault.SHELVES), np.dtype(dtype)
        self.dim, self._gen, self._chain, self._swap = 0, None, [], threading.Lock()
        self._empty(0)
        self._snap = _Snapshot(np, self, self.shelves)

    def close(self):
        if getattr(self, "_tf", None) is not None:
            with contextlib.suppress(OSError): self._tf.close()
            self._tf = None

    def __del__(self):
        with contextlib.suppress(Exception): self.close()

    def _empty(self, dim, cap=0):
        np = self.np
        self.dim, self.n, self.cap, self.dead = dim, 0, cap, 0
        self.dense, self.alive = np.zeros((cap, dim), dtype=self.dtype), np.zeros(cap, dtype=bool)
        self.doc_of, self.i_col, self.part_col, self.tlen = (np.zeros(cap, dtype=np.int32) for _ in range(4))
        self.toff = np.zeros(cap, dtype=np.int64)
        self.ids, self.headings, self.docs, self.texts_path = [], [], [], None
        self.doc_index, self.doc_slots, self.by_title, self.extra, self.sparse, self.slot = {}, {}, {}, {}, {}, {}
        self.close()
        self._tpos, self._new_rows, self._deleted, self._delta_sizes, self._need_compact = 0, [], [], [], False

    def _grow(self, need):
        if need <= self.cap: return
        np, cap = self.np, max(need, int(self.cap * 1.5) + 1024)
        for name in ("dense", "alive", "doc_of", "i_col", "part_col", "toff", "tlen"):
            old = getattr(self, name)
            new = np.zeros((cap,) + old.shape[1:], dtype=old.dtype)
            new[:self.n] = old[:self.n]
            setattr(self, name, new)
        self.cap = cap

    def _doc(self, key):
        if (d := self.doc_index.get(key)) is None:
            d = len(self.docs)
            self.docs.append(key)
            self.doc_index[key] = d
            self.by_title[key[:2]] = self.by_title.get(key[:2], ()) + (d,)
        return d

    def _kill(self, pid):
        if (r := self.slot.pop(pid, None)) is not None:
            self.alive[r] = False
            self.sparse.pop(r, None)
            self.dead += 1

    def _add(self, pid, vec, sp, payload, toff, tlen):
        self._kill(pid)
        self._grow(self.n + 1)
        r = self.n
        self.dense[r], self.alive[r] = vec, True
        d = self._doc(tuple(str(payload.get(k) or "") for k in _DOC_KEYS))
        self.doc_of[r], self.i_col[r], self.part_col[r], self.toff[r], self.tlen[r] = d, int(payload.get("i") or 0), int(payload.get("part") or 0), toff, tlen
        self.ids.append(pid)
        self.headings.append(str(payload.get("heading") or ""))
        if extra := {k: v for k, v in payload.items() if k not in _ROW_KEYS}:
            self.extra[r] = extra
        if sp is not None and len(sp[0]):
            self.sparse[r] = (self.np.asarray(sp[0], dtype=self.np.int64), self.np.asarray(sp[1], dtype=self.np.float32))
        self.doc_slots[d], self.slot[pid], self.n = self.doc_slots.get(d, ()) + (r,), r, self.n + 1
        return r

    def _norm(self, v):
        v = self.np.asarray(v, dtype=self.np.float32)
        n = float(self.np.linalg.norm(v))
        return v / n if n else v

    def _p(self, name): return os.path.join(self.folder, name)

    def _write(self, name, write):
        fd, tmp = tempfile.mkstemp(prefix=".tmp-", dir=self.folder)
        try:
            with os.fdopen(fd, "wb") as f: write(f)
            rbxpaths.replace(tmp, self._p(name))
        except BaseException:
            rbxpaths.rm_quiet(tmp)
            raise

    def _open_texts(self, path, truncate=False):
        self.close()
        self.texts_path, self._tf = path, open(path, "wb" if truncate else "ab")
        self._tpos = self._tf.tell()

    def _put_text(self, text):
        b, off = (text or "").encode("utf-8"), self._tpos
        self._tf.write(b)
        self._tpos += len(b)
        return off, len(b)

    def _row_line(self, r):
        return {"id": self.ids[r], "d": int(self.doc_of[r]), "h": self.headings[r], "i": int(self.i_col[r]),
                "p": int(self.part_col[r]), "t": [int(self.toff[r]), int(self.tlen[r])],
                **({"x": self.extra[r]} if r in self.extra else {}),
                **({"sp": [self.sparse[r][0].tolist(), self.sparse[r][1].tolist()]} if r in self.sparse else {})}

    def _save_rows(self, name, head, rows, docs):
        np = self.np
        dense = self.dense[rows] if len(rows) else np.zeros((0, self.dim), dtype=self.dtype)
        self._write(name + ".npy", lambda f: np.save(f, dense, allow_pickle=False))
        def lines(f):
            f.write((json.dumps(dict(head, count=len(rows), docs=docs), ensure_ascii=False) + "\n").encode())
            for r in rows:
                f.write((json.dumps(self._row_line(r), ensure_ascii=False) + "\n").encode())
        self._write(name + ".jsonl", lines)

    def _files(self, prefix, suffix):
        try: return [f[len(prefix):-len(suffix)] for f in os.listdir(self.folder) if f.startswith(prefix) and f.endswith(suffix)]
        except OSError: return []

    def _cleanup(self):
        keep = ({os.path.basename(self.texts_path)} if self.texts_path else set())
        if self._chain:
            keep |= {"base-%s.%s" % (self._chain[0], e) for e in ("npy", "jsonl")} | {"delta-%s.%s" % (g, e) for g in self._chain[1:] for e in ("npy", "jsonl")}
        with contextlib.suppress(OSError):
            for f in os.listdir(self.folder):
                if f not in keep and (f.startswith(("base-", "delta-", "texts-", ".tmp-")) or f in ("index.npz", "payloads.jsonl", "meta.json", ".lock")):
                    rbxpaths.rm_quiet(self._p(f))
        shutil.rmtree(self._p("collection"), ignore_errors=True)

    def _compact(self, gen):
        np = self.np
        live = np.flatnonzero(self.alive[:self.n])
        old_texts, dense = self.texts_path, self.dense[live].copy()
        cols = {c: getattr(self, c)[live].copy() for c in ("doc_of", "i_col", "part_col", "toff", "tlen")}
        ids, heads = [self.ids[r] for r in live], [self.headings[r] for r in live]
        extra = {k: self.extra[r] for k, r in enumerate(live) if r in self.extra}
        sparse = {k: self.sparse[r] for k, r in enumerate(live) if r in self.sparse}
        used = sorted({int(d) for d in cols["doc_of"]})
        remap, docs = {d: k for k, d in enumerate(used)}, [self.docs[d] for d in used]
        if self._tf is not None: self._tf.flush()
        newt, src = self._p("texts-%s.bin" % gen), (open(old_texts, "rb") if old_texts and os.path.exists(old_texts) else None)
        try:
            with open(newt, "wb") as out:
                pos = 0
                for k in range(len(live)):
                    n_bytes, b = int(cols["tlen"][k]), b""
                    if n_bytes and src is not None:
                        src.seek(int(cols["toff"][k]))
                        b = src.read(n_bytes)
                    out.write(b)
                    cols["toff"][k], cols["tlen"][k], pos = pos, len(b), pos + len(b)
        finally:
            if src is not None: src.close()
        n = len(live)
        self._empty(self.dim, cap=max(n, 1024))
        self.dense[:n], self.alive[:n], self.doc_of[:n] = dense, True, np.array([remap[int(d)] for d in cols["doc_of"]], dtype=np.int32)
        self.i_col[:n], self.part_col[:n], self.toff[:n], self.tlen[:n] = cols["i_col"], cols["part_col"], cols["toff"], cols["tlen"]
        self.ids, self.headings, self.extra, self.sparse, self.n = ids, heads, extra, sparse, n
        for key in docs: self._doc(key)
        ds = {}
        for r, d in enumerate(self.doc_of[:n].tolist()): ds.setdefault(d, []).append(r)
        self.doc_slots, self.slot = {d: tuple(v) for d, v in ds.items()}, {pid: r for r, pid in enumerate(ids)}
        self._open_texts(newt)
        self._save_rows("base-%s" % gen, {"generation": gen, "dim": self.dim, "dtype": str(self.dtype), "texts": os.path.basename(newt)},
                        list(range(n)), [list(d) for d in self.docs])
        self._chain = [gen]

    def reset(self, dim):
        with self._swap:
            self._snap = _Snapshot(self.np, _Empty(self.np, dim, self.dtype), self.shelves)
        self._empty(dim)
        self._gen, self._chain = None, []
        os.makedirs(self.folder, exist_ok=True)
        self._cleanup()
        gen = uuid.uuid4().hex
        self._open_texts(self._p("texts-%s.bin" % gen), truncate=True)
        self._save_rows("base-%s" % gen, {"generation": gen, "dim": dim, "dtype": str(self.dtype), "texts": os.path.basename(self.texts_path)}, [], [])
        self._chain, self._gen = [gen], gen

    def upsert(self, points):
        for pid, dense, sp, payload in points:
            off, n = self._put_text(payload.get("text", ""))
            if pid in self.slot: self._deleted.append(pid)
            vec = self._norm(dense)
            if self.dim and len(vec) != self.dim:
                raise ValueError("a %d-number vector in a %d-number index" % (len(vec), self.dim))
            self._new_rows.append(self._add(pid, vec.astype(self.dtype), sp, payload, off, n))

    def delete(self, ids):
        for pid in ids:
            if pid in self.slot:
                self._deleted.append(pid)
                self._kill(pid)

    def repath(self, mapping):
        if not mapping: return 0
        changed, new_docs = 0, []
        for d in self.docs:
            new_p = mapping.get(d[2])
            if new_p is not None and new_p != d[2]:
                new_docs.append((d[0], d[1], new_p, new_p if d[3] in mapping else d[3]) + d[4:])
                changed += 1
            else:
                new_docs.append(d)
        if changed:
            self.docs, self.doc_index, self._need_compact = new_docs, {d: i for i, d in enumerate(new_docs)}, True
        return changed

    def commit(self):
        if self._tf is None: self.reset(self.dim)
        self._cleanup()
        self._tf.flush()
        gen = uuid.uuid4().hex
        base_rows, delta_rows = self.n - self.dead - len(self._new_rows), sum(self._delta_sizes) + len(self._new_rows)
        if self._need_compact or len(self._chain) > MAX_DELTAS or self.dead > COMPACT_DEAD * max(self.n, 1) or delta_rows > max(base_rows, 4096):
            self._compact(gen)
            self._need_compact = False
        else:
            rows = [r for r in self._new_rows if self.alive[r]]
            docs = sorted({int(self.doc_of[r]) for r in rows})
            self._save_rows("delta-%s" % gen, {"generation": gen, "parent": self._gen, "delete": self._deleted, "dim": self.dim},
                            rows, {str(d): list(self.docs[d]) for d in docs})
            self._chain.append(gen)
            self._delta_sizes.append(len(rows))
        self._new_rows, self._deleted = [], []
        snap = _Snapshot(self.np, self, self.shelves)
        with self._swap: self._snap = snap
        self._gen = gen
        return gen

    def _head(self, name):
        try:
            with open(self._p(name), encoding="utf-8") as f: return json.loads(f.readline())
        except (OSError, ValueError):
            return None

    def open(self, manifest):
        want = (manifest or {}).get("generation")
        if not want: return False
        if want == self._gen: return True
        children = {}
        for g in self._files("delta-", ".jsonl"):
            if (h := self._head("delta-%s.jsonl" % g)) and h.get("generation") == g:
                children.setdefault(h.get("parent"), []).append(g)
        for base in self._files("base-", ".jsonl"):
            chain, cur, seen = [base], base, {base}
            while cur != want and (found := next((g for g in children.get(cur, []) if g not in seen and self._leads_to(g, want, children)), None)) is not None:
                cur = found
                chain.append(cur)
                seen.add(cur)
            if cur == want:
                with contextlib.suppress(OSError, ValueError, KeyError, IndexError, TypeError):
                    if self._load(chain): return True
        return False

    def _leads_to(self, g, want, children):
        stack, visited = [g], set()
        while stack:
            cur = stack.pop()
            if cur == want: return True
            if cur not in visited:
                visited.add(cur)
                stack.extend(c for c in children.get(cur, ()) if c not in visited)
        return False

    def _apply(self, name, docmap_from_head):
        dense = self.np.load(self._p(name + ".npy"), mmap_mode="r", allow_pickle=False)
        try:
            with open(self._p(name + ".jsonl"), encoding="utf-8") as f:
                head = json.loads(f.readline())
                if head.get("count") != len(dense) or (len(dense) and dense.shape[1] != self.dim):
                    raise ValueError("a torn or mismatched file: %s" % name)
                for pid in head.get("delete") or (): self._kill(pid)
                docmap, k = docmap_from_head(head), 0
                for line in f:
                    if not line.strip(): continue
                    row = json.loads(line)
                    payload = dict(zip(_DOC_KEYS, docmap[row["d"]]), heading=row["h"], i=row["i"], part=row["p"], **(row.get("x") or {}))
                    sp = row.get("sp")
                    self._add(row["id"], dense[k], (sp[0], sp[1]) if sp else None, payload, row["t"][0], row["t"][1])
                    k += 1
                if k != len(dense): raise ValueError("a torn file: %s" % name)
        finally:
            del dense
        return head, k

    def _load(self, chain):
        head = self._head("base-%s.jsonl" % chain[0])
        if not head or not os.path.exists(self._p(head.get("texts") or "-")): return False
        texts = self._p(head["texts"])
        self.close()
        self.dtype = self.np.dtype(head.get("dtype") or DTYPE)
        rows = int(head.get("count") or 0) + sum(int((self._head("delta-%s.jsonl" % g) or {}).get("count") or 0) for g in chain[1:])
        self._empty(int(head["dim"]), cap=rows + 1024)
        self._apply("base-%s" % chain[0], lambda h: {k: tuple(d) for k, d in enumerate(h["docs"])})
        self._delta_sizes = [self._apply("delta-%s" % g, lambda h: {int(k): tuple(v) for k, v in (h.get("docs") or {}).items()})[1] for g in chain[1:]]
        self.dead = self.n - len(self.slot)
        self._open_texts(texts)
        self._chain, self._gen = list(chain), chain[-1]
        snap = _Snapshot(self.np, self, self.shelves)
        with self._swap: self._snap = snap
        return True

    def _mask(self, s, flt):
        np, mask = self.np, s.alive.copy()
        if flt.get("shelves") is not None:
            mask &= np.isin(s.shelf, np.array([s.shelf_codes[x] for x in flt["shelves"] if x in s.shelf_codes], dtype=np.int8))
        project, shared, game = flt.get("project"), s.proj == 0, flt.get("game")
        mine = (s.proj == s.projects.index(project)) if project and project in s.projects else None
        mask &= (mine if mine is not None else np.zeros(s.n, dtype=bool)) if game == "this" else (shared | mine if (mine is not None and game != "general") else shared)
        if s.n and any(flt.get(k) for k in LABEL_FIELDS + ("since",)):
            ok = np.ones(len(s.docs) or 1, dtype=bool)
            for key in LABEL_FIELDS:
                if flt.get(key):
                    want = set(flt[key])
                    ok &= np.array([v in want for v in s.doc_label[key]] or [False], dtype=bool)
            if flt.get("since"): ok &= s.doc_day >= int(flt["since"])
            mask &= ok[s.doc_of]
        if project and flt.get("hide_team"):
            for t in flt["hide_team"]:
                for d in s.by_title.get(("team", t), ()):
                    if s.docs[d][4] == "" and (rows := list(s.doc_slots.get(d, ()))):
                        mask[rows] = False
        return mask

    def search(self, dense, sparse, flt):
        s = self._snap
        if not s.n or not (mask := self._mask(s, flt)).any(): return []
        q = self._norm(dense)
        return [s.payload(r) for r in _fuse((
            self._top(self._sims(s, q), mask, PREFETCH) if len(q) == s.dense.shape[1] else [],
            self._sparse_top(s, sparse, mask, PREFETCH),
        ))]

    def rankings(self, dense, sparse, flt, keys=(), limit=PREFETCH):
        s = self._snap
        if not s.n or not (mask := self._mask(s, flt)).any(): return [], [], []
        q = self._norm(dense)
        sims = self._sims(s, q) if len(q) == s.dense.shape[1] else None
        dense_top = self._top(sims, mask, limit) if sims is not None else []
        sparse_top = self._sparse_top(s, sparse, mask, limit) if len(sparse[0]) else []
        kw, seen = [], set()
        for key in keys:
            rows = [r for r in s.slots_of(key[0], key[1]) if mask[r] and (key[2] is None or s.i[r] == key[2])]
            if rows and (best := (max(rows, key=lambda r: sims[r]) if sims is not None else rows[0])) not in seen:
                seen.add(best)
                kw.append(best)
        return [[s.payload(r) for r in x] for x in (dense_top, sparse_top, kw)]

    def best_parts(self, dense, flt, keys):
        s = self._snap
        if not s.n or not keys or len(q := self._norm(dense)) != s.dense.shape[1]: return {}
        mask, out = self._mask(s, flt), {}
        for key in keys:
            if rows := [r for r in s.slots_of(key[0], key[1]) if mask[r] and (key[2] is None or s.i[r] == key[2])]:
                sims = s.dense[rows].astype(self.np.float32) @ q
                j = int(self.np.argmax(sims))
                out[tuple(key)] = (float(sims[j]), s.payload(rows[j]))
        return out

    def count_path(self, path):
        s = self._snap
        return sum(1 for d, key in enumerate(s.docs) if key[2] == path for r in s.doc_slots.get(d, ()) if s.alive[r])

class _Empty:
    def __init__(self, np, dim, dtype):
        self.n, self.texts_path = 0, None
        self.dense, self.alive = np.zeros((0, dim), dtype=dtype), np.zeros(0, dtype=bool)
        self.doc_of = self.i_col = self.part_col = self.tlen = np.zeros(0, dtype=np.int32)
        self.toff, self.ids, self.headings, self.docs = np.zeros(0, dtype=np.int64), [], [], []
        self.extra, self.doc_slots, self.by_title, self.sparse = {}, {}, {}, {}


class _SqliteSnap:
    """Immutable in-memory matrix view built lazily from SqliteStore for fast vectorized ranking."""

    def __init__(self, np, dim, dtype, rows, shelves):
        self.n, self.dim = len(rows), dim
        self.shelf_codes = {s: i for i, s in enumerate(shelves)}
        self.ids, self.payloads, self.by_title = [], [], {}
        self.i = np.zeros(self.n, dtype=np.int32)
        self.shelf = np.full(self.n, -1, dtype=np.int8)
        self.day = np.zeros(self.n, dtype=np.int32)
        self.kind, self.source, self.project_vals = [], [], []
        dense_parts, sparse_rows = [], []

        for idx, row in enumerate(rows):
            (pid, shelf, title, heading, path, rel, project, game, kind, source, date, day,
             sec_i, part, text, extra_json, dense_blob, sp_idx_blob, sp_val_blob) = row
            i_val = int(sec_i)
            self.ids.append(pid)
            self.payloads.append(_payload(pid, shelf, title, heading, path, rel, project, game, kind, source,
                                          date, i_val, part, text, extra_json))
            self.by_title.setdefault((shelf, title), []).append(idx)
            self.i[idx] = i_val
            self.shelf[idx] = self.shelf_codes.get(shelf, -1)
            self.day[idx] = int(day)
            self.kind.append(kind)
            self.source.append(source)
            self.project_vals.append(project)
            dense_parts.append(np.frombuffer(dense_blob, dtype=dtype))
            if sp_idx_blob and sp_val_blob:
                sparse_rows.append((idx, np.frombuffer(sp_idx_blob, dtype=np.int64), np.frombuffer(sp_val_blob, dtype=np.float32)))

        self.projects = [""] + sorted(set(self.project_vals) - {""})
        pcode = {p: i for i, p in enumerate(self.projects)}
        self.proj = np.array([pcode[p] for p in self.project_vals], dtype=np.int32) if self.n else np.zeros(0, dtype=np.int32)
        self.dense = np.vstack(dense_parts) if dense_parts else np.zeros((0, dim), dtype=dtype)
        self.alive = np.ones(self.n, dtype=bool)
        self.live = self.n

        if sparse_rows:
            all_t = np.concatenate([t for _, t, _ in sparse_rows])
            all_v = np.concatenate([v for _, _, v in sparse_rows])
            all_r = np.repeat(
                np.array([r for r, _, _ in sparse_rows], dtype=np.int32),
                np.array([len(t) for _, t, _ in sparse_rows], dtype=np.int64),
            )
            order = np.argsort(all_t, kind="stable")
            all_t, self.post_rows, self.post_vals = all_t[order], all_r[order], all_v[order]
            self.terms, self.starts, counts = np.unique(all_t, return_index=True, return_counts=True)
            self.ends = self.starts + counts
        else:
            self.terms = np.zeros(0, dtype=np.int64)
            self.starts = self.ends = np.zeros(0, dtype=np.int64)
            self.post_rows = np.zeros(0, dtype=np.int32)
            self.post_vals = np.zeros(0, dtype=np.float32)


class SqliteStore(_Ranking):
    """Single-file SQLite knowledge index (`knowledge.db`) with dense/sparse vectors + FTS5 full-text search."""
    needs_sparse = False

    def __init__(self, folder, shelves=None, dtype=DTYPE, filename="knowledge.db"):
        import numpy as np, rbxvault
        self.np = np
        self.folder = folder
        self.db_path = os.path.join(folder, filename)
        self.shelves = tuple(shelves or rbxvault.SHELVES)
        self.dtype = np.dtype(dtype)
        self.dim = 0
        self._gen = None
        self._lock = threading.RLock()
        self._conn = None
        self._snap = None
        self._dirty = True

    def _connect(self):
        if self._conn is not None:
            return self._conn
        os.makedirs(self.folder, exist_ok=True)
        conn = sqlite3.connect(self.db_path, timeout=10.0, check_same_thread=False)
        conn.execute("PRAGMA journal_mode = WAL")
        conn.execute("PRAGMA synchronous = NORMAL")
        conn.execute("PRAGMA temp_store = MEMORY")
        conn.execute("PRAGMA cache_size = -16000")
        conn.execute("PRAGMA mmap_size = 67108864")
        conn.executescript(
            """
            CREATE TABLE IF NOT EXISTS meta (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS points (
                id TEXT PRIMARY KEY,
                shelf TEXT NOT NULL,
                title TEXT NOT NULL,
                heading TEXT NOT NULL,
                path TEXT NOT NULL,
                rel TEXT NOT NULL,
                project TEXT NOT NULL,
                game TEXT NOT NULL,
                kind TEXT NOT NULL,
                source TEXT NOT NULL,
                date TEXT NOT NULL,
                day INTEGER NOT NULL,
                i INTEGER NOT NULL,
                part INTEGER NOT NULL,
                text TEXT NOT NULL,
                extra_json TEXT NOT NULL,
                dense BLOB NOT NULL,
                sparse_idx BLOB,
                sparse_val BLOB
            );
            CREATE INDEX IF NOT EXISTS idx_points_shelf_proj ON points(shelf, project);
            CREATE INDEX IF NOT EXISTS idx_points_path ON points(path);
            CREATE INDEX IF NOT EXISTS idx_points_title ON points(shelf, title);
            CREATE INDEX IF NOT EXISTS idx_points_day ON points(day);
            CREATE VIRTUAL TABLE IF NOT EXISTS points_fts USING fts5(
                id UNINDEXED,
                title,
                heading,
                text,
                tokenize = 'unicode61'
            );
            """
        )
        conn.commit()
        self._conn = conn
        return conn

    def close(self):
        with self._lock:
            if self._conn is not None:
                with contextlib.suppress(Exception):
                    self._conn.close()
                self._conn = None

    def __del__(self):
        with contextlib.suppress(Exception):
            self.close()

    def _norm(self, v):
        np = self.np
        arr = np.asarray(v, dtype=np.float32)
        n = float(np.linalg.norm(arr))
        return arr / n if n else arr

    def open(self, manifest):
        with self._lock:
            if not os.path.isfile(self.db_path):
                return False
            try:
                conn = self._connect()
                meta = dict(conn.execute("SELECT key, value FROM meta").fetchall())
                dim = int(meta.get("dim") or 0)
                gen = meta.get("generation")
                dtype_name = meta.get("dtype") or str(self.dtype)
            except (sqlite3.Error, ValueError):
                return False
            if dim <= 0:
                return False
            want_gen = (manifest or {}).get("generation") if isinstance(manifest, dict) else None
            if want_gen and gen != want_gen:
                return False
            self.dim = dim
            self._gen = gen
            self.dtype = self.np.dtype(dtype_name)
            self._dirty = True
            self._ensure_snap()
            return True

    def reset(self, dim):
        with self._lock:
            conn = self._connect()
            self.dim = int(dim)
            self._gen = uuid.uuid4().hex[:12]
            with conn:
                conn.execute("DELETE FROM points")
                conn.execute("DELETE FROM points_fts")
                conn.executemany(
                    "INSERT OR REPLACE INTO meta(key, value) VALUES (?, ?)",
                    [("dim", str(self.dim)), ("dtype", str(self.dtype)), ("generation", self._gen), ("version", "1")],
                )
            self._dirty = True
            self._ensure_snap()

    def upsert(self, points):
        if not points:
            return
        np = self.np
        rows, fts_ids, fts_rows = [], [], []
        for pid, dense, sp, payload in points:
            pid = str(pid)
            vec = self._norm(dense).astype(self.dtype)
            dense_blob = vec.tobytes()
            sp_idx_blob = sp_val_blob = None
            if sp is not None and len(sp[0]):
                sp_idx_blob = np.asarray(sp[0], dtype=np.int64).tobytes()
                sp_val_blob = np.asarray(sp[1], dtype=np.float32).tobytes()
            extra = {k: v for k, v in payload.items() if k not in _ROW_KEYS}
            extra_json = json.dumps(extra, ensure_ascii=False) if extra else "{}"
            date_s = str(payload.get("date") or "")
            title = str(payload.get("title") or "")
            heading = str(payload.get("heading") or "")
            text = str(payload.get("text") or "")
            rows.append((
                pid,
                str(payload.get("shelf") or ""),
                title,
                heading,
                str(payload.get("path") or ""),
                str(payload.get("rel") or ""),
                str(payload.get("project") or ""),
                str(payload.get("game") or ""),
                str(payload.get("kind") or ""),
                str(payload.get("source") or ""),
                date_s,
                day_of(date_s),
                int(payload.get("i") or 0),
                int(payload.get("part") or 0),
                text,
                extra_json,
                sqlite3.Binary(dense_blob),
                sqlite3.Binary(sp_idx_blob) if sp_idx_blob is not None else None,
                sqlite3.Binary(sp_val_blob) if sp_val_blob is not None else None,
            ))
            fts_ids.append((pid,))
            fts_rows.append((pid, title, heading, text))

        with self._lock:
            conn = self._connect()
            with conn:
                conn.executemany(
                    """
                    INSERT OR REPLACE INTO points (
                        id, shelf, title, heading, path, rel, project, game, kind, source,
                        date, day, i, part, text, extra_json, dense, sparse_idx, sparse_val
                    ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
                    """,
                    rows,
                )
                conn.executemany("DELETE FROM points_fts WHERE id = ?", fts_ids)
                conn.executemany("INSERT INTO points_fts (id, title, heading, text) VALUES (?, ?, ?, ?)", fts_rows)
            self._dirty = True

    def delete(self, ids):
        ids = [str(i) for i in ids]
        if not ids:
            return
        with self._lock:
            conn = self._connect()
            with conn:
                for n in range(0, len(ids), 400):
                    chunk = ids[n:n + 400]
                    q = ",".join("?" for _ in chunk)
                    conn.execute(f"DELETE FROM points WHERE id IN ({q})", chunk)
                    conn.execute(f"DELETE FROM points_fts WHERE id IN ({q})", chunk)
            self._dirty = True

    def repath(self, mapping):
        if not mapping:
            return 0
        changed = 0
        with self._lock:
            conn = self._connect()
            with conn:
                for old_p, new_p in mapping.items():
                    if old_p != new_p:
                        cur = conn.execute("UPDATE points SET path = ? WHERE path = ?", (new_p, old_p))
                        if cur.rowcount:
                            changed += 1
            if changed:
                self._dirty = True
        return changed

    def commit(self):
        with self._lock:
            conn = self._connect()
            self._gen = uuid.uuid4().hex[:12]
            with conn:
                conn.execute("INSERT OR REPLACE INTO meta(key, value) VALUES ('generation', ?)", (self._gen,))
            self._dirty = True
            self._ensure_snap()
            return self._gen

    def _ensure_snap(self):
        if not self._dirty and self._snap is not None:
            return self._snap
        conn = self._connect()
        rows = conn.execute(
            """
            SELECT id, shelf, title, heading, path, rel, project, game, kind, source,
                   date, day, i, part, text, extra_json, dense, sparse_idx, sparse_val
            FROM points
            """
        ).fetchall()
        self._snap = _SqliteSnap(self.np, self.dim, self.dtype, rows, self.shelves)
        self._dirty = False
        return self._snap

    def _mask(self, s, flt):
        np, mask = self.np, s.alive.copy()
        if flt.get("shelves") is not None:
            mask &= np.isin(s.shelf, np.array([s.shelf_codes[x] for x in flt["shelves"] if x in s.shelf_codes], dtype=np.int8))
        project, shared, game = flt.get("project"), s.proj == 0, flt.get("game")
        mine = (s.proj == s.projects.index(project)) if project and project in s.projects else None
        mask &= (mine if mine is not None else np.zeros(s.n, dtype=bool)) if game == "this" else (shared | mine if (mine is not None and game != "general") else shared)
        if s.n:
            for key in LABEL_FIELDS:
                if flt.get(key):
                    want = set(flt[key])
                    vals = s.kind if key == "kind" else s.source
                    mask &= np.array([v in want for v in vals], dtype=bool)
            if flt.get("since"):
                mask &= s.day >= int(flt["since"])
        if project and flt.get("hide_team"):
            for t in flt["hide_team"]:
                for idx in s.by_title.get(("team", t), ()):
                    if s.project_vals[idx] == "":
                        mask[idx] = False
        return mask

    def search(self, dense, sparse, flt):
        with self._lock:
            s = self._ensure_snap()
        if not s.n or not (mask := self._mask(s, flt)).any():
            return []
        q = self._norm(dense)
        return [s.payloads[r] for r in _fuse((
            self._top(self._sims(s, q), mask, PREFETCH) if len(q) == s.dense.shape[1] else [],
            self._sparse_top(s, sparse, mask, PREFETCH),
        ))]

    def rankings(self, dense, sparse, flt, keys=(), limit=PREFETCH):
        with self._lock:
            s = self._ensure_snap()
        if not s.n or not (mask := self._mask(s, flt)).any():
            return [], [], []
        q = self._norm(dense)
        sims = self._sims(s, q) if len(q) == s.dense.shape[1] else None
        dense_top = self._top(sims, mask, limit) if sims is not None else []
        sparse_top = self._sparse_top(s, sparse, mask, limit) if len(sparse[0]) else []
        kw, seen = [], set()
        for key in keys:
            rows = [r for r in s.by_title.get((key[0], key[1]), ()) if mask[r] and (key[2] is None or s.i[r] == key[2])]
            if rows and (best := (max(rows, key=lambda r: sims[r]) if sims is not None else rows[0])) not in seen:
                seen.add(best)
                kw.append(best)
        return [[s.payloads[r] for r in x] for x in (dense_top, sparse_top, kw)]

    def best_parts(self, dense, flt, keys):
        with self._lock:
            s = self._ensure_snap()
        if not s.n or not keys or len(q := self._norm(dense)) != s.dense.shape[1]:
            return {}
        mask, out = self._mask(s, flt), {}
        for key in keys:
            if rows := [r for r in s.by_title.get((key[0], key[1]), ()) if mask[r] and (key[2] is None or s.i[r] == key[2])]:
                sims = s.dense[rows].astype(self.np.float32) @ q
                j = int(self.np.argmax(sims))
                out[tuple(key)] = (float(sims[j]), s.payloads[rows[j]])
        return out

    def fts_search(self, query, flt=None, limit=PREFETCH):
        """Native SQLite FTS5 BM25 keyword search over indexed chunks."""
        terms = [t.replace('"', '""') for t in str(query or "").split() if t.strip()]
        if not terms:
            return []
        fts_q = " OR ".join(f'"{t}"' for t in terms)
        where, params = ["points_fts MATCH ?"], [fts_q]
        flt = flt or {}
        if flt.get("shelves") is not None:
            shelves = list(flt["shelves"])
            if not shelves:
                return []
            where.append("p.shelf IN (%s)" % ",".join("?" for _ in shelves))
            params.extend(shelves)
        project, game = flt.get("project"), flt.get("game")
        if project and game == "this":
            where.append("p.project = ?")
            params.append(project)
        elif project and game != "general":
            where.append("p.project IN ('', ?)")
            params.append(project)
        else:
            where.append("p.project = ?")
            params.append("\x00" if game == "this" else "")
        for key in LABEL_FIELDS:
            if flt.get(key):
                vals = list(flt[key])
                where.append(f"p.{key} IN (%s)" % ",".join("?" for _ in vals))
                params.extend(vals)
        if flt.get("since"):
            where.append("p.day >= ?")
            params.append(int(flt["since"]))
        params.append(int(limit))
        sql = (
            "SELECT p.id, p.shelf, p.title, p.heading, p.path, p.rel, p.project, p.game, "
            "p.kind, p.source, p.date, p.i, p.part, p.text, p.extra_json "
            "FROM points_fts f JOIN points p ON p.id = f.id "
            f"WHERE {' AND '.join(where)} "
            "ORDER BY bm25(points_fts, 0.0, 2.0, 1.5, 1.0) ASC LIMIT ?"
        )
        with self._lock:
            conn = self._connect()
            rows = conn.execute(sql, params).fetchall()
        return [_payload(pid, shelf, title, heading, path, rel, proj, gm, kind, source, date_s, sec_i, part, text, extra_json)
                for (pid, shelf, title, heading, path, rel, proj, gm, kind, source, date_s, sec_i, part, text, extra_json) in rows]

    def count_path(self, path):
        with self._lock:
            conn = self._connect()
            row = conn.execute("SELECT count(*) FROM points WHERE path = ?", (path,)).fetchone()
            return int(row[0]) if row else 0
