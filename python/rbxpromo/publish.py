"""Multi-account Social Connections (YouTube, Instagram, TikTok), Scheduled Publishing & Stats for Fridae Shorts.

Credentials are read from FRIDAE_SHORTS_CONNECTIONS_FILE (injected automatically into every agent
and chat by Fridae so agents start authenticated without credential hunting). Never exposes raw
tokens or secrets to callers or UI responses, and writes private credential files atomically with
0600 permissions before any secret bytes hit disk.
"""
from __future__ import annotations

from contextlib import contextmanager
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
    return os.path.join(rbxpaths.WORK, "shorts", "shorts-connections.json")


def schedules_file() -> str:
    return os.path.join(rbxpaths.WORK, "shorts", "schedules.json")


def stats_file() -> str:
    return os.path.join(rbxpaths.WORK, "shorts", "stats.json")


@contextmanager
def _file_lock(target: str):
    """Cross-process advisory lock shared with Rust's `shorts_publish::with_file_lock`."""
    lock_path = f"{target}.lock"
    os.makedirs(os.path.dirname(os.path.abspath(lock_path)), exist_ok=True)
    fd = os.open(lock_path, os.O_CREAT | os.O_RDWR, 0o600)
    try:
        if os.name == "posix":
            import fcntl
            fcntl.flock(fd, fcntl.LOCK_EX)
        yield
    finally:
        if os.name == "posix":
            try:
                import fcntl
                fcntl.flock(fd, fcntl.LOCK_UN)
            except OSError:
                pass
        os.close(fd)


def _write_private_json(path: str, data: Any) -> None:
    """Write secret JSON atomically into a freshly created 0600 temp file before replacing `path`."""
    parent = os.path.dirname(os.path.abspath(path))
    os.makedirs(parent, exist_ok=True)
    if os.name == "posix":
        try:
            os.chmod(parent, 0o700)
        except OSError:
            pass
    payload = json.dumps(data, indent=2, ensure_ascii=False).encode("utf-8")
    tmp = os.path.join(parent, f".{os.path.basename(path)}.{os.getpid()}-{uuid.uuid4().hex[:8]}.tmp")
    flags = os.O_WRONLY | os.O_CREAT | os.O_EXCL
    fd = os.open(tmp, flags, 0o600)
    try:
        with os.fdopen(fd, "wb") as fh:
            fh.write(payload)
            fh.flush()
            os.fsync(fh.fileno())
        if os.name == "posix":
            os.chmod(tmp, 0o600)
        os.replace(tmp, path)
    except Exception:
        try:
            os.unlink(tmp)
        except OSError:
            pass
        raise


def _now_utc() -> datetime:
    return datetime.now(timezone.utc)


def _now_iso() -> str:
    return _now_utc().strftime("%Y-%m-%dT%H:%M:%SZ")


def _now_secs() -> int:
    return int(time.time())


def _iso_to_secs(raw: str) -> int:
    try:
        return int(datetime.fromisoformat(str(raw).replace("Z", "+00:00")).astimezone(timezone.utc).timestamp())
    except Exception:
        return _now_secs()


def parse_publish_at(raw: str) -> str:
    s = str(raw or "").strip()
    if not _ISO_RE.match(s):
        raise ValueError("publish_at must be an ISO-8601 timestamp (e.g. 2026-12-18T17:00:00Z or 2026-12-18T17:00:00-08:00).")
    dt = datetime.fromisoformat(s.replace("Z", "+00:00")).astimezone(timezone.utc)
    return dt.strftime("%Y-%m-%dT%H:%M:%SZ")


def _load_conn_store_unlocked() -> tuple[list[dict], list[dict]]:
    data = rbxpaths.read_json(connections_file())
    if not isinstance(data, dict):
        return [], []
    deleted = data.get("deleted") if isinstance(data.get("deleted"), list) else []
    if isinstance(data.get("accounts"), list):
        accounts: list[dict] = []
        for item in data["accounts"]:
            if not isinstance(item, dict):
                continue
            plat = str(item.get("platform") or "").strip().lower()
            if plat not in PLATFORMS:
                continue
            rec = dict(item)
            rec["platform"] = plat
            if not str(rec.get("id") or "").strip():
                rec["id"] = plat
            accounts.append(rec)
        return accounts, deleted
    # Legacy single-account `{"platforms": {"youtube": {...}}}` format
    accounts = []
    platforms = data.get("platforms") if isinstance(data.get("platforms"), dict) else {}
    for pid in PLATFORMS:
        rec = platforms.get(pid)
        if not isinstance(rec, dict):
            continue
        if not (rec.get("connected") or rec.get("handle") or rec.get("access_token")):
            continue
        item = dict(rec)
        item["id"] = pid
        item["platform"] = pid
        accounts.append(item)
    return accounts, deleted


def _load_conn_store() -> tuple[list[dict], list[dict]]:
    with _file_lock(connections_file()):
        return _load_conn_store_unlocked()


def _mark_accounts_expired(expired_ids: list[str]) -> None:
    if not expired_ids:
        return
    want = set(expired_ids)
    with _file_lock(connections_file()):
        accounts, deleted = _load_conn_store_unlocked()
        changed = False
        for a in accounts:
            if a.get("id") in want and not a.get("expired"):
                a["expired"] = True
                changed = True
        if changed:
            _write_private_json(connections_file(), {"accounts": accounts, "deleted": deleted[:20]})


def _find_account(accounts: list[dict], account_id: str = "", platform: str = "") -> dict | None:
    """Strictly look up by `account_id` when given; NEVER fall through to another account on the same platform."""
    aid = str(account_id or "").strip()
    if aid:
        for a in accounts:
            if a.get("id") == aid:
                return a
        return None
    plat = str(platform or "").strip().lower()
    if plat:
        for a in accounts:
            if a.get("platform") == plat and a.get("connected") and not a.get("expired"):
                return a
        for a in accounts:
            if a.get("platform") == plat:
                return a
    return None


def list_connections() -> list[dict]:
    """Return sanitized multi-account connection statuses (never returns tokens/secrets)."""
    accounts, _ = _load_conn_store()
    out: list[dict] = []
    for rec in accounts:
        pid = rec["platform"]
        meta = dict(PLATFORM_META[pid])
        connected = bool(rec.get("connected"))
        expired = bool(rec.get("expired"))
        has_token = bool(str(rec.get("access_token") or "").strip())
        meta.update({
            "id": str(rec.get("id") or pid),
            "connected": connected,
            "expired": expired,
            "handle": str(rec.get("handle") or ""),
            "account_name": str(rec.get("account_name") or ""),
            "last_checked": str(rec.get("last_checked") or ""),
            "has_token": has_token,
            "agent_access": (
                "All chats & agents authenticated"
                if (connected and not expired and has_token)
                else "Connect once in Settings -> Connections to enable in every chat"
            ),
        })
        out.append(meta)
    return out


def _normalize_schedule_item(raw: dict) -> dict:
    item = dict(raw)
    st = str(item.get("status") or "scheduled")
    if st == "queued":
        st = "scheduled"
    elif st == "published":
        st = "posted"
    item["status"] = st
    if not item.get("account"):
        item["account"] = str(item.get("platform") or "")
    if not item.get("posted_at") and item.get("published_at"):
        item["posted_at"] = item["published_at"]
    return item


def _load_schedules_unlocked() -> list[dict]:
    data = rbxpaths.read_json(schedules_file())
    if isinstance(data, dict) and isinstance(data.get("items"), list):
        return [_normalize_schedule_item(x) for x in data["items"] if isinstance(x, dict)]
    return []


def _save_schedules_unlocked(items: list[dict]) -> None:
    os.makedirs(os.path.dirname(schedules_file()), exist_ok=True)
    rbxpaths.write_json(schedules_file(), {"items": items})


def _load_schedules() -> list[dict]:
    with _file_lock(schedules_file()):
        return _load_schedules_unlocked()


def _load_stats_unlocked() -> tuple[int, list[dict]]:
    data = rbxpaths.read_json(stats_file())
    if isinstance(data, dict) and isinstance(data.get("records"), list):
        return int(data.get("checked") or 0), [x for x in data["records"] if isinstance(x, dict)]
    return 0, []


def _save_stats_unlocked(checked: int, records: list[dict]) -> None:
    os.makedirs(os.path.dirname(stats_file()), exist_ok=True)
    rbxpaths.write_json(stats_file(), {"checked": int(checked), "records": records})


def _load_stats() -> tuple[int, list[dict]]:
    with _file_lock(stats_file()):
        return _load_stats_unlocked()


def list_scheduled(chat_id: str = "") -> list[dict]:
    items = _load_schedules()
    want = str(chat_id or "").strip()
    if want:
        items = [x for x in items if x.get("chat_id") == want]
    items.sort(key=lambda x: str(x.get("publish_at") or ""))
    return items


def _resolve_video(short_id: str = "", video_path: str = "") -> tuple[str, str]:
    """Resolve a real local video file from either a card id or explicit video path."""
    if video_path and not str(video_path).startswith("/media/promo/"):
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


class _AuthExpiredError(RuntimeError):
    """Raised when a platform rejects the stored OAuth token (HTTP 401/403)."""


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
        if exc.code in (401, 403):
            raise _AuthExpiredError(f"HTTP {exc.code}: {raw[:300]}") from exc
        raise RuntimeError(f"HTTP {exc.code}: {raw[:300]}") from exc
    except urllib.error.URLError as exc:
        raise RuntimeError(f"Network error: {exc.reason}") from exc


def _post_url(platform: str, remote_id: str, handle: str = "", tiktok_mode: str = "") -> str:
    rid = str(remote_id or "").strip()
    if not rid:
        return ""
    if platform == "youtube":
        return f"https://www.youtube.com/shorts/{rid}"
    if platform == "instagram":
        return f"https://www.instagram.com/reel/{rid}/"
    if platform == "tiktok" and tiktok_mode != "inbox":
        h = handle if handle.startswith("@") else (f"@{handle}" if handle else "@user")
        return f"https://www.tiktok.com/{h}/video/{rid}"
    return ""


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


def upload_instagram(video_url: str, caption: str, ig_user_id: str, access_token: str,
                     video_path: str = "") -> dict:
    """Publish a Reel via Instagram Graph API using Bearer auth.

    Supports both a public HTTPS `video_url` and direct local-file resumable upload
    (`upload_type=resumable` -> `rupload.facebook.com/ig-api-upload/v27.0/<id>`) so users never
    need to manually host or paste a public video URL.
    """
    if not access_token or not ig_user_id:
        raise RuntimeError("Instagram account needs Instagram Business User ID and access token configured.")
    auth_hdr = {"Authorization": f"Bearer {access_token}"}
    has_url = bool(video_url and video_url.startswith(("http://", "https://")))
    has_file = bool(video_path and os.path.isfile(video_path))
    if not has_url and not has_file:
        raise RuntimeError("Instagram Reels upload requires a local video file or HTTPS video_url.")

    payload: dict[str, Any] = {
        "media_type": "REELS",
        "caption": (caption or "")[:2200],
    }
    if has_url:
        payload["video_url"] = video_url
    else:
        payload["upload_type"] = "resumable"

    _, _, created = _http_json(
        f"https://graph.facebook.com/v27.0/{ig_user_id}/media",
        data=payload,
        headers=auth_hdr,
        method="POST",
    )
    creation_id = str(created.get("id") or "")
    if not creation_id:
        raise RuntimeError("Instagram did not return a Reel container id.")

    if not has_url:
        upload_uri = str(created.get("uri") or f"https://rupload.facebook.com/ig-api-upload/v27.0/{creation_id}")
        with open(video_path, "rb") as f:
            video_bytes = f.read()
        _http_json(
            upload_uri,
            data=video_bytes,
            headers={
                "Authorization": f"OAuth {access_token}",
                "offset": "0",
                "file_size": str(len(video_bytes)),
                "Content-Type": "application/octet-stream",
            },
            method="POST",
            timeout=300,
        )

    for _ in range(20):
        status_qs = urllib.parse.urlencode({"fields": "status_code"})
        _, _, st = _http_json(
            f"https://graph.facebook.com/v27.0/{creation_id}?{status_qs}",
            headers=auth_hdr,
            method="GET",
        )
        code = str(st.get("status_code") or "").upper()
        if code == "FINISHED":
            break
        if code in ("ERROR", "EXPIRED"):
            raise RuntimeError(f"Instagram container processing failed ({code}).")
        time.sleep(3)

    _, _, pub = _http_json(
        f"https://graph.facebook.com/v27.0/{ig_user_id}/media_publish",
        data={"creation_id": creation_id},
        headers=auth_hdr,
        method="POST",
    )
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


# ------------------------------------------------------------------ real platform stats fetchers

def fetch_youtube_stats(video_ids: list[str], access_token: str) -> dict[str, dict[str, int]]:
    if not video_ids or not access_token:
        return {}
    out: dict[str, dict[str, int]] = {}
    for i in range(0, len(video_ids), 50):
        batch = video_ids[i:i + 50]
        qs = urllib.parse.urlencode({"part": "statistics", "id": ",".join(batch)})
        _, _, body = _http_json(
            f"https://www.googleapis.com/youtube/v3/videos?{qs}",
            headers={"Authorization": f"Bearer {access_token}"},
            method="GET",
        )
        for item in body.get("items") or []:
            vid = str(item.get("id") or "")
            st = item.get("statistics") or {}
            if vid:
                out[vid] = {
                    "views": int(st.get("viewCount") or 0),
                    "likes": int(st.get("likeCount") or 0),
                    "comments": int(st.get("commentCount") or 0),
                    "shares": 0,
                }
    return out


def fetch_instagram_stats(media_ids: list[str], access_token: str) -> dict[str, dict[str, int]]:
    if not media_ids or not access_token:
        return {}
    auth_hdr = {"Authorization": f"Bearer {access_token}"}
    out: dict[str, dict[str, int]] = {}
    for mid in media_ids:
        qs = urllib.parse.urlencode({"fields": "like_count,comments_count"})
        _, _, base = _http_json(f"https://graph.facebook.com/v27.0/{mid}?{qs}", headers=auth_hdr, method="GET")
        views, shares = 0, 0
        try:
            iqs = urllib.parse.urlencode({"metric": "plays,shares"})
            _, _, ins = _http_json(f"https://graph.facebook.com/v27.0/{mid}/insights?{iqs}", headers=auth_hdr, method="GET")
            for row in ins.get("data") or []:
                val = ((row.get("values") or [{}])[0]).get("value") or 0
                if row.get("name") == "plays":
                    views = int(val)
                elif row.get("name") == "shares":
                    shares = int(val)
        except _AuthExpiredError:
            raise
        except Exception:
            pass
        out[mid] = {
            "views": views,
            "likes": int(base.get("like_count") or 0),
            "comments": int(base.get("comments_count") or 0),
            "shares": shares,
        }
    return out


def fetch_tiktok_stats(video_ids: list[str], access_token: str) -> dict[str, dict[str, int]]:
    if not video_ids or not access_token:
        return {}
    out: dict[str, dict[str, int]] = {}
    for i in range(0, len(video_ids), 20):
        batch = video_ids[i:i + 20]
        _, _, body = _http_json(
            "https://open.tiktokapis.com/v2/video/query/?fields=id,view_count,like_count,comment_count,share_count",
            data={"filters": {"video_ids": batch}},
            headers={"Authorization": f"Bearer {access_token}"},
            method="POST",
        )
        for item in (body.get("data") or {}).get("videos") or []:
            vid = str(item.get("id") or "")
            if vid:
                out[vid] = {
                    "views": int(item.get("view_count") or 0),
                    "likes": int(item.get("like_count") or 0),
                    "comments": int(item.get("comment_count") or 0),
                    "shares": int(item.get("share_count") or 0),
                }
    return out


# ------------------------------------------------------------------ scheduling orchestration

def _record_baseline_post_stats(posted_items: list[dict]) -> None:
    if not posted_items:
        return
    with _file_lock(stats_file()):
        checked, records = _load_stats_unlocked()
        changed = False
        for item in posted_items:
            account = str(item.get("account") or "").strip()
            short = str(item.get("short_id") or "").strip()
            if not account or not short:
                continue
            if any(r.get("account") == account and r.get("short") == short for r in records):
                continue
            st = item.get("stats") or {}
            records.append({
                "t": _iso_to_secs(item.get("posted_at") or item.get("publish_at") or _now_iso()),
                "account": account,
                "short": short,
                "views": int(st.get("views") or 0),
                "likes": int(st.get("likes") or 0),
                "comments": int(st.get("comments") or 0),
                "shares": int(st.get("shares") or 0),
                "posts": 1,
            })
            changed = True
        if changed:
            _save_stats_unlocked(checked or _now_secs(), records)


def validate_account(account: str = "", platform: str = "") -> dict:
    accounts, _ = _load_conn_store()
    acct_id = str(account or "").strip()
    plat = str(platform or "").strip().lower()
    if acct_id:
        conn = _find_account(accounts, account_id=acct_id)
        if not conn:
            raise ValueError(f"Account {acct_id!r} is not connected. Add it in Settings -> Connections.")
        plat = conn["platform"]
    else:
        if plat not in PLATFORMS:
            raise ValueError(f"Unknown platform {platform!r}. Choose from: {', '.join(PLATFORMS)}.")
        conn = _find_account(accounts, platform=plat)
    if not conn or not conn.get("connected") or conn.get("expired"):
        raise ValueError(f"{PLATFORM_META[plat]['name']} is not connected yet. Connect it in Settings -> Connections.")
    return conn


def schedule_short(
    platform: str = "",
    publish_at: str = "",
    short_id: str = "",
    video_path: str = "",
    title: str = "",
    caption: str = "",
    chat_id: str = "",
    video_url: str = "",
    tiktok_mode: str = "inbox",
    execute_native_now: bool = True,
    account: str = "",
) -> dict:
    if not rbxpaths.plugin_enabled("shorts", "publishing"):
        raise ValueError("Posting is paused. Review the schedule and resume in Settings -> Shorts.")
    conn = validate_account(account=account, platform=platform)
    plat = conn["platform"]
    utc_iso = parse_publish_at(publish_at)
    resolved_video, default_title = _resolve_video(short_id, video_path)
    sid = short_id or os.path.splitext(os.path.basename(resolved_video))[0]
    acct_key = str(conn.get("id") or plat)
    handle = str(conn.get("handle") or "")
    tmode = "direct" if tiktok_mode == "direct" else "inbox"

    item: dict[str, Any] = {
        "id": f"sch-{uuid.uuid4().hex[:10]}",
        "short_id": sid,
        "short_title": (title or default_title)[:100],
        "title": str(title or "")[:100],
        "video_path": resolved_video,
        "video_url": str(video_url or "").strip(),
        "chat_id": str(chat_id or "").strip(),
        "platform": plat,
        "account": acct_key,
        "handle": handle,
        "publish_at": utc_iso,
        "mode": PLATFORM_META[plat]["schedule_mode"],
        "status": "scheduled",
        "caption": str(caption or title or default_title)[:2200],
        "created_at": _now_iso(),
        "remote_id": "",
        "error": "",
    }
    if plat == "tiktok":
        item["tiktok_mode"] = tmode

    # YouTube supports native publishAt scheduling on upload right away when an OAuth token is present
    if not rbxpaths.plugin_enabled("shorts", "publishing"):
        raise ValueError("Posting is paused. Review the schedule and resume in Settings -> Shorts.")
    if plat == "youtube" and execute_native_now and conn.get("access_token"):
        from rbxpromo.signin import fresh
        conn = fresh(conn)
        res = upload_youtube(resolved_video, item["short_title"], item["caption"], conn["access_token"], publish_at_utc=utc_iso)
        item["status"] = "scheduled"
        item["remote_id"] = res["remote_id"]

    with _file_lock(schedules_file()):
        items = _load_schedules_unlocked()
        items = [x for x in items if not (x.get("short_id") == sid and x.get("account") == acct_key and x.get("status") != "posted")]
        items.insert(0, item)
        _save_schedules_unlocked(items)
    return item


def cancel_scheduled(schedule_id: str) -> bool:
    sid = str(schedule_id or "").strip()
    with _file_lock(schedules_file()):
        items = _load_schedules_unlocked()
        kept = [x for x in items if x.get("id") != sid]
        if len(kept) == len(items):
            return False
        _save_schedules_unlocked(kept)
    return True


def run_due_schedules(now_utc: datetime | None = None) -> dict:
    """Execute posting, due scheduled, and pending native-YouTube items without holding file locks across network I/O."""
    if not rbxpaths.plugin_enabled("shorts", "publishing"):
        return {"ran": [], "expired_accounts": [], "paused": True}
    now = now_utc or _now_utc()
    items = _load_schedules()
    accounts, _ = _load_conn_store()

    # Merge patches keyed by schedule item id so concurrent edits during uploads are never clobbered
    patches: dict[str, dict[str, Any]] = {}
    posted_for_stats: list[dict] = []
    ran: list[dict] = []
    expired_accounts: list[str] = []

    for item in items:
        if not rbxpaths.plugin_enabled("shorts", "publishing"):
            break
        st = item.get("status")
        if st not in ("scheduled", "posting"):
            continue
        plat = item.get("platform", "")
        iid = str(item.get("id") or "")
        acct_id = str(item.get("account") or "")
        due_future_yt = False

        if st == "scheduled":
            try:
                due = datetime.fromisoformat(str(item["publish_at"]).replace("Z", "+00:00")).astimezone(timezone.utc)
            except Exception:
                continue
            if due > now:
                # Native YouTube scheduling: upload privately with publishAt now so YouTube releases even if server is off.
                if plat == "youtube" and not str(item.get("remote_id") or "").strip():
                    due_future_yt = True
                else:
                    continue
            elif plat == "youtube" and str(item.get("remote_id") or "").strip():
                patch = {
                    "status": "posted",
                    "posted_at": item["publish_at"],
                    "url": _post_url("youtube", item["remote_id"]),
                    "stats": item.get("stats") or {"views": 0, "likes": 0, "comments": 0, "shares": 0},
                    "error": "",
                }
                patches[iid] = patch
                posted_for_stats.append({**item, **patch})
                ran.append({"id": iid, "platform": plat, "account": acct_id, "status": "posted", "error": ""})
                continue

        # Strictly look up by acct_id when present — NEVER fall through to another account on the same platform.
        conn = _find_account(accounts, account_id=acct_id, platform="" if acct_id else plat)
        patch: dict[str, Any] = {}
        try:
            if not conn:
                handle = item.get("handle") or acct_id or plat
                raise RuntimeError(f"Account {handle} was removed. Re-add it in Settings -> Connections before posting.")
            if not conn.get("connected") or conn.get("expired") or not conn.get("access_token"):
                handle = conn.get("handle") or item.get("handle") or plat
                raise _AuthExpiredError(f"{PLATFORM_META.get(plat, {}).get('name', plat)} sign-in expired. Reconnect {handle} and post again.")
            from rbxpromo.signin import fresh
            conn = fresh(conn)
            video_path, _ = _resolve_video(item.get("short_id", ""), item.get("video_path", ""))
            if due_future_yt:
                res = upload_youtube(
                    video_path,
                    item.get("title") or item.get("short_title") or "Untitled Short",
                    item.get("caption") or "",
                    conn["access_token"],
                    publish_at_utc=item["publish_at"],
                )
                patch = {
                    "status": "scheduled",
                    "remote_id": res.get("remote_id", ""),
                    "error": "",
                }
            else:
                if plat == "youtube":
                    res = upload_youtube(video_path, item.get("title") or item.get("short_title") or "Untitled Short", item.get("caption") or "", conn["access_token"])
                elif plat == "instagram":
                    res = upload_instagram(
                        item.get("video_url", ""),
                        item.get("caption") or "",
                        str(conn.get("ig_user_id") or ""),
                        conn["access_token"],
                        video_path=video_path,
                    )
                elif plat == "tiktok":
                    res = upload_tiktok(video_path, item.get("short_title") or "New Short", conn["access_token"], mode=item.get("tiktok_mode") or "inbox")
                else:
                    raise RuntimeError(f"Unsupported platform {plat}")
                patch = {
                    "status": "posted",
                    "remote_id": res.get("remote_id", ""),
                    "posted_at": _now_iso(),
                    "error": "",
                }
                url = _post_url(plat, patch["remote_id"], item.get("handle") or "", item.get("tiktok_mode") or "")
                if url:
                    patch["url"] = url
                if not (plat == "tiktok" and item.get("tiktok_mode") == "inbox"):
                    patch["stats"] = {"views": 0, "likes": 0, "comments": 0, "shares": 0}
                posted_for_stats.append({**item, **patch})
        except _AuthExpiredError as exc:
            if conn:
                cid = str(conn.get("id") or "")
                if cid and cid not in expired_accounts:
                    expired_accounts.append(cid)
            handle = (conn or {}).get("handle") or item.get("handle") or plat
            pname = PLATFORM_META.get(plat, {}).get("name", plat)
            patch = {
                "status": "failed",
                "error": f"{pname} sign-in expired. Reconnect {handle} and post again." if "HTTP" in str(exc) else str(exc)[:300],
            }
        except Exception as exc:
            patch = {"status": "failed", "error": str(exc)[:300]}

        patches[iid] = patch
        ran.append({"id": iid, "platform": plat, "account": acct_id, "status": patch["status"], "error": patch.get("error", "")})

    if expired_accounts:
        _mark_accounts_expired(expired_accounts)
    if patches:
        with _file_lock(schedules_file()):
            latest = _load_schedules_unlocked()
            for row in latest:
                p = patches.get(str(row.get("id") or ""))
                if p:
                    row.update(p)
            _save_schedules_unlocked(latest)
    if posted_for_stats:
        _record_baseline_post_stats(posted_for_stats)
    return {"checked": len(items), "ran": ran, "expired_accounts": expired_accounts}


def refresh_stats() -> dict:
    """Fetch live engagement counts for posted videos from connected platform APIs without clobbering concurrent writes."""
    items = _load_schedules()
    accounts, _ = _load_conn_store()
    now_s = _now_secs()
    today_ymd = datetime.fromtimestamp(now_s, timezone.utc).strftime("%Y-%m-%d")

    by_acct: dict[str, list[dict]] = {}
    for item in items:
        if item.get("status") != "posted":
            continue
        if item.get("platform") == "tiktok" and item.get("tiktok_mode") == "inbox":
            continue
        rid = str(item.get("remote_id") or "").strip()
        aid = str(item.get("account") or "").strip()
        if rid and aid:
            by_acct.setdefault(aid, []).append(item)

    stat_updates: dict[str, dict[str, int]] = {}  # schedule item id -> latest stats
    stat_entries: list[tuple[str, str, str, dict[str, int]]] = []  # (account, short_id, posted_iso, latest)
    expired_accounts: list[str] = []

    for aid, acct_items in by_acct.items():
        plat = acct_items[0].get("platform", "")
        conn = _find_account(accounts, account_id=aid)
        if not conn or not conn.get("connected") or conn.get("expired") or not conn.get("access_token"):
            continue
        ids = [str(x["remote_id"]) for x in acct_items]
        try:
            from rbxpromo.signin import fresh
            conn = fresh(conn)
            if plat == "youtube":
                fetched = fetch_youtube_stats(ids, conn["access_token"])
            elif plat == "instagram":
                fetched = fetch_instagram_stats(ids, conn["access_token"])
            elif plat == "tiktok":
                fetched = fetch_tiktok_stats(ids, conn["access_token"])
            else:
                fetched = {}
        except _AuthExpiredError:
            if aid not in expired_accounts:
                expired_accounts.append(aid)
            continue
        except Exception:
            continue

        for item in acct_items:
            rid = str(item["remote_id"])
            latest = fetched.get(rid)
            if not latest:
                continue
            stat_updates[str(item.get("id") or "")] = latest
            sid = str(item.get("short_id") or "")
            if sid:
                stat_entries.append((aid, sid, item.get("posted_at") or item.get("publish_at") or _now_iso(), latest))

    if expired_accounts:
        _mark_accounts_expired(expired_accounts)
    if stat_updates:
        with _file_lock(schedules_file()):
            latest_sched = _load_schedules_unlocked()
            for row in latest_sched:
                upd = stat_updates.get(str(row.get("id") or ""))
                if upd is not None:
                    row["stats"] = upd
            _save_schedules_unlocked(latest_sched)

    with _file_lock(stats_file()):
        _, records = _load_stats_unlocked()
        for aid, sid, posted_iso, latest in stat_entries:
            prev = {"views": 0, "likes": 0, "comments": 0, "shares": 0}
            has_any = False
            for r in records:
                if r.get("account") == aid and r.get("short") == sid:
                    has_any = True
                    for k in prev:
                        prev[k] += int(r.get(k) or 0)
            deltas = {k: max(0, int(latest.get(k) or 0) - prev[k]) for k in prev}
            if not has_any:
                records.append({
                    "t": _iso_to_secs(posted_iso),
                    "account": aid,
                    "short": sid,
                    "posts": 1,
                    **deltas,
                })
            elif any(deltas.values()):
                bucket = next(
                    (
                        r for r in records
                        if r.get("account") == aid
                        and r.get("short") == sid
                        and datetime.fromtimestamp(int(r.get("t") or 0), timezone.utc).strftime("%Y-%m-%d") == today_ymd
                    ),
                    None,
                )
                if bucket:
                    for k, v in deltas.items():
                        bucket[k] = int(bucket.get(k) or 0) + v
                else:
                    records.append({
                        "t": now_s,
                        "account": aid,
                        "short": sid,
                        "posts": 0,
                        **deltas,
                    })
        _save_stats_unlocked(now_s, records)

    return {"ok": True, "checked": now_s, "updated": len(stat_updates), "expired_accounts": expired_accounts}
