"""Social Connections (YouTube, Instagram, TikTok) & Scheduled Video Publishing for Fridae Shorts.

Credentials are read from FRIDAE_SHORTS_CONNECTIONS_FILE (injected automatically into every agent
and chat by Fridae so agents start authenticated without credential hunting). Never exposes raw
tokens or secrets to callers or UI responses.

Platform scheduling architecture:
- YouTube (Data API v3): native scheduled publishing via videos.insert (`privacyStatus: "private"` +
  `status.publishAt` ISO-8601 UTC timestamp).
- Instagram (Instagram Graph API): no native future timestamp on Reels API; Fridae's background
  scheduler executes container creation -> status poll -> media_publish at `publish_at`.
- TikTok (Content Posting API): no native publish_at; Fridae's background scheduler executes Direct
  Post (`/v2/post/publish/video/init/`, audited apps) or Creator Inbox Draft
  (`/v2/post/publish/inbox/video/init/`, works immediately).
"""
from __future__ import annotations

import json
import os
import re
import time
import urllib.error
import urllib.parse
import urllib.request
import uuid
from datetime import datetime, timezone
from typing import Any

import rbxpaths

PLATFORMS = ("youtube", "instagram", "tiktok")
USER_AGENT = "fridae-studios"
_ISO_RE = re.compile(r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}(?::\d{2})?(?:\.\d+)?(?:Z|[+-]\d{2}:\d{2})$")

PLATFORM_META = {
    "youtube": {
        "platform": "youtube",
        "name": "YouTube",
        "schedule_mode": "native_api",
        "schedule_label": "Native scheduled publishing (publishAt)",
        "schedule_note": "Uploads privately via YouTube Data API v3 with status.publishAt so YouTube publishes automatically even when your computer is off.",
        "scopes": ["youtube.upload", "youtube.readonly"],
    },
    "instagram": {
        "platform": "instagram",
        "name": "Instagram",
        "schedule_mode": "fridae_scheduler",
        "schedule_label": "Scheduled via Fridae Server (Reels Graph API)",
        "schedule_note": "Instagram Graph API has no native future timestamp; Fridae's always-on scheduler creates the Reel container and publishes on schedule.",
        "scopes": ["instagram_content_publish", "instagram_basic"],
    },
    "tiktok": {
        "platform": "tiktok",
        "name": "TikTok",
        "schedule_mode": "fridae_scheduler_or_inbox",
        "schedule_label": "Fridae Server schedule or TikTok Inbox Draft",
        "schedule_note": "TikTok Content Posting API has no native publish_at; Fridae schedules Direct Post (audited apps) or pushes a draft to your TikTok mobile inbox.",
        "scopes": ["video.upload", "video.publish"],
    },
}


def connections_file() -> str:
    env = os.environ.get("FRIDAE_SHORTS_CONNECTIONS_FILE", "").strip()
    if env:
        return env
    return os.path.join(rbxpaths.WORK, "shorts", "connections.json")


def schedules_file() -> str:
    return os.path.join(rbxpaths.WORK, "shorts", "schedules.json")


def _now_utc() -> datetime:
    return datetime.now(timezone.utc)


def _now_iso() -> str:
    return _now_utc().strftime("%Y-%m-%dT%H:%M:%SZ")


def parse_publish_at(raw: str) -> str:
    s = str(raw or "").strip()
    if not _ISO_RE.match(s):
        raise ValueError("publish_at must be an ISO-8601 timestamp (e.g. 2026-12-18T17:00:00Z or 2026-12-18T17:00:00-08:00).")
    dt = datetime.fromisoformat(s.replace("Z", "+00:00")).astimezone(timezone.utc)
    return dt.strftime("%Y-%m-%dT%H:%M:%SZ")


def _load_raw_connections() -> dict[str, dict]:
    data = rbxpaths.read_json(connections_file())
    if isinstance(data, dict) and isinstance(data.get("platforms"), dict):
        return data["platforms"]
    return {}


def list_connections() -> list[dict]:
    """Return sanitized connection statuses (never returns tokens/secrets)."""
    raw = _load_raw_connections()
    out: list[dict] = []
    for pid in PLATFORMS:
        meta = dict(PLATFORM_META[pid])
        rec = raw.get(pid) if isinstance(raw.get(pid), dict) else {}
        connected = bool(rec.get("connected"))
        meta.update({
            "connected": connected,
            "handle": str(rec.get("handle") or ""),
            "account_name": str(rec.get("account_name") or ""),
            "last_checked": str(rec.get("last_checked") or ""),
            "has_token": bool(rec.get("access_token")),
            "agent_access": "All chats & agents authenticated" if connected else "Connect once in Settings -> Connections to enable in every chat",
        })
        out.append(meta)
    return out


def _load_schedules() -> list[dict]:
    data = rbxpaths.read_json(schedules_file())
    if isinstance(data, dict) and isinstance(data.get("items"), list):
        return data["items"]
    return []


def _save_schedules(items: list[dict]) -> None:
    os.makedirs(os.path.dirname(schedules_file()), exist_ok=True)
    rbxpaths.write_json(schedules_file(), {"items": items})


def list_scheduled(chat_id: str = "") -> list[dict]:
    items = _load_schedules()
    want = str(chat_id or "").strip()
    if want:
        items = [x for x in items if x.get("chat_id") == want]
    items.sort(key=lambda x: str(x.get("publish_at") or ""))
    return items


def _resolve_video(short_id: str = "", video_path: str = "") -> tuple[str, str]:
    """Resolve a real local video file from either a card id or explicit video path."""
    if video_path:
        vp = os.path.abspath(video_path)
        if os.path.isfile(vp):
            return vp, os.path.splitext(os.path.basename(vp))[0]
        raise ValueError(f"Video file not found: {video_path}")
    if short_id:
        card_path = os.path.join(rbxpaths.WORK, "promo-cards", f"{os.path.basename(short_id)}.json")
        card = rbxpaths.read_json(card_path)
        if isinstance(card, dict) and card.get("video") and os.path.isfile(card["video"]):
            return os.path.abspath(card["video"]), str(card.get("title") or short_id)
        raise ValueError(f"No finished Short found with id {short_id!r}.")
    raise ValueError("Provide either 'short_id' or 'video_path' to schedule a video.")


def _http_json(url: str, data: dict | bytes | None = None, headers: dict[str, str] | None = None,
               method: str | None = None, timeout: int = 60) -> tuple[int, dict, dict]:
    hdrs = {"User-Agent": USER_AGENT, **(headers or {})}
    payload = None
    if isinstance(data, dict):
        payload = json.dumps(data).encode("utf-8")
        hdrs.setdefault("Content-Type", "application/json; charset=utf-8")
    elif isinstance(data, (bytes, bytearray)):
        payload = bytes(data)
    req = urllib.request.Request(url, data=payload, headers=hdrs, method=method or ("POST" if payload is not None else "GET"))
    try:
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            raw = resp.read().decode("utf-8", "replace")
            return resp.status, dict(resp.headers.items()), (json.loads(raw) if raw.strip().startswith("{") else {"raw": raw})
    except urllib.error.HTTPError as exc:
        raw = exc.read().decode("utf-8", "replace") if exc.fp else str(exc)
        raise RuntimeError(f"HTTP {exc.code}: {raw[:300]}") from exc
    except urllib.error.URLError as exc:
        raise RuntimeError(f"Network error: {exc.reason}") from exc


# ------------------------------------------------------------------ real platform uploaders

def upload_youtube(video_path: str, title: str, description: str, access_token: str,
                   publish_at_utc: str | None = None, privacy: str = "public") -> dict:
    """Upload a vertical Short to YouTube Data API v3; uses native status.publishAt when scheduled."""
    if not access_token:
        raise RuntimeError("YouTube account has no OAuth access token configured.")
    file_size = os.path.getsize(video_path)
    meta = {
        "snippet": {
            "title": (title or "Untitled Short")[:100],
            "description": (description or "")[:5000],
            "categoryId": "22",
        },
        "status": {
            "privacyStatus": "private" if publish_at_utc else (privacy if privacy in ("public", "unlisted", "private") else "private"),
            "selfDeclaredMadeForKids": False,
        },
    }
    if publish_at_utc:
        meta["status"]["publishAt"] = publish_at_utc

    init_url = "https://www.googleapis.com/upload/youtube/v3/videos?uploadType=resumable&part=snippet,status"
    _, hdrs, _ = _http_json(
        init_url,
        data=meta,
        headers={
            "Authorization": f"Bearer {access_token}",
            "X-Upload-Content-Length": str(file_size),
            "X-Upload-Content-Type": "video/mp4",
        },
        method="POST",
    )
    upload_url = next((v for k, v in hdrs.items() if k.lower() == "location"), "")
    if not upload_url:
        raise RuntimeError("YouTube resumable upload did not return an upload Location URL.")
    with open(video_path, "rb") as f:
        video_bytes = f.read()
    _, _, body = _http_json(
        upload_url,
        data=video_bytes,
        headers={
            "Authorization": f"Bearer {access_token}",
            "Content-Type": "video/mp4",
            "Content-Length": str(len(video_bytes)),
        },
        method="PUT",
        timeout=300,
    )
    return {"remote_id": str(body.get("id") or ""), "mode": "native_api", "publish_at": publish_at_utc or ""}


def upload_instagram(video_url: str, caption: str, ig_user_id: str, access_token: str) -> dict:
    """Publish a Reel via Instagram Graph API (container -> poll -> media_publish)."""
    if not access_token or not ig_user_id:
        raise RuntimeError("Instagram account needs ig_user_id and access_token configured.")
    if not video_url or not video_url.startswith(("http://", "https://")):
        raise RuntimeError("Instagram Graph API requires a publicly reachable HTTPS video_url for Reels container upload.")
    qs = urllib.parse.urlencode({
        "media_type": "REELS",
        "video_url": video_url,
        "caption": (caption or "")[:2200],
        "access_token": access_token,
    })
    _, _, created = _http_json(f"https://graph.facebook.com/v21.0/{ig_user_id}/media?{qs}", method="POST")
    creation_id = str(created.get("id") or "")
    if not creation_id:
        raise RuntimeError("Instagram did not return a Reel container id.")
    for _ in range(20):
        status_qs = urllib.parse.urlencode({"fields": "status_code", "access_token": access_token})
        _, _, st = _http_json(f"https://graph.facebook.com/v21.0/{creation_id}?{status_qs}", method="GET")
        code = str(st.get("status_code") or "").upper()
        if code == "FINISHED":
            break
        if code in ("ERROR", "EXPIRED"):
            raise RuntimeError(f"Instagram container processing failed ({code}).")
        time.sleep(3)
    pub_qs = urllib.parse.urlencode({"creation_id": creation_id, "access_token": access_token})
    _, _, pub = _http_json(f"https://graph.facebook.com/v21.0/{ig_user_id}/media_publish?{pub_qs}", method="POST")
    return {"remote_id": str(pub.get("id") or creation_id), "mode": "fridae_scheduler"}


def upload_tiktok(video_path: str, title: str, access_token: str, mode: str = "inbox",
                  privacy_level: str = "SELF_ONLY") -> dict:
    """Upload a Short to TikTok Content Posting API (Creator Inbox Draft or Direct Post)."""
    if not access_token:
        raise RuntimeError("TikTok account has no OAuth access token configured.")
    file_size = os.path.getsize(video_path)
    endpoint = (
        "https://open.tiktokapis.com/v2/post/publish/video/init/"
        if mode == "direct"
        else "https://open.tiktokapis.com/v2/post/publish/inbox/video/init/"
    )
    payload: dict[str, Any] = {
        "source_info": {
            "source": "FILE_UPLOAD",
            "video_size": file_size,
            "chunk_size": file_size,
            "total_chunk_count": 1,
        }
    }
    if mode == "direct":
        payload["post_info"] = {
            "title": (title or "New Short")[:150],
            "privacy_level": privacy_level,
        }
    _, _, init = _http_json(
        endpoint,
        data=payload,
        headers={"Authorization": f"Bearer {access_token}"},
        method="POST",
    )
    data = init.get("data") or {}
    upload_url = str(data.get("upload_url") or "")
    publish_id = str(data.get("publish_id") or "")
    if not upload_url:
        raise RuntimeError(f"TikTok init did not return upload_url: {init}")
    with open(video_path, "rb") as f:
        video_bytes = f.read()
    _http_json(
        upload_url,
        data=video_bytes,
        headers={
            "Content-Type": "video/mp4",
            "Content-Range": f"bytes 0-{file_size - 1}/{file_size}",
            "Content-Length": str(file_size),
        },
        method="PUT",
        timeout=300,
    )
    return {"remote_id": publish_id, "mode": f"tiktok_{mode}"}


# ------------------------------------------------------------------ scheduling orchestration

def schedule_short(
    platform: str,
    publish_at: str,
    short_id: str = "",
    video_path: str = "",
    title: str = "",
    caption: str = "",
    chat_id: str = "",
    video_url: str = "",
    tiktok_mode: str = "inbox",
    execute_native_now: bool = True,
) -> dict:
    plat = str(platform or "").strip().lower()
    if plat not in PLATFORMS:
        raise ValueError(f"Unknown platform {platform!r}. Choose from: {', '.join(PLATFORMS)}.")
    utc_iso = parse_publish_at(publish_at)
    resolved_video, default_title = _resolve_video(short_id, video_path)
    raw_conns = _load_raw_connections()
    conn = raw_conns.get(plat) if isinstance(raw_conns.get(plat), dict) else {}
    if not conn.get("connected"):
        raise ValueError(f"{PLATFORM_META[plat]['name']} is not connected yet. Connect it in Settings -> Connections.")

    item = {
        "id": f"sch-{uuid.uuid4().hex[:10]}",
        "short_id": short_id or os.path.splitext(os.path.basename(resolved_video))[0],
        "short_title": (title or default_title)[:100],
        "video_path": resolved_video,
        "video_url": str(video_url or "").strip(),
        "chat_id": str(chat_id or "").strip(),
        "platform": plat,
        "handle": str(conn.get("handle") or ""),
        "publish_at": utc_iso,
        "mode": PLATFORM_META[plat]["schedule_mode"],
        "tiktok_mode": "direct" if tiktok_mode == "direct" else "inbox",
        "status": "queued",
        "caption": str(caption or title or default_title)[:2200],
        "created_at": _now_iso(),
        "remote_id": "",
        "error": "",
    }

    # YouTube supports native publishAt scheduling on upload right away when an OAuth token is present
    if plat == "youtube" and execute_native_now and conn.get("access_token"):
        res = upload_youtube(resolved_video, item["short_title"], item["caption"], conn["access_token"], publish_at_utc=utc_iso)
        item["status"] = "scheduled"
        item["remote_id"] = res["remote_id"]
    elif plat == "youtube":
        item["status"] = "scheduled"

    items = _load_schedules()
    items.insert(0, item)
    _save_schedules(items)
    return item


def cancel_scheduled(schedule_id: str) -> bool:
    sid = str(schedule_id or "").strip()
    items = _load_schedules()
    kept = [x for x in items if x.get("id") != sid]
    if len(kept) == len(items):
        return False
    _save_schedules(kept)
    return True


def run_due_schedules(now_utc: datetime | None = None) -> dict:
    """Execute any queued Instagram/TikTok (or deferred YouTube) schedules whose publish_at <= now."""
    now = now_utc or _now_utc()
    items = _load_schedules()
    conns = _load_raw_connections()
    ran: list[dict] = []
    changed = False

    for item in items:
        if item.get("status") != "queued":
            continue
        try:
            due = datetime.fromisoformat(str(item["publish_at"]).replace("Z", "+00:00")).astimezone(timezone.utc)
        except Exception:
            continue
        if due > now:
            continue
        plat = item.get("platform", "")
        conn = conns.get(plat) if isinstance(conns.get(plat), dict) else {}
        changed = True
        try:
            if not conn.get("connected") or not conn.get("access_token"):
                raise RuntimeError(f"{plat} is not connected with an OAuth access token.")
            if plat == "youtube":
                res = upload_youtube(item["video_path"], item["short_title"], item["caption"], conn["access_token"])
            elif plat == "instagram":
                res = upload_instagram(item.get("video_url", ""), item["caption"], str(conn.get("ig_user_id") or ""), conn["access_token"])
            elif plat == "tiktok":
                res = upload_tiktok(item["video_path"], item["short_title"], conn["access_token"], mode=item.get("tiktok_mode") or "inbox")
            else:
                raise RuntimeError(f"Unsupported platform {plat}")
            item["status"] = "published"
            item["remote_id"] = res.get("remote_id", "")
            item["published_at"] = _now_iso()
            item["error"] = ""
        except Exception as exc:
            item["status"] = "failed"
            item["error"] = str(exc)[:300]
        ran.append({"id": item["id"], "platform": plat, "status": item["status"], "error": item["error"]})

    if changed:
        _save_schedules(items)
    return {"checked": len(items), "ran": ran}
