"""Studio mode's expert roster loader and merger (kit roster.json + project overrides)."""
import json, os, re

import rbxpaths
from rbxpaths import KitError

MAX_TEXT = 16000
KEYS = ("id", "name", "job", "stage", "guides", "tools", "kind", "writes")
_ID = re.compile(r"^[a-z0-9][a-z0-9-]*$")

def kit_dir():
    return os.path.join(rbxpaths.KIT, "vault", "Fridae", "Team")

def project_dir(project):
    return os.path.join(project, ".fridae", "team")

def _read(path, required):
    try:
        with open(path, encoding="utf-8") as f:
            data = json.load(f)
    except FileNotFoundError:
        if required:
            raise KitError("The team roster is missing: %s." % path)
        return []
    except (OSError, ValueError) as e:
        raise KitError("The team roster %s could not be read: %s." % (path, e))
    if not isinstance(data, list):
        raise KitError("The team roster %s must be a JSON list of experts." % path)
    seen = set()
    for e in data:
        if not isinstance(e, dict) or not isinstance(e.get("id"), str) or not _ID.match(e["id"]):
            raise KitError("Every entry in the team roster %s needs an 'id' of lowercase letters, digits and dashes "
                           "(found %r)." % (path, e.get("id") if isinstance(e, dict) else e))
        if e["id"] in seen:
            raise KitError("The team roster %s lists the expert %r twice." % (path, e["id"]))
        seen.add(e["id"])
    return data

def _check(entry, path):
    import rbxkit_mcp, rbxstage

    def bad(field, why):
        raise KitError("The team roster %s: expert %r, field %r %s." % (path, entry["id"], field, why))

    for k in ("name", "job", "stage"):
        if not isinstance(entry.get(k), str) or not entry[k].strip():
            bad(k, "must be a non-empty string")
    if entry["stage"] not in rbxstage.STAGES and entry["stage"] != "all":
        bad("stage", "must be one of %s or all (found %r)" % (", ".join(rbxstage.STAGES), entry["stage"]))
    for k in ("guides", "tools"):
        v = entry.get(k)
        if not isinstance(v, list) or not all(isinstance(x, str) and x for x in v):
            bad(k, "must be a list of names")
    unknown = [g for g in entry["guides"] if g not in rbxkit_mcp.KIT_GUIDES]
    if unknown:
        bad("guides", "names guides that do not exist: %s" % ", ".join(unknown))
    kinds = ("worker", "critic", "lead") if entry["id"] == "lead" else ("worker", "critic")
    if entry.get("kind") not in kinds:
        bad("kind", "must be %s (found %r)" % (" or ".join(kinds), entry.get("kind")))
    if not isinstance(entry.get("writes"), bool):
        bad("writes", "must be true or false (found %r)" % (entry.get("writes"),))

def load(project=None):
    path = os.path.join(kit_dir(), "roster.json")
    kit = _read(path, True)
    for e in kit:
        missing = [k for k in KEYS if k not in e]
        if missing:
            raise KitError("The team roster %s: expert %r is missing %s." % (path, e["id"], ", ".join(missing)))
    roster = [{k: e[k] for k in KEYS} for e in kit]
    source = {e["id"]: path for e in roster}
    if project:
        path = os.path.join(project_dir(project), "roster.json")
        by_id = {e["id"]: e for e in roster}
        for e in _read(path, False):
            if e["id"] in by_id:
                by_id[e["id"]].update({k: v for k, v in e.items() if k in KEYS})
            else:
                missing = [k for k in KEYS if k not in e]
                if missing:
                    raise KitError("The team roster %s adds the expert %r, which needs %s." % (path, e["id"], ", ".join(missing)))
                entry = {k: e[k] for k in KEYS}
                roster.append(entry)
                by_id[e["id"]] = entry
            source[e["id"]] = path
    for e in roster:
        _check(e, source[e["id"]])
    return roster

def expert(expert_id, project=None):
    roster = load(project)
    found = [e for e in roster if e["id"] == (expert_id or "").strip()]
    if not found:
        raise KitError("No expert %r. The team is: %s." % (expert_id, ", ".join(e["id"] for e in roster)))
    entry = dict(found[0])
    paths = ([os.path.join(project_dir(project), "experts", entry["id"] + ".md")] if project else []) + [
        os.path.join(kit_dir(), entry["id"] + ".md")]
    for p in paths:
        try:
            with open(p, encoding="utf-8") as f:
                entry["text"] = f.read()
            if len(entry["text"]) > MAX_TEXT:
                raise KitError("The instructions for %s (%s) are %d characters long; keep them to %s or fewer." % (
                    entry["id"], p, len(entry["text"]), format(MAX_TEXT, ",")))
            return entry
        except FileNotFoundError:
            continue
        except OSError as e:
            raise KitError("The instructions for %s could not be read (%s): %s." % (entry["id"], p, e))
    raise KitError("The expert %r has no instruction file (looked for %s)." % (entry["id"], " and ".join(paths)))
