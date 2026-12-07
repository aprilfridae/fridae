"""The RAG service: one process (started by the app) that keeps the models and the index open and answers on
127.0.0.1. Every request needs `Authorization: Bearer <token>`; the token comes from a file and is never printed.

  GET  /status   {"mode", "ready", "building", "progress": {"step", "fraction"}, "chunks", "error"}
  POST /query    {"q", "shelves", "k", "project", "filters"} -> {"hits": [...]}; 503 until the first full sync has
                 finished. filters (optional): {"game", "kind", "source", "since"} (rbxvault.normalize_filters)
  POST /suggest  {"q", "kind", "k"} -> {"model", "hits": [{"id", "score"}]}: the skills nearest q by dense cosine alone
                 (Engine.suggest), for the app's per-message suggestions; 503 until ready. No re-sync first: it must
                 answer within the app's 300 ms (a /query keeps the index in step)
  POST /rebuild  {"started": bool}

On start it binds, prints {"listening": port}, then loads the models and builds or syncs the index in a background
thread. Before a query it re-syncs changed files, at most once every 10 seconds, and indexes a game on its first query.
"""
import hmac
import json
import os
import sys
import threading
import time
import traceback
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

import rbxpaths
import rbxvault
from rbxrag.engine import NeedsRebuild, TooBig

THROTTLE = 10.0  # seconds between the quick (mtime, size) syncs a query runs
BIG_CHANGE = 200  # chunks: a refresh embedding more than this runs in the background
MAX_BODY = 1 << 20


class NotReady(Exception):
    pass


class Service:
    def __init__(self, mode, factory, clock=time.monotonic, throttle=THROTTLE, big=BIG_CHANGE, idle_unload=180.0):
        self.mode = mode
        self.factory = factory  # () -> rbxrag.engine.Engine; loads the models and opens the index
        self.clock = clock
        self.throttle = throttle
        self.big = big  # a refresh with more chunks to embed than this runs in the background
        self.idle_unload = idle_unload
        self.engine = None
        self.ready = False
        self.building = False
        self.progress = {"step": "", "fraction": 0.0}
        self.chunks = 0
        self.error = ""
        self.last_stats = None
        self._last_sync = None
        self._last_use = clock()
        self._idle_timer = None
        self._state = threading.Lock()
        self._quick = threading.Lock()
        self._bg = False
        self._inflight = 0

    def _touch(self):
        self._last_use = self.clock()
        if not self.idle_unload or self.idle_unload <= 0:
            return
        with self._state:
            if self._idle_timer is not None:
                self._idle_timer.cancel()
            t = threading.Timer(self.idle_unload, self._maybe_unload)
            t.daemon = True
            t.start()
            self._idle_timer = t

    def _maybe_unload(self):
        with self._state:
            self._idle_timer = None
            if self.building or self._bg or self._inflight > 0 or self.engine is None:
                if (self._inflight > 0 or self.building or self._bg) and self.idle_unload and self.idle_unload > 0:
                    t = threading.Timer(self.idle_unload, self._maybe_unload)
                    t.daemon = True
                    t.start()
                    self._idle_timer = t
                return
            if self.clock() - self._last_use < self.idle_unload:
                return
            emb = getattr(self.engine, "emb", None)
            kw = getattr(self.engine, "keyword", None)
        if emb is not None and hasattr(emb, "release"):
            emb.release()
        if kw is not None and hasattr(kw, "release"):
            kw.release()
        import gc
        gc.collect()

    # ------------------------------------------------------------ building
    def start(self, full=False):
        """Build (or sync) in the background, not ready until it ends; False when a build is already running."""
        with self._state:
            if self.building:
                return False
            self.building = True
            self.ready = False
        threading.Thread(target=self._build, args=(full,), daemon=True, name="rag-build").start()
        return True

    def _on_progress(self, step, fraction):
        with self._state:
            self.progress = {"step": step, "fraction": round(float(fraction), 4)}

    def _build(self, full):
        rbxpaths.lower_priority(qos=True)
        try:
            with self._state:
                eng = self.engine
            if eng is None:
                self._on_progress("load", 0.0)
                eng = self.factory()
                with self._state:
                    self.engine = eng
            stats = eng.sync(None, self._on_progress, full=full)
            now = self.clock()
            with self._state:
                self.last_stats = stats
                self.chunks = stats["chunks"]
                self.error = ""
                self._last_sync = now
                self.ready = True
                self.building = False
        except Exception as e:
            err = str(e) or type(e).__name__
            with self._state:
                self.error = err
                self.building = False
            print(json.dumps({"error": err}), file=sys.stderr, flush=True)
        finally:
            with self._state:
                self.building = False
            self._touch()

    def _background(self, project):
        """A big refresh, run while searches keep using the index as it is."""
        with self._state:
            if self._bg:
                return
            self._bg = True

        def run():
            rbxpaths.lower_priority(qos=True)
            try:
                stats = self.engine.sync(project, self._on_progress)
                if stats is not None:
                    now = self.clock()
                    with self._state:
                        self.last_stats = stats
                        self.chunks = stats["chunks"]
                        self._last_sync = now
            except Exception as e:
                with self._state:
                    self.error = "refresh failed: %s" % (str(e) or type(e).__name__)
            finally:
                with self._state:
                    self._bg = False
                self._touch()
        threading.Thread(target=run, daemon=True, name="rag-refresh").start()

    def status(self):
        with self._state:
            return {"mode": self.mode, "ready": self.ready, "building": self.building, "progress": dict(self.progress),
                    "chunks": self.chunks, "error": self.error}

    # ------------------------------------------------------------ querying
    def _needs_project(self, eng, project):
        if not project:
            return False
        if hasattr(eng, "is_project_synced"):
            return not eng.is_project_synced(project)
        return project not in eng.synced_projects

    def _refresh(self, project, wait=False):
        """The quick refresh before a search: small changes inline, big ones in the background, never a rebuild."""
        if not self._quick.acquire(blocking=wait):  # another query is already refreshing: skip unless new project
            return
        try:
            eng = self.engine
            if eng is None:
                return
            if wait:
                with self._state:
                    last_sync = self._last_sync
                due = last_sync is None or self.clock() - last_sync >= self.throttle
                if not due and not self._needs_project(eng, project):
                    return
            stats = eng.sync(project, quick=True, max_embed=self.big, blocking=False)
            if stats is not None:  # None: a build or background refresh holds the index; try again later
                now = self.clock()
                with self._state:
                    self._last_sync = now
                    self.last_stats = stats
                    self.chunks = stats["chunks"]
        except NeedsRebuild:
            with self._state:
                self.ready = False
            self.start()  # the build notices the mismatch and rebuilds; searches get 503 (keyword) meanwhile
            raise NotReady()
        except TooBig:
            self._background(project)
        except Exception as e:  # a failed refresh never stops a search of what is indexed
            with self._state:
                self.error = "refresh failed: %s" % (str(e) or type(e).__name__)
        finally:
            self._quick.release()

    def query(self, q, shelves, k, project, filters=None):
        with self._state:
            if not self.ready or self.engine is None:
                raise NotReady()
            self._inflight += 1
            eng = self.engine
            last_sync = self._last_sync
        try:
            self._touch()
            due = last_sync is None or self.clock() - last_sync >= self.throttle
            new_proj = self._needs_project(eng, project)
            if due or new_proj:  # a game is indexed on its first query
                self._refresh(project, wait=new_proj)
            return eng.query(q, shelves, k, project, filters) if filters else eng.query(q, shelves, k, project)
        finally:
            with self._state:
                self._inflight = max(0, self._inflight - 1)
            self._touch()

    def suggest(self, q, kind, k):
        """(the dense model's name, [{id, score}]): Engine.suggest over the index as it is."""
        with self._state:
            if not self.ready or self.engine is None:
                raise NotReady()
            self._inflight += 1
        try:
            self._touch()
            eng = self.engine
            return str(getattr(eng.emb, "model", "") or ""), eng.suggest(q, kind, k)
        finally:
            with self._state:
                self._inflight = max(0, self._inflight - 1)
            self._touch()


def _project_arg(p):
    p = str(p or "").strip()
    return os.path.abspath(p) if p and os.path.isdir(p) else None


def make_handler(service, token):
    want = ("Bearer " + token).encode()

    class Handler(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"
        server_version = "fridae-rag"
        timeout = 15  # seconds a connection may sit idle or half-sent

        def log_message(self, fmt, *args):  # nothing is logged (requests carry the token in a header)
            pass

        def _send(self, code, data, close=False):
            body = json.dumps(data, ensure_ascii=False).encode()
            self.send_response(code)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            if close:  # an unread or refused request body must not be taken for the next request
                self.send_header("Connection", "close")
                self.close_connection = True
            self.end_headers()
            self.wfile.write(body)

        def _authorized(self):
            got = (self.headers.get("Authorization") or "").encode()
            if hmac.compare_digest(got, want):
                return True
            self._send(401, {"error": "unauthorized"}, close=True)
            return False

        def _body(self):
            try:
                n = int(self.headers.get("Content-Length") or 0)
            except ValueError:
                raise ValueError("bad Content-Length")
            if n < 0 or n > MAX_BODY:
                raise ValueError("bad or too large Content-Length (1 MB at most)")
            raw = self.rfile.read(n) if n else b"{}"
            data = json.loads(raw or b"{}")
            if not isinstance(data, dict):
                raise ValueError("expected a JSON object")
            return data

        def do_GET(self):
            if not self._authorized():
                return
            if self.path.split("?")[0] == "/status":
                return self._send(200, service.status())
            self._send(404, {"error": "not found"})

        def do_POST(self):
            if not self._authorized():
                return
            path = self.path.split("?")[0]
            try:
                data = self._body()
            except (ValueError, UnicodeDecodeError) as e:
                return self._send(400, {"error": str(e)}, close=True)
            if path == "/rebuild":
                return self._send(200, {"started": service.start(full=True)})
            if path == "/suggest":
                return self._suggest(data)
            if path != "/query":
                return self._send(404, {"error": "not found"})
            q = str(data.get("q") or "").strip()
            raw_shelves = data.get("shelves")
            if raw_shelves is not None:
                if not isinstance(raw_shelves, list):
                    return self._send(400, {"error": "shelves must be a list"}, close=True)
                shelves = [s for s in (raw_shelves or rbxvault.KNOWLEDGE) if s in rbxvault.SHELVES]
            else:
                shelves = list(rbxvault.KNOWLEDGE)
            try:
                k = max(1, min(int(data.get("k") or 5), 20))
            except (TypeError, ValueError):
                return self._send(400, {"error": "k must be a whole number"}, close=True)
            if not q:
                return self._send(400, {"error": "q is empty"}, close=True)
            project = _project_arg(data.get("project"))
            raw = data.get("filters") or {}
            try:
                if not isinstance(raw, dict):
                    raise rbxvault.KitError("filters must be a JSON object")
                filters = rbxvault.normalize_filters(raw, project)
            except rbxvault.KitError as e:
                return self._send(400, {"error": str(e)}, close=True)
            try:
                hits = service.query(q, shelves, k, project, filters) if filters else service.query(q, shelves, k,
                                                                                                    project)
            except NotReady:
                return self._send(503, {"error": "the knowledge index is not ready yet", "status": service.status()})
            except Exception as e:
                traceback.print_exc(file=sys.stderr)
                return self._send(500, {"error": str(e) or type(e).__name__})
            self._send(200, {"hits": hits})

        def _suggest(self, data):
            q = str(data.get("q") or "").strip()
            kind = str(data.get("kind") or "").strip()
            try:
                k = max(1, min(int(data.get("k") or 3), 20))
            except (TypeError, ValueError):
                return self._send(400, {"error": "k must be a whole number"}, close=True)
            if not q:
                return self._send(400, {"error": "q is empty"}, close=True)
            if kind not in ("", "game", "plain"):
                return self._send(400, {"error": "kind must be game or plain"}, close=True)
            try:
                model, hits = service.suggest(q, kind, k)
            except NotReady:
                return self._send(503, {"error": "the knowledge index is not ready yet", "status": service.status()})
            except Exception as e:
                traceback.print_exc(file=sys.stderr)
                return self._send(500, {"error": str(e) or type(e).__name__})
            self._send(200, {"model": model, "hits": hits})

    return Handler


def make_server(service, token, port=0):
    if not token:
        raise ValueError("an empty token is not allowed")
    srv = ThreadingHTTPServer(("127.0.0.1", int(port)), make_handler(service, token))
    srv.daemon_threads = True
    return srv


def read_token(path):
    with open(path, encoding="utf-8") as f:
        tok = f.read().strip()
    if not tok:
        raise ValueError("the token file is empty")
    return tok


def light_factory(data):
    def make():
        from rbxrag.engine import PLANS, Engine, KeywordRanker
        from rbxrag.models import LightEmbedders
        from rbxrag.stores import MemStore
        from rbxrag.setup import missing_models, models_dir
        missing = missing_models("light", data)
        if missing:
            raise RuntimeError("The Light models are not downloaded yet (missing: %s). Run the Set up step." %
                               ", ".join(missing))
        emb = LightEmbedders(models_dir(data))
        folder = os.path.join(data, "light")
        os.makedirs(folder, exist_ok=True)
        return Engine(MemStore(folder), emb, os.path.join(folder, "manifest.json"), keyword=KeywordRanker(),
                      plan=PLANS["light"])
    return make


def heavy_factory(data, qdrant_url, qdrant_key, ollama_url=None):
    def make():
        import warnings
        from qdrant_client import QdrantClient
        from rbxrag.engine import PLANS, Engine, KeywordRanker
        from rbxrag.models import OLLAMA_URL, HeavyEmbedders
        from rbxrag.setup import missing_models, models_dir
        missing = missing_models("heavy", data)
        if missing:
            raise RuntimeError("The reranker is not downloaded yet (missing: %s). Run step 4 (Start the reranker)." %
                               ", ".join(missing))
        if not qdrant_url:
            raise RuntimeError("Heavy needs the Qdrant service (no --qdrant-url was given).")
        emb = HeavyEmbedders(models_dir(data), ollama_url or OLLAMA_URL)
        with warnings.catch_warnings():  # an API key over plain http is fine on 127.0.0.1
            warnings.simplefilter("ignore")
            client = QdrantClient(url=qdrant_url, api_key=qdrant_key or None, check_compatibility=False, timeout=30)
        for attempt in range(30):  # the app starts Qdrant just before this process: give it a moment to listen
            try:
                client.get_collections()
                break
            except Exception as e:
                if attempt == 29:
                    raise RuntimeError("Qdrant is not answering at %s (%s)." % (qdrant_url, type(e).__name__))
                time.sleep(1.0)
        folder = os.path.join(data, "heavy")
        os.makedirs(folder, exist_ok=True)
        return Engine(client, emb, os.path.join(folder, "manifest.json"), keyword=KeywordRanker(), plan=PLANS["heavy"])
    return make


def watch_parent(stream, gone):
    """Call `gone` once `stream` ends. The app passes the service a pipe as stdin and never writes to it: the OS
    closes the app's end when the app exits for any reason (closed, crashed, ended in Task Manager), so the service
    never outlives it."""
    def wait():
        try:
            while stream.read(4096):
                pass
        except (OSError, ValueError):
            pass
        gone()
    threading.Thread(target=wait, name="parent-watch", daemon=True).start()


def run(mode, data, port, token_file, qdrant_url=None, qdrant_key_file=None, ollama_url=None, out=None,
        exit_with_stdin=False):
    """`rag serve`: bind, say so, build in the background, then serve until killed (or, with `exit_with_stdin`,
    until the app that started it is gone)."""
    # set before fastembed (and huggingface_hub) are imported: a query never reaches the network
    os.environ["HF_HUB_OFFLINE"] = "1"
    os.environ["HF_HUB_DISABLE_TELEMETRY"] = "1"
    # cap tokenizer / BLAS thread fan-out before fastembed, tokenizers or numpy load
    for k, v in (("TOKENIZERS_PARALLELISM", "false"), ("RAYON_NUM_THREADS", "1"),
                 ("OMP_NUM_THREADS", "2"), ("OPENBLAS_NUM_THREADS", "2"),
                 ("MKL_NUM_THREADS", "2"), ("VECLIB_MAXIMUM_THREADS", "2")):
        os.environ.setdefault(k, v)
    rbxpaths.lower_priority(qos=False)
    out = out or (lambda line: print(line, flush=True))
    token = read_token(token_file)
    key = read_token(qdrant_key_file) if qdrant_key_file else None
    data = os.path.abspath(data)
    os.makedirs(data, exist_ok=True)
    factory = light_factory(data) if mode == "light" else heavy_factory(data, qdrant_url, key, ollama_url)
    service = Service(mode, factory)
    srv = make_server(service, token, port)
    out(json.dumps({"listening": srv.server_address[1]}))
    if exit_with_stdin:
        watch_parent(sys.stdin.buffer, lambda: os._exit(0))  # at once: a build thread must not keep it alive
    service.start()
    try:
        srv.serve_forever(poll_interval=3600)  # close() is never called from another thread: no need to wake
    except KeyboardInterrupt:
        pass
    finally:
        srv.server_close()
