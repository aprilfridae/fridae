"""User-enabled ElevenLabs audio for Shorts. Previews and exports reuse files."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import urllib.error
import urllib.request
import rbxpaths
from rbxpromo import engine, publish, signin

MAX_BYTES = 24_000_000

def audio_request(kind, body, key):
    endpoint = "music" if kind=="music" else "sound-generation"
    req=urllib.request.Request("https://api.elevenlabs.io/v1/"+endpoint+"?output_format=mp3_44100_128",
        data=json.dumps(body).encode(), headers={"xi-api-key":key,"Content-Type":"application/json","Accept":"audio/mpeg"})
    try:
        with urllib.request.build_opener(signin.NoRedirect()).open(req, timeout=300) as res:
            return res.read(MAX_BYTES+1)
    except (OSError,ValueError):
        raise ValueError("ElevenLabs could not return audio. Check access, credits and generation history before retrying.") from None

def generate(kind, args):
    from rbxtts import elevenlabs_config
    if (kind not in ("music","sound_effect") or not rbxpaths.plugin_enabled("shorts")
            or os.getenv("RBXKIT_SHORTS","1").strip()=="0"):
        raise ValueError("Enable the Shorts plugin first.")
    prefs=signin.status()
    if not prefs["audio"][kind]:
        raise ValueError("This ElevenLabs audio source is off in Settings → Shorts.")
    prompt=args.get("prompt")
    music=kind=="music"
    duration=args.get("duration_seconds")
    if duration is None:
        duration=30 if music else 2
    if not isinstance(prompt,str) or not 1<=len(prompt.strip())<=(2000 if music else 450):
        raise ValueError("Give a short audio prompt.")
    if type(duration) not in (int,float) or not (3 if music else 0.5)<=duration<=(180 if music else 30):
        raise ValueError("Music supports 3–180 seconds here. Effects support 0.5–30 seconds.")
    duration=float(duration)
    body=({"prompt":prompt.strip(),"music_length_ms":round(duration*1000),"force_instrumental":True}
          if music else {"text":prompt.strip(),"duration_seconds":duration,"model_id":"eleven_text_to_sound_v2"})
    key=elevenlabs_config().get("api_key")
    creative=prefs["creative"]
    if not creative and not key:
        raise ValueError("Connect ElevenLabs in Settings → Shorts first.")
    project=os.environ.get("RBXKIT_OWNER_PROJECT") or os.environ.get("RBXKIT_PROJECT") or ""
    fingerprint=json.dumps([project,kind,body],sort_keys=True)
    name=kind+"-"+hashlib.sha256(fingerprint.encode()).hexdigest()[:32]
    root=Path(rbxpaths.WORK)/"shorts"/"audio"
    root.mkdir(exist_ok=True,parents=True)
    dest=root/(name+".mp3")
    pending=dest.with_suffix(".pending")
    with publish._file_lock(str(dest)):
        cached=dest.is_file() and dest.stat().st_size>0
        if not cached:
            def mark_pending():
                try:
                    pending.touch(exist_ok=False)
                except FileExistsError:
                    raise ValueError("This request may already have used credits. Check ElevenLabs history before requesting a different take.") from None
            if pending.exists():
                raise ValueError("Check your generation history before requesting another take. This one may already have used credits.")
            if creative:
                from rbxpromo.creative import generate_audio
                data=generate_audio(kind,prompt,duration,mark_pending)
            else:
                mark_pending()
                data=audio_request(kind,body,key)
            if not (64<=len(data)<=MAX_BYTES and (data.startswith(b"ID3") or data[0]==255 and data[1]&224==224)):
                raise ValueError("ElevenLabs did not return a usable MP3. Check the generation in your account.")
            with tempfile.NamedTemporaryFile(dir=root,delete=False) as out:
                out.write(data)
            os.replace(out.name,dest)
            pending.unlink(missing_ok=True)
    return dict(path=str(dest),cached=cached,kind=kind,requested_seconds=duration,
                use="audio.music" if music else "audio.effects[].path with start in seconds and volume from 0 to 1")

def mix_effects(video, effects, duration, music=None):
    """Mix local cues into the rendered soundtrack. Keep video frames unchanged."""
    if not effects and not music:
        return
    argv=[engine.ffmpeg(),"-nostdin","-loglevel","error","-i",str(video)]
    # A silent render may have no audio stream. Always build a full-length bed.
    probe=subprocess.run([engine.ffprobe(),"-v","error","-select_streams","a:0","-show_entries","stream=index",
                          "-of","csv=p=0",str(video)],stdin=subprocess.DEVNULL,capture_output=True,check=True,timeout=30)
    graph=["anullsrc=r=48000:cl=stereo,atrim=duration=%f[bed]"%duration]
    inputs=["[bed]"]+(["[0:a:0]"] if probe.stdout.strip() else [])
    for i,cue in enumerate(effects,1):
        argv+=["-i",cue["path"]]
        graph.append("[%d:a:0]volume=%f,adelay=%d:all=1[fx%d]"%(
            i,cue.get("volume",0.6),round(1000*cue["start"]),i))
        inputs.append("[fx%d]"%i)
    if music:
        # Narrated originals keep a quiet bed under speech and fade out over the last half second.
        argv+=["-stream_loop","-1","-i",music]
        graph.append("[%d:a:0]atrim=duration=%f,volume='0.15*min(1,max(0,(%f-t)*2))':eval=frame[bg]"%
                     (len(effects)+1,duration,duration))
        inputs.append("[bg]")
    graph.append("".join(inputs)+"amix=inputs=%d:duration=first:normalize=0[mixed]"%len(inputs))
    with tempfile.TemporaryDirectory(dir=Path(video).parent) as d:
        result=os.path.join(d,"mixed.mp4")
        subprocess.run(argv+["-filter_complex",";".join(graph),"-map","0:v:0","-map","[mixed]","-c:v","copy",
                             "-c:a","aac","-b:a","192k","-movflags","+faststart",result],check=True,timeout=240,stdin=subprocess.DEVNULL,capture_output=True)
        os.replace(result,video)
