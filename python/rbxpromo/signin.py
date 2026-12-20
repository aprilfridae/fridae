"""Provider sign-in. The native host owns pending attempts, callbacks and polling.
Only a small public result crosses the local helper's stdout."""
import base64
import hashlib
import json
import os
import re
import secrets
import time
import urllib.error
import urllib.parse as url
import urllib.request as http
from pathlib import Path

import rbxpaths
from rbxpromo import publish

AUTH = {
    "youtube": "https://accounts.google.com/o/oauth2/v2/auth",
    "tiktok": "https://www.tiktok.com/v2/auth/authorize/",
    "instagram": "https://www.facebook.com/dialog/oauth",
    "elevenlabs": "https://elevenlabs.io/app/oauth/authorize",
}
GRAPH = "https://graph.facebook.com/v27.0"
RESOURCE = "https://api.elevenlabs.io/v1/mcp-creative"
TOKEN = {
    "youtube": "https://oauth2.googleapis.com/token",
    "instagram": GRAPH + "/oauth/access_token",
    "tiktok": "https://open.tiktokapis.com/v2/oauth/token/",
    "elevenlabs": "https://api.us.elevenlabs.io/v1/oauth/token",
}
META = "/.well-known/fridae-elevenlabs.json"
SCOPES = {
    "youtube": "https://www.googleapis.com/auth/youtube.readonly https://www.googleapis.com/auth/youtube.upload",
    "tiktok": "user.info.basic,video.upload,video.publish,video.list",
    "elevenlabs": "flows",
}

def private(name):
    return str(Path(publish.connections_file()).with_name(name))

def read(name):
    value = rbxpaths.read_json(private(name))
    return value if isinstance(value, dict) else {}

def setup(platform):
    if platform not in AUTH:
        raise ValueError("Unknown sign-in provider.")
    cfg = read("shorts-login.json")
    data = cfg.get(platform) or {}
    origin = (os.getenv("FRIDAE_SHORTS_ORIGIN") or cfg.get("origin") or "").rstrip("/")
    if not re.fullmatch(r"https://[A-Za-z0-9.-]+(?::[0-9]{1,5})?", origin):
        raise ValueError("Set up a public HTTPS sign-in address for this Fridae server first.")
    def field(name):
        return (data.get(name) or "").strip()
    if platform == "elevenlabs":
        return origin, origin + META, "", ""
    client, secret = field("client_id"), field("client_secret")
    config = field("config_id") if platform == "instagram" else ""
    if not client or not secret or (platform == "instagram" and not config):
        raise ValueError("Register Fridae with this provider on the server first.")
    return origin, client, secret, config

def metadata():
    origin, client, _, _ = setup("elevenlabs")
    return dict(client_id=client, client_name="Fridae Shorts", redirect_uris=[origin+"/shorts/callback"],
                grant_types=["authorization_code","refresh_token"], response_types=["code"],
                token_endpoint_auth_method="none")

def status():
    providers = {}
    for p in AUTH:
        try:
            setup(p)
            providers[p] = True
        except ValueError:
            providers[p] = False
    creative = read("elevencreative.json")
    prefs = read("shorts-audio.json")
    return dict(ok=True, version=1, providers=providers,
                creative=bool(creative.get("access_token") and not creative.get("expired")),
                audio={k: prefs.get(k) is True for k in ("music","sound_effect")})

def audio_settings(data):
    path = private("shorts-audio.json")
    with publish._file_lock(path):
        d = read("shorts-audio.json")
        for k in ("music","sound_effect"):
            if isinstance(data.get(k), bool):
                d[k] = data[k]
        publish._write_private_json(path, d)
    return status()

def disconnect():
    path = private("elevencreative.json")
    with publish._file_lock(path):
        publish._write_private_json(path, {})
    return audio_settings({"music":False,"sound_effect":False})

def begin(p, state, verifier):
    origin, client, _, config = setup(p)
    q = dict(redirect_uri=origin+"/shorts/callback", state=state, response_type="code")
    q["client_key" if p == "tiktok" else "client_id"] = client
    if p in SCOPES:
        q["scope"] = SCOPES[p]
    if p in ("youtube","elevenlabs"):
        challenge=hashlib.sha256(verifier.encode("ascii")).digest()
        q.update(code_challenge=base64.urlsafe_b64encode(challenge).decode().rstrip("="), code_challenge_method="S256")
    if p == "youtube":
        q.update(access_type="offline", prompt="select_account consent")
    elif p == "instagram":
        q.update(config_id=config,prompt="login")
    elif p == "elevenlabs":
        q["resource"] = RESOURCE
    return {"ok":True, "url":AUTH[p]+"?"+url.urlencode(q)}

class NoRedirect(http.HTTPRedirectHandler):
    def redirect_request(self, *args, **kwargs):
        return None

class Rejected(ValueError):
    pass

def request_json(endpoint, *, form=None, bearer=None):
    headers={"Accept":"application/json"}
    if bearer:
        headers["Authorization"]="Bearer "+bearer
    data=url.urlencode(form).encode() if form else None
    req=http.Request(endpoint, data=data, headers=headers)
    try:
        with http.build_opener(NoRedirect()).open(req,timeout=20) as res:
            value=json.loads(res.read(1024*1024))
    except urllib.error.HTTPError as err:
        if err.code in (400,401,403):
            raise Rejected("The provider declined the request. Sign in again.") from None
        raise ValueError("The provider is temporarily unavailable.") from None
    except (OSError,ValueError):
        raise ValueError("Could not reach the provider. Try again.") from None
    error = value.get("error") if isinstance(value,dict) else True
    if error and not (isinstance(error,dict) and error.get("code")=="ok"):
        raise Rejected("The provider did not authorize the request.")
    return value

def grant(p, fields):
    origin, client, secret, _ = setup(p)
    fields = dict(fields)
    fields["client_key" if p == "tiktok" else "client_id"]=client
    if secret:
        fields["client_secret"]=secret
    if "code" in fields:
        fields["redirect_uri"]=origin+"/shorts/callback"
    if p=="elevenlabs":
        fields["resource"]=RESOURCE
    if p=="instagram":
        fields.pop("grant_type",None)
        result=request_json(TOKEN[p]+"?"+url.urlencode(fields))
    else:
        result=request_json(TOKEN[p],form=fields)
    if result.get("scope") and p in SCOPES:
        granted=set(re.split(r"[, ]+",result["scope"]))
        required=set(re.split(r"[, ]+",SCOPES[p])) if p!="elevenlabs" else {"flows"}
        if not required.issubset(granted):
            raise Rejected("Some required permissions are missing. Sign in again.")
    if not isinstance(result.get("access_token"),str) or not result["access_token"]:
        raise Rejected("The provider did not return an account.")
    return result

def save_token(row, token):
    row.update(access_token=token["access_token"],connected=True,expired=False)
    if token.get("refresh_token"):
        row["refresh_token"]=token["refresh_token"]
    lifetime=int(token.get("expires_in") or 0)
    row["expires_at"]=int(time.time()) + lifetime if lifetime else 0

def identify(p, token):
    def get(address):
        return request_json(address,bearer=token["access_token"])
    if p=="youtube":
        channels=get("https://www.googleapis.com/youtube/v3/channels?part=snippet&mine=true").get("items",[])
        return [(x["id"],x["snippet"].get("customUrl") or x["snippet"]["title"],{}) for x in channels]
    if p=="tiktok":
        user=get("https://open.tiktokapis.com/v2/user/info/?fields=open_id,display_name")["data"]["user"]
        if token.get("open_id") != user.get("open_id"):
            raise ValueError("TikTok returned a different account.")
        return [(user["open_id"],user["display_name"],{})]
    business=get(GRAPH+"/me?fields=client_business_id")["client_business_id"]
    rows=get(GRAPH+"/me/assigned_instagram_accounts?fields=id,username").get("data",[])
    return [(i["id"],"@"+i["username"],dict(ig_user_id=i["id"],client_business_id=business,config_id=setup(p)[3])) for i in rows]

def finish(p, code, verifier, owner=""):
    fields=dict(code=code,grant_type="authorization_code")
    if p in ("youtube","elevenlabs"):
        fields["code_verifier"]=verifier
    token=grant(p,fields)
    if p=="elevenlabs":
        path=private("elevencreative.json")
        with publish._file_lock(path):
            record={"platform":p}
            save_token(record,token)
            publish._write_private_json(path,record)
        return {"ok":True}
    identities=identify(p,token)
    if not identities:
        raise ValueError("No publishing profile was available. Check the selected account and permissions.")
    with publish._file_lock(publish.connections_file()):
        accounts,deleted=publish._load_conn_store_unlocked()
        if owner:
            current=next((c for c in accounts if c.get("id")==owner and c["platform"]==p),None)
            if not current:
                raise ValueError("This account was removed during sign-in.")
            known_id=current.get("provider_id") or current.get("ig_user_id")
            identities=[i for i in identities if i[0]==known_id or
                (not known_id and p=="youtube" and i[1].startswith("@") and
                 i[1].lower()==str(current.get("handle","")).lower())]
            if len(identities)!=1:
                raise ValueError("Choose the original profile to reconnect, or add a separate account.")
        for uid, name, extra in identities:
            if not uid or not name:
                raise ValueError("The provider did not identify this account.")
            row=next((c for c in accounts if c["platform"]==p and c.get("provider_id")==uid),None)
            if owner:
                if row and row["id"]!=owner:
                    raise ValueError("This profile is already connected.")
                row=current
            if not row:
                row={"id":p+"-"+secrets.token_hex(6),"platform":p}
                accounts.append(row)
            row.update(provider_id=uid,handle=str(name)[:100],account_name=str(name).lstrip("@")[:100],**extra)
            save_token(row,token)
        publish._write_private_json(publish.connections_file(),dict(accounts=accounts,deleted=deleted))
    return {"ok":True}

def fresh(c):
    """Serialize rotation with removal. Never reuse one profile's refresh token for another."""
    if not c.get("provider_id") and c.get("platform")!="elevenlabs" and not c.get("expires_at"):
        return c
    creative=c["platform"]=="elevenlabs"
    path=private("elevencreative.json") if creative else publish.connections_file()
    with publish._file_lock(path):
        if creative:
            row=read("elevencreative.json")
        else:
            items,deleted=publish._load_conn_store_unlocked()
            row=publish._find_account(items,account_id=c["id"])
        if not row or not row.get("connected") or row.get("expired") or row.get("provider_id")!=c.get("provider_id"):
            raise publish._AuthExpiredError("Reconnect this account in Settings.")
        if not row.get("expires_at") or row["expires_at"]>time.time()+90:
            return row
        def persist():
            publish._write_private_json(path,row if creative else dict(accounts=items,deleted=deleted))
        try:
            if not row.get("refresh_token") or row["platform"]=="instagram":
                raise Rejected()
            result=grant(row["platform"],dict(refresh_token=row["refresh_token"],grant_type="refresh_token"))
            if row["platform"]=="tiktok" and result.get("open_id",row["provider_id"])!=row["provider_id"]:
                raise Rejected()
            save_token(row,result)
        except Rejected:
            row["expired"]=True
            persist()
            raise publish._AuthExpiredError("Sign in again in Settings → Shorts.") from None
        persist()
        return row

def run(_args):
    import sys
    try:
        args=json.load(sys.stdin)
        action=args["action"]
        if action=="start":
            result=begin(args["platform"],args["state"],args["verifier"])
        elif action=="finish":
            result=finish(args["platform"],args["code"],args["verifier"],args.get("owner",""))
        elif action=="audio":
            result=audio_settings(args)
        elif action=="disconnect":
            result=disconnect()
        elif action=="metadata":
            result=metadata()
        else:
            result=status()
    except Exception:
        result={"ok":False,"error":"Could not finish sign-in. Check the app setup and try again."}
    print(json.dumps(result))
