"""Explicit-save Style Guides for Fridae Shorts (`<work>/shorts/style-guides/`).

Style guides are saved only when the user explicitly asks to save a style guide after refining a
short they like. Never auto-saves or auto-updates guides unless the user explicitly asks.
"""
from __future__ import annotations

import json
import os
import re
import shutil
import subprocess
import time
import urllib.parse
import uuid
from typing import Any

import rbxpaths

_SAFE_ID_RE = re.compile(r"^[a-zA-Z0-9][a-zA-Z0-9._-]{0,63}$")
_URL_RE = re.compile(r"^https?://", re.I)
_TIKTOK_HANDLE_RE = re.compile(r"tiktok\.com/(@[a-zA-Z0-9._-]+)", re.I)
_IG_RE = re.compile(r"instagram\.com/(?:reel|p|tv)/([a-zA-Z0-9_-]+)", re.I)
_YT_RE = re.compile(r"(?:youtube\.com/(?:shorts/|watch\?v=)|youtu\.be/)([a-zA-Z0-9_-]{6,})", re.I)

DEFAULT_RULES = {
    "hook": "Open with visual motion or clear focal subject in the first 0.6s",
    "pacing": "Beat-aligned 1.2s–2.0s shots with tight transitions",
    "captions": "Clean readable sans-serif captions inside the lower safe zone",
    "voice": "Supertonic 3 or natural clip audio matching the project pick",
    "audio": "-16 LUFS mastered voice over ducked music bed",
}


def guides_dir() -> str:
    d = os.path.join(rbxpaths.WORK, "shorts", "style-guides")
    os.makedirs(d, exist_ok=True)
    return d


def _trash_dir() -> str:
    d = os.path.join(guides_dir(), ".trash")
    os.makedirs(d, exist_ok=True)
    return d


def _receipts_dir() -> str:
    d = os.path.join(guides_dir(), ".receipts")
    os.makedirs(d, exist_ok=True)
    return d


def _now_iso() -> str:
    return time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())


def _safe_id(gid: str) -> str:
    s = str(gid or "").strip()
    if not _SAFE_ID_RE.match(s):
        raise ValueError(f"Invalid style guide id: {gid!r}")
    return s


def _slug(name: str) -> str:
    s = re.sub(r"[^a-z0-9]+", "-", str(name or "").lower()).strip("-")[:36]
    return f"sg-{s or 'style'}-{uuid.uuid4().hex[:6]}"


def _normalize_ref(ref: Any) -> dict | None:
    if isinstance(ref, str):
        raw = ref.strip()
        if not raw:
            return None
        if _URL_RE.match(raw):
            return _parse_url_ref(raw)
        return {"kind": "clip", "label": os.path.basename(raw) or raw, "path": raw}
    if isinstance(ref, dict):
        url = str(ref.get("url") or "").strip()
        path = str(ref.get("path") or "").strip()
        if url and _URL_RE.match(url):
            base = _parse_url_ref(url)
            if ref.get("label"):
                base["label"] = str(ref["label"]).strip()[:120]
            if ref.get("notes"):
                base["notes"] = str(ref["notes"]).strip()[:300]
            return base
        if path:
            return {
                "kind": "clip",
                "label": str(ref.get("label") or os.path.basename(path) or path).strip()[:120],
                "path": path,
            }
    return None


def _parse_url_ref(url: str) -> dict:
    parsed = urllib.parse.urlparse(url)
    host = (parsed.netloc or "").lower()
    if "tiktok.com" in host:
        m = _TIKTOK_HANDLE_RE.search(url)
        handle = m.group(1) if m else "TikTok"
        return {"kind": "tiktok", "label": f"{handle} · TikTok reference", "url": url}
    if "instagram.com" in host:
        m = _IG_RE.search(url)
        code = m.group(1) if m else "Reel"
        return {"kind": "instagram", "label": f"Instagram Reel · {code[:10]}", "url": url}
    if "youtube.com" in host or "youtu.be" in host:
        m = _YT_RE.search(url)
        vid = m.group(1) if m else "Short"
        return {"kind": "youtube", "label": f"YouTube Short · {vid[:11]}", "url": url}
    return {"kind": "link", "label": host or "Video reference", "url": url}


def _probe_url_meta(url: str) -> dict:
    """Best-effort metadata fetch for TikTok/Reel/Short URLs via yt-dlp when installed."""
    ytdlp = shutil.which("yt-dlp")
    if not ytdlp:
        return {}
    try:
        r = subprocess.run(
            [ytdlp, "--no-download", "--dump-single-json", "--no-warnings", "--socket-timeout", "10", url],
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=20,
            creationflags=rbxpaths.no_window(),
        )
        if r.returncode != 0 or not (r.stdout or "").strip():
            return {}
        data = json.loads(r.stdout.strip().splitlines()[-1])
        return {
            "title": str(data.get("title") or "")[:120],
            "uploader": str(data.get("uploader") or data.get("channel") or "")[:60],
            "duration": data.get("duration"),
            "description": str(data.get("description") or "")[:240],
        }
    except Exception:
        return {}


def _analyze_local_clip(path: str) -> dict:
    """Extract pacing/shot-length metrics from a local reference video when promo engine is ready."""
    if not path or not os.path.isfile(path):
        return {}
    try:
        from rbxpromo import engine, reference
        if not engine.status().get("ready"):
            return {}
        info = reference.analyse(path)
        return {
            "duration": info.get("duration"),
            "median_shot": info.get("median_shot"),
            "cuts": len(info.get("cuts") or []),
            "bpm": info.get("bpm"),
        }
    except Exception:
        return {}


def _guide_path(gid: str) -> str:
    return os.path.join(guides_dir(), f"{_safe_id(gid)}.json")


def _emit_receipt(guide: dict) -> None:
    agent_id = os.environ.get("RBXKIT_AGENT_ID", "").strip()
    if not agent_id:
        return
    receipt = {
        "agent": agent_id,
        "id": guide["id"],
        "name": guide["name"],
        "summary": guide.get("description") or guide["name"],
        "saved_from": guide.get("saved_from") or "",
        "saved_at": guide.get("saved_at") or int(time.time()),
    }
    rbxpaths.write_json(os.path.join(_receipts_dir(), f"{guide['id']}.json"), receipt)


def _write_index() -> None:
    items = list_guides()
    lines = ["# Shorts Style Guides", ""]
    if not items:
        lines.append("No style guides saved yet. Refine a short until you like it, then ask the chat to save its style.")
    for g in items:
        lines.append(f"## {g['name']} (`{g['id']}`)")
        if g.get("description"):
            lines.append(g["description"])
        if g.get("saved_from"):
            lines.append(f"- Saved from: {g['saved_from']}")
        for rk, rv in (g.get("rules") or {}).items():
            if rv:
                lines.append(f"- **{rk.title()}:** {rv}")
        for les in (g.get("recent_lessons") or [])[:5]:
            lines.append(f"  - Note: {les}")
        lines.append("")
    rbxpaths.write_atomic(os.path.join(guides_dir(), "INDEX.md"), "\n".join(lines).strip() + "\n")


def list_guides() -> list[dict]:
    root = guides_dir()
    out: list[dict] = []
    for name in sorted(os.listdir(root)):
        if not name.endswith(".json"):
            continue
        data = rbxpaths.read_json(os.path.join(root, name))
        if isinstance(data, dict) and data.get("id") and data.get("name"):
            out.append(data)
    out.sort(key=lambda g: str(g.get("updated_at") or ""), reverse=True)
    return out


def get_guide(gid: str) -> dict | None:
    data = rbxpaths.read_json(_guide_path(gid))
    return data if isinstance(data, dict) else None


def create_guide(
    name: str,
    description: str = "",
    references: list[Any] | None = None,
    rules: dict[str, str] | None = None,
    auto_learn: bool = False,
    lessons: list[str] | None = None,
    saved_from: str = "",
    emit_receipt: bool = False,
) -> dict:
    clean_name = str(name or "").strip()[:80]
    if not clean_name:
        raise ValueError("Give the style guide a short name.")
    gid = _slug(clean_name)
    norm_refs = [r for r in (_normalize_ref(x) for x in (references or [])) if r]
    merged_rules = dict(DEFAULT_RULES)
    for k, v in (rules or {}).items():
        if k in merged_rules and str(v or "").strip():
            merged_rules[k] = str(v).strip()[:300]
    clean_lessons = [str(x).strip()[:240] for x in (lessons or []) if str(x or "").strip()][:12]
    guide: dict[str, Any] = {
        "id": gid,
        "name": clean_name,
        "description": str(description or "").strip()[:400],
        "auto_learn": bool(auto_learn),
        "learned_from_count": max(1, len(norm_refs)) if (norm_refs or clean_lessons) else 1,
        "created_at": _now_iso(),
        "updated_at": _now_iso(),
        "saved_at": int(time.time()),
        "references": norm_refs[:20],
        "rules": merged_rules,
        "recent_lessons": clean_lessons,
    }
    clean_from = str(saved_from or "").strip()[:120]
    if clean_from:
        guide["saved_from"] = clean_from
    rbxpaths.write_json(_guide_path(gid), guide)
    _write_index()
    if emit_receipt:
        _emit_receipt(guide)
    return guide


def create_from_references(
    name: str = "",
    prompt: str = "",
    references: list[Any] | None = None,
    rules: dict[str, str] | None = None,
    auto_learn: bool = False,
    probe_network: bool = True,
    saved_from: str = "",
    emit_receipt: bool = False,
) -> dict:
    """Create a Style Guide explicitly requested by the user from a refined short, prompt, or references."""
    norm_refs = [r for r in (_normalize_ref(x) for x in (references or [])) if r]
    clean_prompt = str(prompt or "").strip()
    if not norm_refs and not clean_prompt and not str(name or "").strip():
        raise ValueError("Provide a style name, plain-English description, or at least one reference.")

    merged = dict(DEFAULT_RULES)
    lessons: list[str] = []
    medians: list[float] = []
    bpms: list[float] = []

    for ref in norm_refs:
        if ref.get("kind") == "clip" and ref.get("path"):
            m = _analyze_local_clip(ref["path"])
            if m.get("median_shot"):
                medians.append(float(m["median_shot"]))
            if m.get("bpm"):
                bpms.append(float(m["bpm"]))
            if m.get("duration"):
                ref["duration"] = round(float(m["duration"]), 2)
        elif probe_network and ref.get("url"):
            meta = _probe_url_meta(ref["url"])
            if meta.get("title"):
                uploader = meta.get("uploader") or ref.get("kind", "ref").title()
                ref["label"] = f"{uploader} · {meta['title'][:48]}"
                ref["duration"] = meta.get("duration")

    if medians:
        med = sum(medians) / len(medians)
        if med <= 1.1:
            merged["pacing"] = f"Fast snappy cuts averaging {med:.1f}s per shot"
        elif med >= 2.2:
            merged["pacing"] = f"Unhurried atmospheric shots averaging {med:.1f}s per shot"
        else:
            merged["pacing"] = f"Balanced rhythmic cuts averaging {med:.1f}s per shot"
        lessons.append(f"Measured median shot length {med:.1f}s from reference footage")
    if bpms:
        bpm = sum(bpms) / len(bpms)
        lessons.append(f"Matched music energy near {int(round(bpm))} BPM")

    low = clean_prompt.lower()
    if any(w in low for w in ("quiet", "calm", "moody", "cinematic", "atmospheric", "slow")):
        merged["hook"] = "Hold establishing frame 0.8s–1.2s with subtle build before first cut"
        merged["voice"] = "Caramel-2 Female · thinking tone · <p:500> breathing room"
    elif any(w in low for w in ("fast", "hype", "punchy", "energetic", "viral", "snappy")):
        merged["hook"] = "Instant visual hook + punchy headline in the first 0.4s"
        merged["voice"] = "Caramel-2 Male · excited tone · crisp cadence"
    elif any(w in low for w in ("devlog", "walkthrough", "demo", "tutorial", "clean")):
        merged["hook"] = "Show the finished feature first in 0.5s with a concise title"
        merged["captions"] = "Clean high-contrast sans-serif highlights in lower safe zone"

    for k, v in (rules or {}).items():
        if k in merged and str(v or "").strip():
            merged[k] = str(v).strip()[:300]

    if clean_prompt:
        lessons.insert(0, f"Creator direction: {clean_prompt[:180]}")

    inferred_name = str(name or "").strip()
    if not inferred_name:
        if clean_prompt:
            words = re.findall(r"[A-Za-z0-9]+", clean_prompt)[:4]
            inferred_name = " ".join(w.capitalize() for w in words) + " Style"
        elif norm_refs:
            inferred_name = f"{norm_refs[0]['label'].split('·')[0].strip()} Style"
        else:
            inferred_name = "Saved Shorts Style"

    return create_guide(
        name=inferred_name,
        description=clean_prompt or f"Saved from {len(norm_refs)} reference(s).",
        references=norm_refs,
        rules=merged,
        auto_learn=auto_learn,
        lessons=lessons,
        saved_from=saved_from,
        emit_receipt=emit_receipt,
    )


def update_guide(gid: str, **patch: Any) -> dict:
    guide = get_guide(gid)
    if not guide:
        raise ValueError(f"No style guide called {gid!r}.")
    if "name" in patch and str(patch["name"] or "").strip():
        guide["name"] = str(patch["name"]).strip()[:80]
    if "description" in patch and patch["description"] is not None:
        guide["description"] = str(patch["description"]).strip()[:400]
    if "saved_from" in patch and str(patch["saved_from"] or "").strip():
        guide["saved_from"] = str(patch["saved_from"]).strip()[:120]
    if "auto_learn" in patch and patch["auto_learn"] is not None:
        guide["auto_learn"] = bool(patch["auto_learn"])
    if isinstance(patch.get("rules"), dict):
        rules = dict(guide.get("rules") or DEFAULT_RULES)
        for k, v in patch["rules"].items():
            if k in DEFAULT_RULES and v is not None:
                rules[k] = str(v).strip()[:300]
        guide["rules"] = rules
    if isinstance(patch.get("add_references"), list):
        existing = list(guide.get("references") or [])
        seen = {r.get("url") or r.get("path") for r in existing}
        for raw in patch["add_references"]:
            nr = _normalize_ref(raw)
            key = nr and (nr.get("url") or nr.get("path"))
            if nr and key not in seen:
                existing.append(nr)
                seen.add(key)
        guide["references"] = existing[:20]
    guide["updated_at"] = _now_iso()
    rbxpaths.write_json(_guide_path(gid), guide)
    _write_index()
    return guide


def learn_from_short(
    gid: str,
    lesson: str = "",
    rules_patch: dict[str, str] | None = None,
    source_title: str = "",
    references: list[Any] | None = None,
    explicit: bool = True,
) -> dict | None:
    """Update a Style Guide when explicitly requested by the user (or if auto_learn is enabled)."""
    guide = get_guide(gid)
    if not guide or (not explicit and not guide.get("auto_learn", False)):
        return guide
    lessons = list(guide.get("recent_lessons") or [])
    clean = str(lesson or "").strip()[:220]
    if clean:
        suffix = f" (from {source_title.strip()[:48]})" if source_title and source_title.strip() not in clean else ""
        entry = (clean + suffix)[:240]
        if entry not in lessons:
            lessons.insert(0, entry)
    guide["recent_lessons"] = lessons[:12]
    guide["learned_from_count"] = int(guide.get("learned_from_count") or 0) + 1
    if isinstance(rules_patch, dict):
        rules = dict(guide.get("rules") or DEFAULT_RULES)
        for k, v in rules_patch.items():
            if k in DEFAULT_RULES and str(v or "").strip():
                rules[k] = str(v).strip()[:300]
        guide["rules"] = rules
    if references:
        existing = list(guide.get("references") or [])
        seen = {r.get("url") or r.get("path") for r in existing}
        for raw in references:
            nr = _normalize_ref(raw)
            key = nr and (nr.get("url") or nr.get("path"))
            if nr and key not in seen:
                existing.append(nr)
                seen.add(key)
        guide["references"] = existing[:20]
    guide["updated_at"] = _now_iso()
    rbxpaths.write_json(_guide_path(gid), guide)
    _write_index()
    return guide


def delete_guide(gid: str) -> bool:
    sid = _safe_id(gid)
    path = _guide_path(sid)
    if not os.path.isfile(path):
        return False
    shutil.copy2(path, os.path.join(_trash_dir(), f"{sid}.json"))
    os.remove(path)
    _write_index()
    return True


def restore_guide(gid: str) -> dict | None:
    sid = _safe_id(gid)
    trashed = os.path.join(_trash_dir(), f"{sid}.json")
    if not os.path.isfile(trashed):
        return None
    data = rbxpaths.read_json(trashed)
    if not isinstance(data, dict) or not data.get("id"):
        return None
    rbxpaths.write_json(_guide_path(sid), data)
    os.remove(trashed)
    _write_index()
    return data
