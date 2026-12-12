"""The RAG HTTP service on 127.0.0.1: /status, /query, /suggest, /rebuild with bearer-token auth."""
import contextlib, gc, hmac, json, os, sys, threading, time, traceback
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import rbxpaths, rbxvault
from rbxrag.engine import NeedsRebuild, TooBig

THROTTLE, BIG_CHANGE, MAX_BODY = 10.0, 200, 1 << 20

class NotReady(Exception): pass

class Service:
    def __init__(self, mode, factory, clock=time.monotonic, throttle=THROTTLE, big=BIG_CHANGE, idle_unload=180.0):
        self.mode, self.factory, self.clock = mode, factory, clock
        self.throttle, self.big, self.idle_unload = throttle, big, idle_unload
        self.engine = self.last_stats = self._last_sync = self._idle_timer = None
        self.ready = self.building = self._bg = False
        self.progress, self.chunks, self.error, self._inflight = {"step": "", "fraction": 0.0}, 0, "", 0
        self._last_use, self._state, self._quick = clock(), threading.Lock(), threading.Lock()

    def _arm_timer(self):
        if self.idle_unload and self.idle_unload > 0:
            t = threading.Timer(self.idle_unload, self._maybe_unload)
            t.daemon = True
            t.start()
            self._idle_timer = t

    def _touch(self):
        self._last_use = self.clock()
        if self.idle_unload and self.idle_unload > 0:
            with self._state:
                if self._idle_timer is not None: self._idle_timer.cancel()
                self._arm_timer()

    def _maybe_unload(self):
        with self._state:
            self._idle_timer = None
            if self.building or self._bg or self._inflight > 0 or self.engine is None:
                if self._inflight > 0 or self.building or self._bg: self._arm_timer()
                return
            if self.clock() - self._last_use < self.idle_unload: return
            emb, kw = getattr(self.engine, "emb", None), getattr(self.engine, "keyword", None)
        for obj in (emb, kw):
            if obj is not None and hasattr(obj, "release"): obj.release()
        gc.collect()

    # ------------------------------------------------------------ building
    def start(self, full=False):
        with self._state:
            if self.building: return False
            self.building, self.ready = True, False
        threading.Thread(target=self._build, args=(full,), daemon=True, name="rag-build").start()
        return True

    def _on_progress(self, step, fraction):
        with self._state: self.progress = {"step": step, "fraction": round(float(fraction), 4)}

    def _build(self, full):
        rbxpaths.lower_priority(qos=True)
        try:
            with self._state: eng = self.engine
            if eng is None:
                self._on_progress("load", 0.0)
                eng = self.factory()
                with self._state: self.engine = eng
            stats, now = eng.sync(None, self._on_progress, full=full), self.clock()
            with self._state:
                self.last_stats, self.chunks, self.error = stats, stats["chunks"], ""
                self._last_sync, self.ready, self.building = now, True, False
        except Exception as e:
            err = str(e) or type(e).__name__
            with self._state: self.error, self.building = err, False
            print(json.dumps({"error": err}), file=sys.stderr, flush=True)
        finally:
            with self._state: self.building = False
            self._touch()

    def _background(self, project):
        with self._state:
            if self._bg: return
            self._bg = True
        def run():
            rbxpaths.lower_priority(qos=True)
            try:
                if (stats := self.engine.sync(project, self._on_progress)) is not None:
                    now = self.clock()
                    with self._state: self.last_stats, self.chunks, self._last_sync = stats, stats["chunks"], now
            except Exception as e:
                with self._state: self.error = "refresh failed: %s" % (str(e) or type(e).__name__)
            finally:
                with self._state: self._bg = False
                self._touch()
        threading.Thread(target=run, daemon=True, name="rag-refresh").start()

    def status(self):
        with self._state:
            return {"mode": self.mode, "ready": self.ready, "building": self.building, "progress": dict(self.progress),
                    "chunks": self.chunks, "error": self.error}

    # ------------------------------------------------------------ querying
    def _needs_project(self, eng, project):
        if not project: return False
        return (not eng.is_project_synced(project)) if hasattr(eng, "is_project_synced") else (project not in eng.synced_projects)

    def _refresh(self, project, wait=False):
        if not self._quick.acquire(blocking=wait): return
        try:
            if (eng := self.engine) is None: return
            if wait:
                with self._state: last_sync = self._last_sync
                if not (last_sync is None or self.clock() - last_sync >= self.throttle) and not self._needs_project(eng, project):
                    return
            if (stats := eng.sync(project, quick=True, max_embed=self.big, blocking=False)) is not None:
                now = self.clock()
                with self._state: self._last_sync, self.last_stats, self.chunks = now, stats, stats["chunks"]
        except NeedsRebuild:
            with self._state: self.ready = False
            self.start()
            raise NotReady()
        except TooBig:
            self._background(project)
        except Exception as e:
            with self._state: self.error = "refresh failed: %s" % (str(e) or type(e).__name__)
        finally:
            self._quick.release()

    def query(self, q, shelves, k, project, filters=None):
        with self._state:
            if not self.ready or self.engine is None: raise NotReady()
            self._inflight += 1
            eng, last_sync = self.engine, self._last_sync
        try:
            self._touch()
            due, new_proj = (last_sync is None or self.clock() - last_sync >= self.throttle), self._needs_project(eng, project)
            if due or new_proj: self._refresh(project, wait=new_proj)
            return eng.query(q, shelves, k, project, filters) if filters else eng.query(q, shelves, k, project)
        finally:
            with self._state: self._inflight = max(0, self._inflight - 1)
            self._touch()

    def suggest(self, q, kind, k):
        with self._state:
            if not self.ready or self.engine is None: raise NotReady()
            self._inflight += 1
        try:
            self._touch()
            return str(getattr(self.engine.emb, "model", "") or ""), self.engine.suggest(q, kind, k)
        finally:
            with self._state: self._inflight = max(0, self._inflight - 1)
            self._touch()

def _project_arg(p):
    p = str(p or "").strip()
    return os.path.abspath(p) if p and os.path.isdir(p) else None

def make_handler(service, token):
    want = ("Bearer " + token).encode()

    class Handler(BaseHTTPRequestHandler):
        protocol_version, server_version, timeout = "HTTP/1.1", "fridae-rag", 15
        def log_message(self, fmt, *args): pass

        def _send(self, code, data, close=False):
            body = json.dumps(data, ensure_ascii=False).encode()
            self.send_response(code)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            if close:
                self.send_header("Connection", "close")
                self.close_connection = True
            self.end_headers()
            self.wfile.write(body)

        def _authorized(self):
            if hmac.compare_digest((self.headers.get("Authorization") or "").encode(), want): return True
            self._send(401, {"error": "unauthorized"}, close=True)
            return False

        def _body(self):
            try: n = int(self.headers.get("Content-Length") or 0)
            except ValueError: raise ValueError("bad Content-Length")
            if n < 0 or n > MAX_BODY: raise ValueError("bad or too large Content-Length (1 MB at most)")
            data = json.loads((self.rfile.read(n) if n else b"{}") or b"{}")
            if not isinstance(data, dict): raise ValueError("expected a JSON object")
            return data

        def _parse_k(self, data, default):
            try: return max(1, min(int(data.get("k") or default), 20))
            except (TypeError, ValueError):
                self._send(400, {"error": "k must be a whole number"}, close=True)
                return None

        def _call(self, fn):
            try: return fn()
            except NotReady: self._send(503, {"error": "the knowledge index is not ready yet", "status": service.status()})
            except Exception as e:
                traceback.print_exc(file=sys.stderr)
                self._send(500, {"error": str(e) or type(e).__name__})
            return None

        def do_GET(self):
            if self._authorized():
                self._send(200, service.status()) if self.path.split("?")[0] == "/status" else self._send(404, {"error": "not found"})

        def do_POST(self):
            if not self._authorized(): return
            path = self.path.split("?")[0]
            try: data = self._body()
            except (ValueError, UnicodeDecodeError) as e: return self._send(400, {"error": str(e)}, close=True)
            if path == "/rebuild": return self._send(200, {"started": service.start(full=True)})
            if path == "/suggest": return self._suggest(data)
            if path != "/query": return self._send(404, {"error": "not found"})
            q, raw_shelves = str(data.get("q") or "").strip(), data.get("shelves")
            if raw_shelves is not None:
                if not isinstance(raw_shelves, list): return self._send(400, {"error": "shelves must be a list"}, close=True)
                shelves = [s for s in (raw_shelves or rbxvault.KNOWLEDGE) if s in rbxvault.SHELVES]
            else:
                shelves = list(rbxvault.KNOWLEDGE)
            if (k := self._parse_k(data, 5)) is None: return
            if not q: return self._send(400, {"error": "q is empty"}, close=True)
            project, raw = _project_arg(data.get("project")), data.get("filters") or {}
            try:
                if not isinstance(raw, dict): raise rbxvault.KitError("filters must be a JSON object")
                filters = rbxvault.normalize_filters(raw, project)
            except rbxvault.KitError as e:
                return self._send(400, {"error": str(e)}, close=True)
            if (res := self._call(lambda: {"hits": service.query(q, shelves, k, project, filters) if filters else service.query(q, shelves, k, project)})) is not None:
                self._send(200, res)

        def _suggest(self, data):
            q, kind, k = str(data.get("q") or "").strip(), str(data.get("kind") or "").strip(), self._parse_k(data, 3)
            if k is None: return
            if not q: return self._send(400, {"error": "q is empty"}, close=True)
            if kind not in ("", "game", "plain"): return self._send(400, {"error": "kind must be game or plain"}, close=True)
            if (res := self._call(lambda: dict(zip(("model", "hits"), service.suggest(q, kind, k))))) is not None:
                self._send(200, res)

    return Handler

def make_server(service, token, port=0):
    if not token: raise ValueError("an empty token is not allowed")
    srv = ThreadingHTTPServer(("127.0.0.1", int(port)), make_handler(service, token))
    srv.daemon_threads = True
    return srv

def read_token(path):
    if not (tok := rbxpaths.slurp(path).strip()): raise ValueError("the token file is empty")
    return tok

def light_factory(data):
    def make():
        from rbxrag.engine import PLANS, Engine, KeywordRanker
        from rbxrag.models import LightEmbedders
        from rbxrag.stores import SqliteStore
        from rbxrag.setup import missing_models, models_dir
        if missing := missing_models("light", data):
            raise RuntimeError("The Light models are not downloaded yet (missing: %s). Run the Set up step." % ", ".join(missing))
        folder = os.path.join(data, "light")
        os.makedirs(folder, exist_ok=True)
        return Engine(SqliteStore(folder), LightEmbedders(models_dir(data)), os.path.join(folder, "manifest.json"),
                      keyword=KeywordRanker(), plan=PLANS["light"])
    return make

def heavy_factory(data, qdrant_url, qdrant_key, ollama_url=None):
    def make():
        import warnings
        from rbxrag.engine import PLANS, Engine, KeywordRanker
        from rbxrag.models import OLLAMA_URL, HeavyEmbedders
        from rbxrag.stores import SqliteStore
        from rbxrag.setup import missing_models, models_dir
        if missing := missing_models("heavy", data):
            raise RuntimeError("The reranker is not downloaded yet (missing: %s). Run step 4 (Start the reranker)." % ", ".join(missing))
        emb = HeavyEmbedders(models_dir(data), ollama_url or OLLAMA_URL)
        folder = os.path.join(data, "heavy")
        os.makedirs(folder, exist_ok=True)
        if not qdrant_url or str(qdrant_url).strip().lower() == "sqlite":
            return Engine(SqliteStore(folder), emb, os.path.join(folder, "manifest.json"),
                          keyword=KeywordRanker(), plan=PLANS["heavy"])
        from qdrant_client import QdrantClient
        with warnings.catch_warnings():
            warnings.simplefilter("ignore")
            client = QdrantClient(url=qdrant_url, api_key=qdrant_key or None, check_compatibility=False, timeout=30)
        for attempt in range(30):
            try:
                client.get_collections()
                break
            except Exception as e:
                if attempt == 29: raise RuntimeError("Qdrant is not answering at %s (%s)." % (qdrant_url, type(e).__name__))
                time.sleep(1.0)
        return Engine(client, emb, os.path.join(folder, "manifest.json"), keyword=KeywordRanker(), plan=PLANS["heavy"])
    return make

def watch_parent(stream, gone):
    def wait():
        with contextlib.suppress(OSError, ValueError):
            while stream.read(4096): pass
        gone()
    threading.Thread(target=wait, name="parent-watch", daemon=True).start()

def run(mode, data, port, token_file, qdrant_url=None, qdrant_key_file=None, ollama_url=None, out=None, exit_with_stdin=False):
    os.environ["HF_HUB_OFFLINE"] = os.environ["HF_HUB_DISABLE_TELEMETRY"] = "1"
    for k, v in (("TOKENIZERS_PARALLELISM", "false"), ("RAYON_NUM_THREADS", "1"), ("OMP_NUM_THREADS", "2"),
                 ("OPENBLAS_NUM_THREADS", "2"), ("MKL_NUM_THREADS", "2"), ("VECLIB_MAXIMUM_THREADS", "2")):
        os.environ.setdefault(k, v)
    rbxpaths.lower_priority(qos=False)
    out = out or (lambda line: print(line, flush=True))
    token, key, data = read_token(token_file), (read_token(qdrant_key_file) if qdrant_key_file else None), os.path.abspath(data)
    os.makedirs(data, exist_ok=True)
    service = Service(mode, light_factory(data) if mode == "light" else heavy_factory(data, qdrant_url, key, ollama_url))
    srv = make_server(service, token, port)
    out(json.dumps({"listening": srv.server_address[1]}))
    if exit_with_stdin: watch_parent(sys.stdin.buffer, lambda: os._exit(0))
    service.start()
    try: srv.serve_forever(poll_interval=3600)
    except KeyboardInterrupt: pass
    finally: srv.server_close()
