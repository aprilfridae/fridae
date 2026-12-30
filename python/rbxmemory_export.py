"""Private, non-destructive memory export. No network, model or application startup."""
from contextlib import closing, contextmanager
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import sqlite3
import stat
import sys
import tempfile

import rbxpaths


def private_dir():
    if sys.platform == "darwin":
        base = Path.home() / "Library/Application Support"
    elif os.name == "nt":
        base = Path(os.getenv("APPDATA") or Path.home() / "AppData/Roaming")
    else:
        base = Path(os.getenv("XDG_CONFIG_HOME") or Path.home() / ".config")
    return base / "Fridae Studios"


def _digest(data):
    return hashlib.sha256(data).hexdigest()


def _json(obj):
    return json.dumps(obj, ensure_ascii=False, indent=2, sort_keys=True).encode()


def _link(path):
    return path.is_symlink() or (hasattr(path, "is_junction") and path.is_junction())


def _private(path):
    if _link(path):
        raise ValueError("Linked archive directory")
    path.mkdir(mode=0o700, exist_ok=True)
    if os.name == "posix" and path.stat().st_mode & 0o077:
        raise ValueError("Archive directory must be private")


def _write(path, data):
    path.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
    with path.open("xb") as f:
        f.write(data)


def _read(path):
    # The inventory can race with a running editor. Do not publish a partial file.
    before = path.lstat()
    if not stat.S_ISREG(before.st_mode) or _link(path):
        raise ValueError("Expected a regular file")
    with path.open("rb") as stream:
        if not os.path.samestat(before, os.fstat(stream.fileno())):
            raise ValueError("File changed during export")
        data = stream.read()
        after = os.fstat(stream.fileno())
    if before.st_mtime_ns != after.st_mtime_ns or len(data) != before.st_size:
        raise ValueError("File changed during export")
    return data


def _sources(home, private, work, report):
    """Map only document roots. Do not copy app config, agent credentials or chat logs."""
    files = {}

    def present(path):
        try:
            path.lstat()
        except FileNotFoundError:
            return False
        if _link(path):
            report["pending"].append(str(path))
            return False
        return True

    def collect(path, key):
        if not present(path):
            return
        if path.is_dir():
            for child in sorted(path.iterdir()):
                if child.name not in (".git", ".env", "shared.env", ".lock", "__pycache__"):
                    collect(child, key + "/" + child.name)
        elif path.is_file():
            files[key] = path
        else:
            report["pending"].append(str(path))

    for name in ("Knowledge", "notes"):
        collect(home / name, name)
    # Older Studio builds kept this single file outside the notes library.
    lessons = work / "studio-lessons.md"
    if present(lessons):
        if lessons.is_file():
            files["work/studio-lessons.md"] = lessons
        else:
            report["pending"].append(str(lessons))
    for name in ("entries.json", "agreed.json", "migration.json", "sync_state.json", "memory.db"):
        path = private / "memory" / name
        if _link(path):
            raise ValueError("Linked memory store")
        if present(path):
            files["memory/" + name] = path
    for key, path in (("agents", private / "server-agents.json"), ("routines", work / "routines/routines.json")):
        if present(path):
            files[key + ".json"] = path

    # Like chat_tree::under_root, never walk through a repository link.
    # It is an exception only if no saved project or chat relies on it.
    trees = work / "trees"
    repos = sorted(trees.iterdir()) if present(trees) else []
    links = {repo for repo in repos if _link(repo)}

    def behind_link(root):
        for link in links:
            if root.is_relative_to(link):
                report["pending"].append(str(link))
                return True
        return False

    def project(root):
        if behind_link(root):
            return
        if not root.is_absolute() or not present(root) or not root.is_dir():
            report["pending"].append(str(root))
            return
        prefix = "projects/" + _digest(os.fsencode(root))
        if prefix in report["projects"]:
            return
        report["projects"][prefix] = str(root)
        for name in ("PROJECT.md", "GAME.md"):
            file = root / name
            if present(file):
                if file.is_file():
                    files[prefix + "/" + name] = file
                else:
                    report["pending"].append(str(file))
        if present(root / ".fridae"):
            collect(root / ".fridae/notes", prefix + "/.fridae/notes")
            collect(root / ".fridae/lessons.md", prefix + "/.fridae/lessons.md")

    config = home / "config.json"
    if present(config):
        for item in json.loads(_read(config)).get("projects", []):
            project(Path(item["path"]))
    for repo in repos:
        if repo not in links and present(repo) and repo.is_dir():
            for tree in sorted(repo.iterdir()):
                if present(tree) and tree.is_dir():
                    project(tree)
    # A chat may have opened a subdirectory of a repository as its project.
    chats = work / "chats/chats.db"
    if present(chats):
        with _database(chats) as db:
            if any(c[1] == "tree_json" for c in db.execute("PRAGMA table_info(chats)")):
                for (raw,) in db.execute("SELECT DISTINCT tree_json FROM chats WHERE tree_json IS NOT NULL"):
                    tree = json.loads(raw)
                    if not tree or not tree.get("path"):
                        continue
                    top = Path(tree["path"])
                    if behind_link(top) or not tree.get("sub"):
                        continue
                    sub = Path(tree["sub"])
                    if (str(top) in report["projects"].values() and not sub.anchor and ".." not in sub.parts
                            and (top / sub).resolve().is_relative_to(top.resolve())):
                        project(top / sub)
    if links:
        report["unmanaged_worktree_links"] = sorted(set(map(str, links)) - set(report["pending"]))
    return files


@contextmanager
def _database(path, immutable=False):
    suffix = "?mode=ro" + ("&immutable=1" if immutable else "")
    with closing(sqlite3.connect(path.absolute().as_uri() + suffix, uri=True)) as db:
        db.execute("PRAGMA trusted_schema=OFF")
        yield db


def _backup(src, dest):
    for ext in ("", "-wal", "-shm", "-journal"):
        if _link(Path(str(src) + ext)):
            raise ValueError("Linked database")
    dest.parent.mkdir(mode=0o700, exist_ok=True)
    with _database(src) as db, closing(sqlite3.connect(dest)) as copy:
        db.backup(copy)
        copy.execute("PRAGMA journal_mode=DELETE")
        if copy.execute("PRAGMA integrity_check").fetchall() != [("ok",)]:
            raise ValueError("Incomplete SQLite snapshot")
        copy.row_factory = sqlite3.Row
        return [dict(row) for row in copy.execute("SELECT * FROM memory_entries ORDER BY id")]


def _documents(stage, records, report):
    # IDs, titles and filenames from the old store are untrusted. Never use them as paths.
    for i, row in enumerate(records):
        if row.get("deleted"):
            report["deleted"] += 1
            continue
        key = "entries/%06d.md" % i
        _write(stage / key, row["content"].encode("utf-8"))
        report["entries"][key] = {k: v for k, v in row.items() if k != "content"}
        report["live"] += 1


def _hashes(folder):
    return {p.relative_to(folder).as_posix(): _digest(_read(p)) for p in sorted(folder.rglob("*"))
            if p != folder / "manifest.json" and not p.is_dir()}


def verify(folder):
    """Read the snapshot independently. The directory name authenticates the manifest checksum."""
    if _link(folder):
        raise ValueError("Linked snapshot")
    data = _read(folder / "manifest.json")
    if _digest(data) != folder.name:
        raise ValueError("Manifest checksum mismatch")
    report = json.loads(data)
    if report["format"] != 1 or report["sha256"] != _hashes(folder):
        raise ValueError("Snapshot contents changed")
    return report


def snapshot(home, private, work, dry_run=False):
    memory = private / "memory"
    if _link(private) or _link(memory):
        raise ValueError("Linked private directory")
    report = {"format": 1, "projects": {}, "entries": {}, "live": 0, "deleted": 0, "pending": []}
    sources = _sources(home, private, work, report)
    if dry_run:
        return {"projects": len(report["projects"]), "files": len(sources), "pending": len(report["pending"])}
    parent = memory / "exports"
    private.mkdir(mode=0o700, parents=True, exist_ok=True)
    _private(memory)
    _private(parent)
    stage = Path(tempfile.mkdtemp(dir=parent, prefix=".partial-"))
    try:
        records = []
        for key, path in sources.items():
            if key == "memory/memory.db":
                records = _backup(path, stage / key)
                continue
            data = _read(path)
            if key in ("agents.json", "routines.json"):
                kind = Path(key).stem
                obj = json.loads(data)
                items = obj if isinstance(obj, list) else obj[kind]
                data = _json([{k: row[k] for k in ("id", "name", "project", "notepad", "reflections") if k in row}
                              for row in items])
            _write(stage / key, data)
        if "memory/memory.db" not in sources and "memory/entries.json" in sources:
            legacy = json.loads(_read(stage / "memory/entries.json"))
            records = legacy if isinstance(legacy, list) else legacy["entries"]
        _documents(stage, records, report)
        report["pending"] = sorted(set(report["pending"]))
        report["sha256"] = _hashes(stage)
        manifest = _json(report)
        _write(stage / "manifest.json", manifest)
        if os.name == "posix":
            for item in stage.rglob("*"):
                item.chmod(0o700 if item.is_dir() else 0o600)
        dest = parent / _digest(manifest)
        if not dest.exists():
            stage.rename(dest)
        verify(dest)
        return dest
    finally:
        if stage.exists():
            shutil.rmtree(stage)


def _create_private(path, data):
    # Publish only a complete file. Do not replace a racing editor's version.
    fd, name = tempfile.mkstemp(dir=path.parent, prefix=".memory-")
    try:
        with os.fdopen(fd, "wb") as f:
            f.write(data)
            f.flush()
            os.fsync(f.fileno())
        try:
            os.link(name, path)
        except FileExistsError:
            return False
        return True
    finally:
        os.unlink(name)


def _preferences(dest, report, private):
    from rbxlearn import scan

    user = private / "USER.md"
    if _link(user) or (user.exists() and not user.is_file()):
        raise ValueError("Invalid USER.md")
    if user.exists():
        return "preserved"

    # Only the dedicated global rule document is eligible. No inferred profiles,
    # project notes, job transcripts or AI-generated summaries enter USER.md.
    candidates = []
    for key, row in report["entries"].items():
        if row.get("id") == "rule/global" and row.get("kind") == "rule" and not row.get("project"):
            candidates.append(_read(dest / key).decode("utf-8-sig").strip())
    for key in ("Knowledge/House rules.md", "notes/House rules.md"):
        if key in report["sha256"]:
            text = _read(dest / key).decode("utf-8-sig").strip()
            candidates.append(re.sub(r"^# House rules(?:\r?\n|$)", "", text).strip())
    if not any(candidates):
        return "empty"

    # A tombstone in the canonical store wins over a lingering older file.
    if "memory/memory.db" in report["sha256"]:
        with _database(dest / "memory/memory.db", immutable=True) as db:
            if db.execute("SELECT 1 FROM memory_entries WHERE id = 'rule/global' AND deleted").fetchone():
                return "review"
    elif "memory/entries.json" in report["sha256"]:
        old = json.loads(_read(dest / "memory/entries.json"))
        rows = old if isinstance(old, list) else old["entries"]
        if any(row.get("id") == "rule/global" and row.get("deleted") for row in rows):
            return "review"

    versions = {s.replace("\r\n", "\n") for s in candidates}
    if len(versions) != 1:
        return "review"
    content = "# Preferences\n\n" + versions.pop() + "\n"
    encoded = content.encode()
    if len(encoded) > 4096 or len(content.splitlines()) > 40 or "\0" in content or scan(content):
        return "review"
    return "created" if _create_private(user, encoded) else "preserved"


def prepare(home, private, work):
    """One verified cutover per installation. Never mutate an existing project or legacy file."""
    memory = private / "memory"
    marker = memory / "markdown-ready.json"
    if any(_link(p) for p in (private, memory, marker, memory / "exports")):
        raise ValueError("Linked migration path")
    if marker.exists():
        saved = json.loads(_read(marker))
        key = saved["archive"]
        if not re.fullmatch(r"[a-f0-9]{64}", key):
            raise ValueError("Invalid snapshot id")
        dest = memory / "exports" / key
        if verify(dest)["pending"]:
            raise ValueError("Incomplete snapshot")
        return saved
    dest = snapshot(home, private, work)
    report = verify(dest)
    if report["pending"]:
        raise ValueError("Some memory sources are unavailable")
    result = {"archive": dest.name, "preferences": _preferences(dest, report, private)}
    if not _create_private(marker, _json(result)):
        return prepare(home, private, work)
    return result


def command(args):
    if args.prepare and not (rbxpaths.FROZEN or args.installed):
        raise rbxpaths.KitError("Use --installed to prepare this account from a source checkout.")
    home = Path.home() / "Documents/Fridae Studios" if args.installed else Path(rbxpaths.HOME_DIR)
    work = home / "work" if args.installed else Path(rbxpaths.WORK)
    private = private_dir()
    try:
        if args.prepare:
            print(json.dumps(prepare(home, private, work)))
            return
        if args.verify:
            if not re.fullmatch(r"[a-f0-9]{64}", args.verify):
                raise ValueError("Invalid archive ID")
            dest = private / "memory/exports" / args.verify
        elif args.dry_run:
            print(json.dumps(snapshot(home, private, work, dry_run=True)))
            return
        else:
            dest = snapshot(home, private, work)
        report = verify(dest)
        print(json.dumps({"archive": dest.name, "live": report["live"], "deleted": report["deleted"],
                          "files": len(report["sha256"]), "projects": len(report["projects"]),
                          "pending": len(report["pending"])}))
    except (OSError, sqlite3.Error, ValueError, KeyError, TypeError) as exc:
        raise rbxpaths.KitError("Memory export failed (%s). Originals retained." % type(exc).__name__) from None


def register(sub):
    p = sub.add_parser("memory-export", help="Back up memory on this computer without changing originals")
    p.add_argument("--installed", action="store_true", help="use the installed app's data from a source checkout")
    group = p.add_mutually_exclusive_group()
    group.add_argument("--prepare", action="store_true", help="verify a snapshot and seed missing USER.md once")
    group.add_argument("--dry-run", action="store_true")
    group.add_argument("--verify", metavar="ARCHIVE_ID")
    p.set_defaults(fn=command)
