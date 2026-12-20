"""Durable original Shorts jobs. Pass a private work root and server-derived owner.

    store = ProductionStore(root, owner)
    job = store.create(request_id, plan, voice=voice, style=style, renderer=version)
    with store.run(job["production_id"], job["revision"]) as run:
        take = run.stage("speech", speech_key(text, voice, model), speak)
        key = cache_key(plan, dependencies=take["files"], fonts=fonts, engine=version)
        movie = run.stage("export", key, render, validate=check_movie)

Builders receive (empty Path, cancelled callback). Write only deliverables there,
return JSON metadata with relative filenames. Validators receive (Path, metadata)
and raise on failure. Expose only files listed in committed stage results. Re-enter
run after a crash and call stages in order with the same keys to reuse checkpoints.
Each key must include all inputs and upstream dependencies relevant to that stage.
"""
import contextlib
import errno
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import sqlite3
import tempfile
import time
import uuid


class Busy(RuntimeError):
    """An attempt or the host export slot is already in use. Retry later."""


class Cancelled(RuntimeError):
    """The user cancelled this attempt or an edit superseded it."""


class StaleRevision(ValueError):
    """Refresh the production before editing or starting a new attempt."""


def _json(value):
    return json.dumps(value, allow_nan=False, ensure_ascii=False, separators=(",", ":"), sort_keys=True)


def cache_key(inputs, *, dependencies=(), fonts=None, engine=None):
    """Canonical JSON, preserving ordered inputs and exact spoken text."""
    return hashlib.sha256(_json([inputs, dependencies, fonts, engine]).encode()).hexdigest()


def speech_key(text, voice, engine):
    """One phrase per key. Do not include visuals, display labels or cue timing."""
    return cache_key([text, voice], engine=engine)


@contextlib.contextmanager
def _lock(path):
    # Never unlink a lock file: another process may already have opened it.
    fd = os.open(path, os.O_CREAT | os.O_RDWR | getattr(os, "O_NOFOLLOW", 0), 0o600)
    try:
        try:
            if os.name == "nt":
                import msvcrt
                msvcrt.locking(fd, msvcrt.LK_NBLCK, 1)
            else:
                import fcntl
                fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except OSError as exc:
            if exc.errno in (errno.EACCES, errno.EAGAIN, errno.EDEADLK):
                raise Busy("Another worker holds the production or export lock") from exc
            raise
        yield
    finally:
        os.close(fd)


def export_lock():
    """One export slot across work roots and processes on the same host."""
    return _lock(Path(tempfile.gettempdir()) / "fridae-shorts-export.lock")


def _directory(parent, name):
    path = parent / name
    path.mkdir(exist_ok=True, mode=0o700)
    if path.resolve() != path:
        raise ValueError("Unexpected redirect in production storage")
    return path


def _digest(path):
    if path.resolve() != path or not path.is_file() or path.stat().st_nlink != 1:
        raise ValueError("Expected regular stage files")
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def _files(folder):
    """Reject links and special files before promotion. Rehash on cache hits."""
    if folder.resolve() != folder or not folder.is_dir():
        raise ValueError("Missing or redirected stage folder")
    files = {}
    for path in folder.rglob("*"):
        if path.is_symlink() or path.resolve() != path:
            raise ValueError("Stage outputs must not contain links")
        if path.is_dir():
            continue
        files[path.relative_to(folder).as_posix()] = _digest(path)
    return files


def _validate(result):
    if result is False or (isinstance(result, dict) and result.get("passed") is False):
        raise ValueError(f"Validation failed: {result}")


def _required(name, value):
    if not isinstance(value, str) or not value.strip():
        raise ValueError(f"Supply a nonempty {name}")


def _event(job, status=None):
    job["updated"] = time.time()
    job["events"].append(dict(at=job["updated"], attempt=job["attempt"], stage=job["stage"],
                              status=status or job["status"], error=job["error"]))


class ProductionStore:
    def __init__(self, root, owner):
        _required("owner", owner)
        self.owner = owner
        self.root = Path(root).resolve()
        self.root.mkdir(mode=0o700, parents=True, exist_ok=True)
        with self._db() as db:
            db.execute("""CREATE TABLE IF NOT EXISTS revisions (
                owner TEXT NOT NULL, production TEXT NOT NULL, revision INTEGER NOT NULL,
                request TEXT NOT NULL, manifest TEXT NOT NULL,
                PRIMARY KEY (production, revision), UNIQUE (owner, request))""")

    @contextlib.contextmanager
    def _db(self, write=False):
        with contextlib.closing(sqlite3.connect(self.root / "productions.sqlite3", timeout=10)) as db:
            with db:
                if write:
                    db.execute("BEGIN IMMEDIATE")
                yield db

    def _unpack(self, data):
        # Store only opaque folder IDs. A relocated work area must never read
        # from or prune based on absolute paths from its former location.
        job = json.loads(data)
        for result in job["stages"].values():
            token = result["directory"]
            if not re.fullmatch("[a-f0-9]{32}", token):
                raise ValueError("Invalid production artifact ID")
            result["directory"] = str(self.root / job["production_id"] / "cache" / token)
        return job

    def _read(self, db, pid, revision=None):
        query = "SELECT manifest FROM revisions WHERE owner=? AND production=?"
        args = [self.owner, pid]
        if revision is not None:
            query += " AND revision=?"
            args.append(revision)
        row = db.execute(query + " ORDER BY revision DESC LIMIT 1", args).fetchone()
        if not row:
            raise KeyError("Unknown production or revision")
        return self._unpack(row[0])

    def recent(self, production_id=None):
        """Return chat-scoped current productions or the history of a single one."""
        with self._db() as db:
            if production_id:
                rows = db.execute("SELECT manifest FROM revisions WHERE owner=? AND production=? "
                                  "ORDER BY revision DESC LIMIT 100", (self.owner, production_id))
            else:
                rows = db.execute("SELECT manifest FROM revisions WHERE owner=? AND (production,revision) IN "
                                  "(SELECT production,max(revision) FROM revisions WHERE owner=? GROUP BY production) "
                                  "ORDER BY rowid DESC LIMIT 100", (self.owner, self.owner))
            results = []
            for (data,) in rows:
                job = json.loads(data)
                summary = {k:job[k] for k in ("production_id","revision","status","stage","updated")}
                results.append(dict(summary, title=job["plan"].get("title", "Original explainer")))
            return results

    def pending(self):
        """Owner's (production_id, revision) restart candidates. Skip Busy live workers."""
        with self._db() as db:
            rows = db.execute("""SELECT production, revision, manifest FROM revisions
                WHERE owner=? AND (production, revision) IN
                (SELECT production, max(revision) FROM revisions WHERE owner=? GROUP BY production)
                ORDER BY rowid""", (self.owner, self.owner))
            return [(pid, rev) for pid, rev, data in rows
                    if json.loads(data)["status"] in ("queued", "running")]

    def get(self, production_id, revision=None):
        """Read the head or a specific revision, including committed artifacts."""
        with self._db() as db:
            return self._read(db, production_id, revision)

    def artifact(self, production_id, revision, stage, filename):
        """Resolve a single listed, unchanged artifact from a committed stage."""
        result = self.get(production_id, revision)["stages"][stage]
        expected = result["files"][filename]
        path = Path(result["directory"]) / filename
        if _digest(path) != expected:
            raise ValueError("Saved production artifact has changed")
        return path

    def _head(self, db, pid, expected):
        job = self._read(db, pid)
        if type(expected) is not int or job["revision"] != expected:
            raise StaleRevision("Expected the current parent revision")
        return job

    def _save(self, db, job, transition=None):
        _event(job, transition)
        stages = {name: dict(result, directory=Path(result["directory"]).name)
                  for name, result in job["stages"].items()}
        db.execute("UPDATE revisions SET manifest=? WHERE owner=? AND production=? AND revision=?",
                   (_json(dict(job, stages=stages)), self.owner, job["production_id"], job["revision"]))

    def _insert(self, db, request_id, plan, style, voice, renderer, parent=None, fingerprint=None):
        if not isinstance(plan, dict) or len(_json(plan).encode()) > 1024 * 1024:
            raise ValueError("Expected a plan object of at most 1 MiB")
        pid = parent["production_id"] if parent else uuid.uuid4().hex
        rev = parent["revision"] + 1 if parent else 1
        if parent and parent["status"] in ("queued", "running"):
            parent["status"] = "superseded"
            self._save(db, parent)
        now = time.time()
        job = dict(production_id=pid, owner=self.owner, request_id=request_id,
                   revision=rev, fingerprint=fingerprint, parent_revision=rev - 1 or None,
                   plan=plan, claims=plan.get("claims", []), style=style, voice=voice,
                   renderer=renderer, created=now, updated=now, status="queued",
                   attempt=None, stage=None, stages={}, error=None, events=[])
        _event(job)
        data = _json(job)
        db.execute("INSERT INTO revisions VALUES (?, ?, ?, ?, ?)",
                   (self.owner, pid, rev, request_id, data))
        return json.loads(data)

    def _duplicate(self, db, request_id, pid=None, parent=None, fingerprint=None):
        _required("request ID", request_id)
        row = db.execute("SELECT manifest FROM revisions WHERE owner=? AND request=?",
                         (self.owner, request_id)).fetchone()
        if row:
            job = self._unpack(row[0])
            if fingerprint and job.get("fingerprint") and fingerprint != job["fingerprint"]:
                raise ValueError("Request ID already used for different inputs")
            if (pid is not None and job["production_id"] != pid) or job["parent_revision"] != parent:
                raise ValueError("Request ID already used for a different operation")
            return job

    def lookup(self, request, pid, parent, fingerprint):
        with self._db() as db:
            return self._duplicate(db,request,pid,parent,fingerprint)

    def create(self, request_id, plan, *, style=None, voice=None, renderer=None, fingerprint=None):
        fingerprint = fingerprint or cache_key(["create",plan])
        with self._db(write=True) as db:
            return self._duplicate(db, request_id, fingerprint=fingerprint) or self._insert(
                db, request_id, plan, style, voice, renderer, fingerprint=fingerprint)

    def revise(self, production_id, expected, request_id, plan, *, style=None, voice=None, renderer=None, fingerprint=None):
        """Save a fully validated replacement. Omitted settings inherit from the parent."""
        fingerprint = fingerprint or cache_key(["revise",plan,style,voice,renderer])
        with self._db(write=True) as db:
            prior = self._duplicate(db, request_id, production_id, expected, fingerprint)
            if prior:
                return prior
            parent = self._head(db, production_id, expected)
            return self._insert(db, request_id, plan,
                                parent["style"] if style is None else style,
                                parent["voice"] if voice is None else voice,
                                parent["renderer"] if renderer is None else renderer, parent, fingerprint)

    def patch(self, production_id, expected, request_id, *, entities=None, beats=None,
              claims=None, validate=None):
        """Shallow field updates by ID. Pass the authoring validator to reject invalid edits."""
        fingerprint = cache_key(["patch",entities,beats,claims])
        with self._db(write=True) as db:
            prior = self._duplicate(db, request_id, production_id, expected, fingerprint)
            if prior:
                return prior
            plan = self._head(db, production_id, expected)["plan"]
        if not (entities or beats or claims):
            raise ValueError("Supply at least one patch by ID")
        for field, updates in (("entities", entities), ("beats", beats), ("claims", claims)):
            if updates is None:
                continue
            if not isinstance(updates, dict):
                raise ValueError(f"Expected {field} changes by ID")
            for target, change in updates.items():
                matches = [item for item in plan.get(field, []) if item.get("id") == target]
                if len(matches) != 1 or not isinstance(change, dict) or not change or "id" in change:
                    raise ValueError(f"Invalid {field} patch for {target}")
                matches[0].update(change)
        if validate:
            _validate(validate(plan))
        return self.revise(production_id, expected, request_id, plan, fingerprint=fingerprint)

    def restore(self, production_id, expected, request_id, revision):
        fingerprint = cache_key(["restore",revision])
        with self._db(write=True) as db:
            prior = self._duplicate(db, request_id, production_id, expected, fingerprint)
            if prior:
                return prior
            parent = self._head(db, production_id, expected)
            source = self._read(db, production_id, revision)
            return self._insert(db, request_id, source["plan"], source["style"],
                                source["voice"], source["renderer"], parent, fingerprint)

    def cancel(self, production_id, revision):
        with self._db(write=True) as db:
            job = self._head(db, production_id, revision)
            if job["status"] in ("queued", "running"):
                job["status"] = "cancelled"
                self._save(db, job)
            return job

    def _history(self, pid):
        with self._db() as db:
            rows = db.execute("SELECT manifest FROM revisions WHERE owner=? AND production=? "
                              "ORDER BY revision DESC", (self.owner, pid))
            return [self._unpack(row[0])["stages"] for row in rows]

    def cleanup(self, production_id):
        """Remove orphaned attempts and cache folders only while no worker owns the job."""
        pid = self.get(production_id)["production_id"]
        base = _directory(self.root, pid)
        with contextlib.suppress(Busy):
            with _lock(base / "worker.lock"):
                self._prune(pid, base)

    def _prune(self, pid, base):
        history = self._history(pid)
        keep = {s["directory"] for stages in history for s in stages.values()}
        for name in ("attempts", "cache"):
            for path in _directory(base, name).iterdir():
                if re.fullmatch("[a-f0-9]{32}", path.name) and str(path) not in keep:
                    if path.resolve() == path and path.is_dir():
                        shutil.rmtree(path)
        return history

    @contextlib.contextmanager
    def run(self, production_id, revision, *, resume=False):
        """Hold the production lock through the attempt. Explicitly resume cancelled jobs."""
        pid = self.get(production_id)["production_id"]
        base = _directory(self.root, pid)
        with _lock(base / "worker.lock"):
            history = self._prune(pid, base)
            token = uuid.uuid4().hex
            with self._db(write=True) as db:
                job = self._head(db, pid, revision)
                if job["status"] == "cancelled" and not resume:
                    raise Cancelled("Production cancelled")
                if job["status"] == "completed":
                    raise ValueError("Production already completed. Create a revision to change it.")
                if job["status"] == "running":
                    # Acquiring the OS lock proves that this attempt lost its worker.
                    _event(job, "interrupted")
                job.update(status="running", attempt=token, stage=None, error=None)
                self._save(db, job)
            run = Attempt(self, pid, revision, base / "attempts" / token, history)
            try:
                run.directory.mkdir()
                yield run
                run._finish(run.outcome)
            except BaseException as exc:
                run._finish("cancelled" if isinstance(exc, Cancelled) else "failed", str(exc))
                raise
            finally:
                shutil.rmtree(run.directory, ignore_errors=True)


class Attempt:
    def __init__(self, store, pid, revision, directory, history):
        self.store, self.pid, self.revision = store, pid, revision
        self.directory = directory
        self._history = history
        self._seen = set()
        self.outcome = "completed"

    def _active(self, job):
        return (job["revision"] == self.revision and job["attempt"] == self.directory.name
                and job["status"] == "running")

    def cancelled(self):
        return not self._active(self.store.get(self.pid))

    def _current(self, db):
        job = self.store._read(db, self.pid)
        if not self._active(job):
            raise Cancelled("Production cancelled or superseded")
        return job

    def _finish(self, status, error=None):
        with self.store._db(write=True) as db:
            job = self.store._read(db, self.pid)
            if not self._active(job):
                if status not in ("cancelled", "failed"):
                    raise Cancelled("Production cancelled or superseded")
                return
            if status not in ("cancelled", "failed"):
                job["stage"] = None
                job["stages"] = {k: v for k, v in job["stages"].items() if k in self._seen}
            job.update(status=status, error=error)
            self.store._save(db, job)

    def _cached(self, name, key):
        for stages in self._history:
            hit = stages.get(name)
            if hit and hit["key"] == key:
                try:
                    if _files(Path(hit["directory"])) == hit["files"]:
                        return hit
                except (OSError, ValueError):
                    continue

    def stage(self, name, key, build, *, validate=None, export=False):
        """Run once per input key, atomically publish a directory and checkpoint its hashes."""
        _required("stage name", name)
        _required("cache key", key)
        if name in self._seen:
            raise ValueError("Use distinct stage names within an attempt")
        with self.store._db(write=True) as db:
            job = self._current(db)
            job["stage"] = name
            self.store._save(db, job)
        result = self._cached(name, key)
        work = None
        if result is None:
            token = uuid.uuid4().hex
            work = _directory(self.directory, token)
            dest = self.directory.parent.parent / "cache" / token
            exporting = export or name == "export"
            with export_lock() if exporting else contextlib.nullcontext():
                if self.cancelled():
                    raise Cancelled("Production cancelled or superseded")
                metadata = build(work, self.cancelled)
            if self.cancelled():
                raise Cancelled("Production cancelled or superseded")
            if metadata is None:
                metadata = {}
            files = _files(work)
            if not files and not metadata:
                raise ValueError("Stage produced no artifacts or metadata")
            if exporting and not any((work / f).stat().st_size for f in files):
                raise ValueError("Export produced no nonempty files")
            result = dict(key=key, directory=str(dest), files=files, metadata=metadata)
        if validate:
            _validate(validate(work or Path(result["directory"]), result["metadata"]))
        # Commit the row only after the rename. A crash in between leaves an
        # unreferenced cache directory, which the next lock holder can prune.
        with self.store._db(write=True) as db:
            job = self._current(db)
            job["stages"][name] = result
            self.store._save(db, job, "saved" if work is not None else "reused")
            if work is not None:
                os.replace(work, dest)
        self._seen.add(name)
        return result
