"""Embedders behind the knowledge index: Light (fastembed CPU) and Heavy (Ollama dense + fastembed sparse/rerank)."""
import gc, json, math, os, threading, time, urllib.error, urllib.request

from rbxrag.chunks import make_token_counter
from rbxrag.net import LOOPBACK

OLLAMA_URL = "http://127.0.0.1:11434"
LIGHT = {"dense": "BAAI/bge-small-en-v1.5", "dim": 384, "sparse": "Qdrant/bm25",
         "rerank": "Xenova/ms-marco-MiniLM-L-6-v2", "dense_tokens": 256}
DENSE_BATCH = 16
HEAVY = {"dense": "mxbai-embed-large", "dim": 1024, "sparse": "Qdrant/bm25", "rerank": "BAAI/bge-reranker-base"}
KEEP_ALIVE = "30m"
MXBAI_QUERY = "Represent this sentence for searching relevant passages: "
OLLAMA_BATCH = 64
OLLAMA_TRIES = 4
_CUTTER_LOCK = threading.Lock()

def fastembed_models(mode):
    return [("dense", LIGHT["dense"])] if mode == "light" else [("sparse", HEAVY["sparse"]), ("rerank", HEAVY["rerank"])]

def _quiet_fastembed():
    try:
        from loguru import logger
        logger.disable("fastembed")
    except Exception:
        pass

def onnx_threads():
    try:
        import subprocess
        out = subprocess.run(["sysctl", "-n", "hw.perflevel0.physicalcpu", "hw.perflevel1.physicalcpu"],
                             capture_output=True, text=True, timeout=5).stdout.split()
        perf, eff = int(out[0]), int(out[1])
        if perf > 0 and eff > 0:
            return min(3, max(2, perf // 2))
    except Exception:
        pass
    return min(4, max(2, (os.cpu_count() or 4) // 2))

def load_fastembed(kind, name, cache_dir, local_only=True, lazy=False, threads=None):
    _quiet_fastembed()
    if kind == "dense":
        from fastembed import TextEmbedding as cls
    elif kind == "sparse":
        from fastembed import SparseTextEmbedding as cls
    else:
        from fastembed.rerank.cross_encoder import TextCrossEncoder as cls
    return cls(name, cache_dir=cache_dir, local_files_only=local_only, lazy_load=lazy, threads=threads)

def _present_mark(name, cache_dir):
    return os.path.join(cache_dir, ".present", name.replace("/", "--") + ".json")

def _marked_present(name, cache_dir):
    try:
        with open(_present_mark(name, cache_dir), encoding="utf-8") as f:
            d = json.load(f).get("dir")
        return bool(d) and os.path.isdir(d) and any(n.endswith(".onnx") for _, _, fs in os.walk(d) for n in fs)
    except Exception:
        return False

def model_present(kind, name, cache_dir):
    if _marked_present(name, cache_dir):
        return True
    try:
        obj = load_fastembed(kind, name, cache_dir, local_only=True, lazy=True)
    except Exception:
        return False
    d = getattr(getattr(obj, "model", None), "_model_dir", None)
    if d:
        try:
            mark = _present_mark(name, cache_dir)
            os.makedirs(os.path.dirname(mark), exist_ok=True)
            with open(mark, "w", encoding="utf-8") as f:
                json.dump({"dir": os.path.abspath(str(d))}, f)
        except OSError:
            pass
    return True

def _tokenizer_json(model_obj):
    d = getattr(getattr(model_obj, "model", None), "_model_dir", None)
    p = os.path.join(str(d), "tokenizer.json") if d else None
    return p if p and os.path.isfile(p) else None

def make_cutter(tokenizer_json):
    if tokenizer_json:
        from tokenizers import Tokenizer
        tok = Tokenizer.from_file(tokenizer_json)
        tok.no_truncation()
        return lambda text, n: text if len((enc := tok.encode(text, add_special_tokens=False)).ids) <= n else text[:enc.offsets[n - 1][1]]
    return lambda text, n: text if len(text.encode()) <= 3 * n else text.encode()[:3 * n].decode("utf-8", "ignore")

def _floats(v):
    return [float(x) for x in v]

def _sparse_pair(e):
    return [int(i) for i in e.indices], [float(x) for x in e.values]


class _FastembedParts:
    """Shared lazy fastembed sparse/rerank helpers."""
    def _lazy_part(self, attr, kind, name):
        with self._load:
            obj = getattr(self, attr)
            if obj is None:
                obj = load_fastembed(kind, name, self._cache_dir, lazy=True, threads=self._threads)
                setattr(self, attr, obj)
            return obj

    def _release_attrs(self, *attrs):
        if self._cache_dir is not None:
            with self._load:
                for attr in attrs:
                    setattr(self, attr, None)
            gc.collect()

    def sparse(self, texts):
        return [_sparse_pair(e) for e in self._sparse.embed(list(texts))]

    def sparse_query(self, text):
        return _sparse_pair(next(iter(self._sparse.query_embed(text))))

    def rerank(self, query, texts, max_tokens=None):
        texts = list(texts)
        if not texts:
            return []
        if max_tokens:
            cut = self._cutter()
            texts = [cut(t, int(max_tokens)) for t in texts]
        return [float(s) for s in self._reranker.rerank(query, texts)]

    def _cutter(self):
        with _CUTTER_LOCK:
            if getattr(self, "_cut", None) is None:
                self._cut = make_cutter(_tokenizer_json(self._reranker))
            return self._cut


class LightEmbedders(_FastembedParts):
    dim = LIGHT["dim"]

    def __init__(self, cache_dir=None, dense=None, sparse=None, reranker=None):
        self._threads = onnx_threads() if dense is None else None
        self._load, self._cache_dir = threading.Lock(), cache_dir
        self._dense_obj = dense or load_fastembed("dense", LIGHT["dense"], cache_dir, lazy=True, threads=self._threads)
        self._sparse_obj, self._reranker_obj = sparse, reranker
        tj = _tokenizer_json(self._dense_obj)
        self.count_tokens, self.dense_tokens, self._dense_cut = make_token_counter(tj), LIGHT["dense_tokens"], make_cutter(tj)
        self.model = "light4:%s/%d" % (LIGHT["dense"], self.dense_tokens or 512)

    @property
    def _dense(self):
        return self._lazy_part("_dense_obj", "dense", LIGHT["dense"])

    @property
    def _sparse(self):
        return self._lazy_part("_sparse_obj", "sparse", LIGHT["sparse"])

    @property
    def _reranker(self):
        return self._lazy_part("_reranker_obj", "rerank", LIGHT["rerank"])

    def release(self):
        self._release_attrs("_dense_obj", "_sparse_obj", "_reranker_obj")

    def dense(self, texts):
        texts = list(texts)
        if self.dense_tokens:
            texts = [self._dense_cut(t, self.dense_tokens) for t in texts]
        order = sorted(range(len(texts)), key=lambda i: len(texts[i]))
        out = [None] * len(texts)
        for i, v in zip(order, self._dense.embed([texts[i] for i in order], batch_size=DENSE_BATCH)):
            out[i] = _floats(v)
        return out

    def dense_query(self, text):
        return _floats(next(iter(self._dense.query_embed(text))))


class OllamaError(RuntimeError):
    pass

def _is_transient(msg):
    m = (msg or "").lower()
    return any(w in m for w in ("eof", "connection reset", "broken pipe", "connection refused", "not answering",
                                "server busy", "loading model", "timed out", "timeout", "unexpected server status"))

def _is_context_error(msg):
    m = (msg or "").lower()
    return "context" in m and ("length" in m or "exceed" in m or "window" in m) or "too long" in m


class OllamaDense:
    """Dense embeddings from local Ollama (POST /api/embed with truncate=False; oversized inputs are halved)."""
    def __init__(self, url=OLLAMA_URL, model=HEAVY["dense"], timeout=120):
        self.url, self.model, self.timeout = url.rstrip("/"), model, timeout

    def _post(self, inputs):
        body = json.dumps({"model": self.model, "input": inputs, "truncate": False, "keep_alive": KEEP_ALIVE}).encode()
        req = urllib.request.Request(self.url + "/api/embed", data=body, headers={"Content-Type": "application/json"})
        try:
            with LOOPBACK.open(req, timeout=self.timeout) as r:
                data = json.load(r)
        except urllib.error.HTTPError as e:
            with e:
                try:
                    msg = json.load(e).get("error", "")
                except Exception:
                    msg = str(e)
            raise OllamaError(msg or str(e))
        except (urllib.error.URLError, OSError) as e:
            raise OllamaError("Ollama is not answering at %s (%s). Start Ollama and try again." % (self.url, e))
        embs = data.get("embeddings")
        if not isinstance(embs, list) or len(embs) != len(inputs):
            raise OllamaError(data.get("error") or "Ollama gave no embeddings.")
        return [_floats(v) for v in embs]

    def _post_retrying(self, inputs):
        for attempt in range(OLLAMA_TRIES):
            try:
                return self._post(inputs)
            except OllamaError as e:
                if attempt == OLLAMA_TRIES - 1 or not _is_transient(str(e)):
                    raise
                time.sleep(0.5 * (2 ** attempt))

    def embed(self, texts):
        texts = list(texts)
        if not texts:
            return []
        if len(texts) > OLLAMA_BATCH:
            return [v for i in range(0, len(texts), OLLAMA_BATCH) for v in self.embed(texts[i:i + OLLAMA_BATCH])]
        try:
            return self._post_retrying(texts)
        except OllamaError as e:
            if not _is_context_error(str(e)):
                raise
        return [v for t in texts for v in self.embed([t])] if len(texts) > 1 else [self._halved(texts[0])]

    def _halved(self, text):
        if len(text) < 2:
            raise OllamaError("Ollama refused even a tiny input as too long for its context.")
        mid = len(text) // 2
        cut = text.rfind("\n", 0, mid)
        if cut < len(text) // 4:
            cut = text.rfind(" ", 0, mid)
        if cut < len(text) // 4:
            cut = mid
        a, b = self.embed([text[:cut]])[0], self.embed([text[cut:]])[0]
        v = [(x + y) / 2 for x, y in zip(a, b)]
        n = math.sqrt(sum(x * x for x in v)) or 1.0
        return [x / n for x in v]


class HeavyEmbedders(_FastembedParts):
    dim = HEAVY["dim"]

    def __init__(self, cache_dir=None, ollama_url=OLLAMA_URL, sparse=None, reranker=None, timeout=120):
        self.model = "heavy:ollama/%s+%s" % (HEAVY["dense"], HEAVY["sparse"])
        self._ollama, self._cache_dir = OllamaDense(ollama_url, HEAVY["dense"], timeout), cache_dir
        self._threads = onnx_threads() if reranker is None else None
        self._load, self._sparse_obj, self._reranker_obj = threading.Lock(), sparse, reranker
        if cache_dir is not None and reranker is None:
            self._reranker_obj = load_fastembed("rerank", HEAVY["rerank"], cache_dir, lazy=True, threads=self._threads)
        self.count_tokens = make_token_counter(_tokenizer_json(self._reranker_obj) if self._reranker_obj is not None else None)

    @property
    def _sparse(self):
        return self._lazy_part("_sparse_obj", "sparse", HEAVY["sparse"])

    @property
    def _reranker(self):
        return self._lazy_part("_reranker_obj", "rerank", HEAVY["rerank"])

    def release(self):
        self._release_attrs("_sparse_obj", "_reranker_obj")

    def dense(self, texts):
        return self._ollama.embed(texts)

    def dense_query(self, text):
        return self._ollama.embed([MXBAI_QUERY + text])[0]
