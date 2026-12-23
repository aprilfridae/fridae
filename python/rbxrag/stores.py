"""Point stores for the knowledge index: QdrantHttpStore (a Qdrant server) and SqliteStore (one SQLite file with vectors and FTS5)."""
import contextlib, json, math, os, sqlite3, threading, uuid

LABEL_FIELDS = ("kind", "source")
PREFETCH, FUSED, RRF_K = 40, 30, 2
DTYPE, BLOCK = "float16", 16384
# what a stored row says of itself, in the order every store returns it in
TEXT_FIELDS = ("id", "shelf", "title", "heading", "path", "rel", "project", "game", "kind", "source", "date")
FIELDS = TEXT_FIELDS + ("i", "part", "text")
COLUMNS = ", ".join(FIELDS + ("extra_json", "day", "dense", "sparse_idx", "sparse_val"))

def day_of(date):
    d = str(date or "").replace("-", "")[:8]
    return int(d) if len(d) == 8 and d.isdigit() else 0

def _payload(row):
    """A row of FIELDS and extra_json as the payload dict every store returns."""
    return {**dict(zip(FIELDS, row)), **json.loads(row[len(FIELDS)] or "{}")}

def _fuse(rankings):
    """Reciprocal-rank fusion of ranked row lists, best first."""
    fused = {}
    for ranking in rankings:
        for pos, row in enumerate(ranking):
            fused[row] = fused.get(row, 0.0) + 1.0 / (pos + RRF_K)
    return sorted(fused, key=lambda r: -fused[r])[:FUSED]

def _match(key, value):
    return {"key": key, "match": {"value": value}}

def _any_of(key, values):
    return {"key": key, "match": {"any": list(values)}}

def _sparse(sp):
    return {"indices": [int(i) for i in sp[0]], "values": [float(v) for v in sp[1]]}

class QdrantHttpStore:
    """Zero-dependency HTTP REST client for a Qdrant server."""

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
            if self._conn is not None:
                with contextlib.suppress(Exception):
                    self._conn.close()
                self._conn = None

    def _req(self, method, path, body=None):
        import http.client
        headers = {"Accept": "application/json", "Connection": "keep-alive"}
        if self._api_key:
            headers["api-key"] = self._api_key
        data = None
        if body is not None:
            data = json.dumps(body, separators=(",", ":")).encode("utf-8")
            headers["Content-Type"] = "application/json"
        with self._db:
            for attempt in range(2):
                conn = self._connect()
                try:
                    conn.request(method, self._base_path + path, body=data, headers=headers)
                    resp = conn.getresponse()
                    raw = resp.read()
                    if resp.status >= 400:
                        raise RuntimeError("Qdrant HTTP %d on %s %s: %s" % (resp.status, method, path, raw[:240].decode("utf-8", "replace")))
                    return json.loads(raw) if raw else {}
                except (http.client.HTTPException, OSError):
                    self.close()
                    if attempt == 1:
                        raise

    def _call(self, method, tail="", body=None):
        """A request about this collection; its result."""
        return self._req(method, "/collections/%s%s" % (self.collection, tail), body).get("result")

    def ping(self):
        return self._req("GET", "/collections")

    def open(self, manifest):
        return bool((self._call("GET", "/exists") or {}).get("exists"))

    def reset(self, dim):
        with self._db:
            if self.open(None):
                self._call("DELETE")
            self._call("PUT", body={
                "vectors": {"dense": {"size": int(dim), "distance": "Cosine"}},
                "sparse_vectors": {"sparse": {"modifier": "idf"}},
            })
            for key, kind in [(k, "keyword") for k in ("shelf", "project", "path", "title") + LABEL_FIELDS] + [("day", "integer")]:
                self._call("PUT", "/index?wait=true", {"field_name": key, "field_schema": kind})

    def upsert(self, points):
        structs = [{
            "id": pid,
            "payload": dict(payload, day=day_of(payload.get("date"))),
            "vector": {"dense": [float(x) for x in dense], "sparse": _sparse(sp)},
        } for pid, dense, sp, payload in points]
        if structs:
            self._call("PUT", "/points?wait=true", {"points": structs})

    def delete(self, ids):
        ids = list(ids)
        with self._db:
            for n in range(0, len(ids), 512):
                self._call("POST", "/points/delete?wait=true", {"points": ids[n:n + 512]})

    def repath(self, mapping):
        moved = [(old, new) for old, new in (mapping or {}).items() if old != new]
        with self._db:
            for old, new in moved:
                self._call("POST", "/points/payload?wait=true", {"payload": {"path": new}, "filter": {"must": [_match("path", old)]}})
        return len(moved)

    def commit(self):
        return None

    @staticmethod
    def _filter(flt):
        must = []
        if flt.get("shelves") is not None:
            must.append(_any_of("shelf", flt["shelves"]))
        project, game = flt.get("project"), flt.get("game")
        if project and game == "this":
            must.append(_match("project", project))
        elif project and game != "general":
            must.append({"should": [_match("project", ""), _match("project", project)]})
        else:
            must.append(_match("project", "\x00" if game == "this" else ""))
        must += [_any_of(key, flt[key]) for key in LABEL_FIELDS if flt.get(key)]
        if flt.get("since"):
            must.append({"key": "day", "range": {"gte": int(flt["since"])}})
        out = {"must": must}
        if project and flt.get("hide_team"):
            out["must_not"] = [{"must": [_match("shelf", "team"), _match("project", ""), _any_of("title", flt["hide_team"])]}]
        return out

    def _points(self, tail, body):
        res = self._call("POST", "/points/" + tail, dict(body, with_payload=True))
        points = res.get("points") if isinstance(res, dict) else res
        return [p for p in points if p.get("payload")] if isinstance(points, list) else []

    def search(self, dense, sparse, flt):
        f = self._filter(flt)
        prefetch = [{"query": [float(x) for x in dense], "using": "dense", "limit": PREFETCH, "filter": f}]
        if len(sparse[0]):
            prefetch.append({"query": _sparse(sparse), "using": "sparse", "limit": PREFETCH, "filter": f})
        return [p["payload"] for p in self._points("query", {"prefetch": prefetch, "query": {"fusion": "rrf"}, "limit": FUSED})]

    def rankings(self, dense, sparse, flt, keys=(), limit=PREFETCH):
        f, dense = self._filter(flt), [float(x) for x in dense]
        top = lambda query, using: [p["payload"] for p in self._points("query", {"query": query, "using": using, "filter": f, "limit": int(limit)})]
        dense_top, sparse_top = top(dense, "dense"), top(_sparse(sparse), "sparse") if len(sparse[0]) else []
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
        dense = [float(x) for x in dense]
        qn, best = math.sqrt(sum(x * x for x in dense)) or 1.0, {}
        for p in self._points("scroll", {"filter": {"must": [f, _any_of("title", titles)]}, "limit": 4096, "with_vector": ["dense"]}):
            pay, vec = p["payload"], p.get("vector")
            vec = vec.get("dense") if isinstance(vec, dict) else vec
            if not vec:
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
        return int((self._call("POST", "/points/count", {"filter": {"must": [_match("path", path)]}, "exact": True}) or {}).get("count", 0))


class _Snapshot:
    """The whole index as arrays for vectorized ranking; made again after a change."""

    def __init__(self, np, dim, dtype, rows, shelves):
        self.n, self.payloads, self.by_title = len(rows), [_payload(row) for row in rows], {}
        for r, p in enumerate(self.payloads):
            self.by_title.setdefault((p["shelf"], p["title"]), []).append(r)
        column = lambda values, kind: np.array(values, dtype=kind)
        self.shelf_codes = {s: i for i, s in enumerate(shelves)}
        self.projects = [""] + sorted({p["project"] for p in self.payloads} - {""})
        codes = {p: i for i, p in enumerate(self.projects)}
        self.shelf = column([self.shelf_codes.get(p["shelf"], -1) for p in self.payloads], np.int8)
        self.proj = column([codes[p["project"]] for p in self.payloads], np.int32)
        self.i = column([p["i"] for p in self.payloads], np.int32)
        *_, days, dense, terms, weights = zip(*rows) if rows else ((),) * 4
        self.day = column(days, np.int32)
        self.dense = np.vstack([np.frombuffer(b, dtype=dtype) for b in dense]) if rows else np.zeros((0, dim), dtype=dtype)
        # every sparse term's rows and weights lie together: terms[k] has post_rows[starts[k]:ends[k]]
        sparse = [(r, np.frombuffer(t, dtype=np.int64), np.frombuffer(w, dtype=np.float32)) for r, (t, w) in enumerate(zip(terms, weights)) if t and w]
        joined = lambda parts, kind: np.concatenate([column([], kind), *parts])
        all_t = joined([t for _, t, _ in sparse], np.int64)
        order = np.argsort(all_t, kind="stable")
        self.post_rows = joined([np.full(len(t), r, dtype=np.int32) for r, t, _ in sparse], np.int32)[order]
        self.post_vals = joined([w for _, _, w in sparse], np.float32)[order]
        self.terms, self.starts, counts = np.unique(all_t[order], return_index=True, return_counts=True)
        self.ends = self.starts + counts


class SqliteStore:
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

    @contextlib.contextmanager
    def _change(self):
        """One transaction, after which the snapshot is out of date."""
        with self._lock, self._connect() as conn:
            yield conn
            self._snap = None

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
                meta = dict(self._connect().execute("SELECT key, value FROM meta").fetchall())
                dim = int(meta.get("dim") or 0)
            except (sqlite3.Error, ValueError):
                return False
            want = manifest.get("generation") if isinstance(manifest, dict) else None
            if dim <= 0 or want and meta.get("generation") != want:
                return False
            self.dim, self._gen, self._snap = dim, meta.get("generation"), None
            self.dtype = self.np.dtype(meta.get("dtype") or str(self.dtype))
            self._view()
            return True

    def _mark(self, conn, **values):
        """A new generation, and what else the index says of itself."""
        self._gen = uuid.uuid4().hex[:12]
        conn.executemany("INSERT OR REPLACE INTO meta(key, value) VALUES (?, ?)", list(dict(values, generation=self._gen).items()))

    def reset(self, dim):
        self.dim = int(dim)
        with self._change() as conn:
            conn.execute("DELETE FROM points")
            conn.execute("DELETE FROM points_fts")
            self._mark(conn, dim=str(self.dim), dtype=str(self.dtype), version="1")
        self._view()

    def upsert(self, points):
        if not points:
            return
        np, rows = self.np, []
        for pid, dense, sp, payload in points:
            payload = dict(payload, id=pid)
            words = [str(payload.get(key) or "") for key in TEXT_FIELDS]
            extra = {k: v for k, v in payload.items() if k not in FIELDS}
            sparse = (np.asarray(sp[0], dtype=np.int64).tobytes(), np.asarray(sp[1], dtype=np.float32).tobytes()) if sp is not None and len(sp[0]) else (None, None)
            rows.append((*words, int(payload.get("i") or 0), int(payload.get("part") or 0), str(payload.get("text") or ""),
                         json.dumps(extra, ensure_ascii=False), day_of(words[-1]), self._norm(dense).astype(self.dtype).tobytes(), *sparse))
        with self._change() as conn:
            conn.executemany(f"INSERT OR REPLACE INTO points ({COLUMNS}) VALUES ({', '.join('?' * len(rows[0]))})", rows)
            conn.executemany("DELETE FROM points_fts WHERE id = ?", [(row[0],) for row in rows])
            conn.executemany("INSERT INTO points_fts (id, title, heading, text) VALUES (?, ?, ?, ?)",
                             [(row[0], row[2], row[3], row[len(FIELDS) - 1]) for row in rows])

    def delete(self, ids):
        ids = [(str(i),) for i in ids]
        if ids:
            with self._change() as conn:
                conn.executemany("DELETE FROM points WHERE id = ?", ids)
                conn.executemany("DELETE FROM points_fts WHERE id = ?", ids)

    def repath(self, mapping):
        if not mapping:
            return 0
        with self._change() as conn:
            return sum(conn.execute("UPDATE points SET path = ? WHERE path = ?", (new, old)).rowcount > 0
                       for old, new in mapping.items() if old != new)

    def commit(self):
        with self._change() as conn:
            self._mark(conn)
        self._view()
        return self._gen

    def _view(self):
        with self._lock:
            if self._snap is None:
                rows = self._connect().execute(f"SELECT {COLUMNS} FROM points").fetchall()
                self._snap = _Snapshot(self.np, self.dim, self.dtype, rows, self.shelves)
            return self._snap

    # ------------------------------------------------------------ ranking
    def _mask(self, s, flt):
        np, mask = self.np, self.np.ones(s.n, dtype=bool)
        if flt.get("shelves") is not None:
            mask &= np.isin(s.shelf, np.array([s.shelf_codes[x] for x in flt["shelves"] if x in s.shelf_codes], dtype=np.int8))
        project, shared, game = flt.get("project"), s.proj == 0, flt.get("game")
        mine = (s.proj == s.projects.index(project)) if project and project in s.projects else None
        mask &= (mine if mine is not None else np.zeros(s.n, dtype=bool)) if game == "this" else (shared | mine if (mine is not None and game != "general") else shared)
        for key in LABEL_FIELDS:
            if flt.get(key):
                want = set(flt[key])
                mask &= np.array([p[key] in want for p in s.payloads], dtype=bool)
        if flt.get("since"):
            mask &= s.day >= int(flt["since"])
        if project:
            for title in flt.get("hide_team") or ():
                for r in s.by_title.get(("team", title), ()):
                    mask[r] &= s.proj[r] != 0
        return mask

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
                np.add.at(acc, rows, np.float32(float(qv) * np.log((s.n - df + 0.5) / (df + 0.5) + 1.0)) * s.post_vals[a:b])
                touched[rows] = True
        return self._top(acc, mask & touched, limit) if touched.any() else []

    @staticmethod
    def _parts(s, mask, key):
        """The rows of a section, or of one part of it, that the filter leaves."""
        return [r for r in s.by_title.get((key[0], key[1]), ()) if mask[r] and (key[2] is None or s.i[r] == key[2])]

    def _ranked(self, s, dense, sparse, flt, keys=(), limit=PREFETCH):
        """The best rows by vector, by sparse terms, and the best row of each section in `keys`."""
        if not s.n or not (mask := self._mask(s, flt)).any():
            return [], [], []
        q = self._norm(dense)
        sims = self._sims(s, q) if len(q) == s.dense.shape[1] else None
        kw = []
        for key in keys:
            rows = self._parts(s, mask, key)
            if rows and (best := max(rows, key=lambda r: sims[r]) if sims is not None else rows[0]) not in kw:
                kw.append(best)
        return self._top(sims, mask, limit) if sims is not None else [], self._sparse_top(s, sparse, mask, limit), kw

    def search(self, dense, sparse, flt):
        s = self._view()
        return [s.payloads[r] for r in _fuse(self._ranked(s, dense, sparse, flt)[:2])]

    def rankings(self, dense, sparse, flt, keys=(), limit=PREFETCH):
        s = self._view()
        return [[s.payloads[r] for r in rows] for rows in self._ranked(s, dense, sparse, flt, keys, limit)]

    def best_parts(self, dense, flt, keys):
        s = self._view()
        if not s.n or not keys or len(q := self._norm(dense)) != s.dense.shape[1]:
            return {}
        mask, out = self._mask(s, flt), {}
        for key in keys:
            if rows := self._parts(s, mask, key):
                sims = s.dense[rows].astype(self.np.float32) @ q
                j = int(self.np.argmax(sims))
                out[tuple(key)] = (float(sims[j]), s.payloads[rows[j]])
        return out

    def fts_search(self, query, flt=None, limit=PREFETCH):
        """Native SQLite FTS5 BM25 keyword search over indexed chunks."""
        terms = [t.replace('"', '""') for t in str(query or "").split()]
        if not terms:
            return []
        where, params, flt = ["points_fts MATCH ?"], [" OR ".join(f'"{t}"' for t in terms)], flt or {}

        def one_of(column, values):
            where.append(f"p.{column} IN ({', '.join('?' * len(values))})")
            params.extend(values)

        if flt.get("shelves") is not None:
            if not (shelves := list(flt["shelves"])):
                return []
            one_of("shelf", shelves)
        project, game = flt.get("project"), flt.get("game")
        if project and game == "this":
            one_of("project", [project])
        elif project and game != "general":
            one_of("project", ["", project])
        else:
            one_of("project", ["\x00" if game == "this" else ""])
        for key in LABEL_FIELDS:
            if flt.get(key):
                one_of(key, list(flt[key]))
        if flt.get("since"):
            where.append("p.day >= ?")
            params.append(int(flt["since"]))
        sql = (
            f"SELECT {', '.join('p.' + f for f in FIELDS)}, p.extra_json FROM points_fts f JOIN points p ON p.id = f.id "
            f"WHERE {' AND '.join(where)} ORDER BY bm25(points_fts, 0.0, 2.0, 1.5, 1.0) ASC LIMIT ?"
        )
        with self._lock:
            return [_payload(row) for row in self._connect().execute(sql, [*params, int(limit)])]

    def count_path(self, path):
        with self._lock:
            return self._connect().execute("SELECT count(*) FROM points WHERE path = ?", (path,)).fetchone()[0]
