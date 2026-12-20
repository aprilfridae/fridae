"""ElevenCreative remote MCP. Credentials go only to the API endpoint.
Discover the workspace's audio nodes before any credit-consuming operation."""
import json
import re
import time
from urllib.parse import urlsplit
from urllib.request import Request, build_opener
from rbxpromo import signin, soundtrack

def objects(obj):
    if isinstance(obj,dict):
        yield obj
        for value in obj.values():
            yield from objects(value)
    elif isinstance(obj,list):
        for item in obj:
            yield from objects(item)

def decode(value):
    if not isinstance(value,str):
        return value
    try:
        return json.loads(value)
    except ValueError:
        return value

class Creative:
    def __init__(self, token):
        self.headers={"Authorization":"Bearer "+token,"Content-Type":"application/json",
                      "Accept":"application/json, text/event-stream"}
        self.number=0
        info=self.rpc("initialize",dict(protocolVersion="2025-06-18",capabilities={},
                      clientInfo={"name":"Fridae Shorts","version":"1.0"}))
        self.headers["MCP-Protocol-Version"]=info["protocolVersion"]
        self.rpc("notifications/initialized",{})
        self.tools={t["name"]:t["inputSchema"] for t in self.rpc("tools/list",{}).get("tools",[])}

    def rpc(self,method,params):
        self.number+=1
        req={"jsonrpc":"2.0","method":method,"params":params}
        if not method.startswith("notifications/"):
            req["id"]=self.number
        op=build_opener(signin.NoRedirect())
        with op.open(Request(signin.RESOURCE,data=json.dumps(req).encode(),headers=self.headers),timeout=60) as res:
            session=res.headers.get("Mcp-Session-Id")
            if session:
                self.headers["Mcp-Session-Id"]=session
            if "id" not in req:
                return
            if res.headers.get_content_type()=="text/event-stream":
                def events():
                    size=0
                    for line in res:
                        size+=len(line)
                        if size>4_000_000:
                            break
                        if line.startswith(b"data:"):
                            yield decode(line[5:].decode().strip())
                reply=next((item for item in events() if isinstance(item,dict) and item.get("id")==self.number),{})
            else:
                reply=json.loads(res.read(4_000_000))
        if reply.get("id")!=self.number or "error" in reply or not isinstance(reply.get("result"),dict):
            raise ValueError("ElevenCreative did not complete the request.")
        return reply["result"]

    def call(self,name,before_send=None,**args):
        schema=self.tools.get(name)
        props=(schema or {}).get("properties",{})
        if "context" in props:
            args["context"]="Create a single requested audio track for a Fridae Short."
        if name=="creative_generate_in_flow" and "generations_count" in props:
            args["generations_count"]=1
        if not schema or not set(schema.get("required",[])).issubset(args) or not set(args).issubset(schema.get("properties",{})):
            raise ValueError("This ElevenCreative workspace does not support the requested operation.")
        if before_send:
            before_send()
        reply=self.rpc("tools/call",{"name":name,"arguments":args})
        if reply.get("isError"):
            raise ValueError("ElevenCreative rejected the request.")
        return reply.get("structuredContent") or [decode(item.get("text")) for item in reply.get("content",[]) if item.get("type")=="text"]

def fetch_audio(result):
    for obj in objects(result):
        for key in ("audio_url","download_url","media_url","content_url","master_url","output_url","url"):
            link=obj.get(key)
            if not isinstance(link,str):
                continue
            u=urlsplit(link)
            domain=u.hostname or ""
            if u.scheme!="https" or u.username or u.port not in (443,None) or not (
                    domain=="elevenlabsusercontent.com" or
                    domain.endswith((".elevenlabsusercontent.com",".elevenlabs.io",".elevenlabs.com",".elevenlabs.net"))):
                continue
            # Signed asset URLs carry their own grants, never forward bearer credentials.
            with build_opener(signin.NoRedirect()).open(Request(link),timeout=90) as res:
                if res.headers.get_content_type() in ("audio/mpeg","audio/mp3","application/octet-stream"):
                    return res.read(soundtrack.MAX_BYTES+1)
    return None

def generate_audio(kind,prompt,duration,mark_pending):
    submitted=False
    def submit():
        nonlocal submitted
        mark_pending()
        submitted=True
    try:
        account=signin.fresh(signin.read("elevencreative.json"))
        client=Creative(account["access_token"])
        types=client.call("creative_get_flow_node_types")
        aliases=("music","generate_music","music_generation","text_to_music") if kind=="music" else (
            "sound_effect","sound_effects","sound_generation","sound_effect_generation","text_to_sound_effects","sfx")
        offered={obj.get(key) for obj in objects(types) for key in ("node_type","type","id","key")
                 if isinstance(obj.get(key),str)}
        offered.update(key for obj in objects(types) for key in obj if key in aliases)
        if isinstance(types,list):
            offered.update(v for v in types if isinstance(v,str))
        node=next((n for n in aliases if n in offered),None)
        if not node:
            raise ValueError("Audio node unavailable.")
        text=("Instrumental music, no vocals" if kind=="music" else "Sound effect")+f", {duration} seconds. "+prompt
        job=client.call("creative_generate_in_flow",node_type=node,prompt=text,before_send=submit)
        run=next(x for x in objects(job) if (x.get("session_ids") or x.get("session_id")) and x.get("flow_id"))
        sessions=run.get("session_ids") or [run["session_id"]]
        delay=run.get("poll_after_seconds",4)
        deadline=time.monotonic()+300
        while time.monotonic()<deadline:
            time.sleep(min(30,max(2,float(delay))))
            result=client.call("creative_get_flow_run_status",flow_id=run["flow_id"],session_ids=sessions)
            delay=next((x["poll_after_seconds"] for x in objects(result) if x.get("poll_after_seconds")),4)
            if any(x.get("has_failures") for x in objects(result)):
                break
            if any(x.get("all_completed") for x in objects(result)):
                data=fetch_audio(result)
                if data:
                    return data
                ids=[x["generation_id"] for x in objects(result) if x.get("generation_id")]
                if ids:
                    data=fetch_audio(client.call("creative_get_generations",generation_ids=ids))
                    if data:
                        return data
                break
    except (ValueError,KeyError,RuntimeError,OSError,StopIteration,TypeError):
        if not submitted:
            raise ValueError("ElevenCreative could not start this audio type. Check your account and available tools. No generation was sent.") from None
    raise ValueError("Could not retrieve the ElevenCreative MP3. Check the Flow in ElevenLabs before requesting another take.")
