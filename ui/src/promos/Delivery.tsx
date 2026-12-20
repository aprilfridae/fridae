import { useEffect, useRef, useState } from "preact/hooks";
import { lib, promoSrc, type Card } from "./lib";

// /att/ serves downloads as octet-stream. Give the browser a typed, seekable
// Blob, without storing auth tokens or re-fetching for the player on a tap.
const pending = new Map<string, Promise<Blob>>();
const recent = new Map<string, Blob>();
const waiting: (() => void)[] = [];
let active = 0;

async function download(c: Card) {
  if (active >= 2) await new Promise<void>(resolve => waiting.push(resolve));
  else active++;
  try {
    const r = await fetch(promoSrc(c, "video"), {signal:AbortSignal.timeout(90000)});
    if (!r.ok) throw Error(r.status === 404 ? "Video no longer available" : "Video unavailable");
    const data = await r.blob();
    const ext = c.delivery!.url.split(".").pop()!.toLowerCase();
    const mime = ({mov:"quicktime", webm:"webm", mkv:"x-matroska"} as Record<string,string>)[ext] || "mp4";
    if (!data.size || data.size > 30_000_000) throw Error("Video unavailable");
    const blob = data.slice(0,data.size,"video/"+mime);
    recent.set(c.delivery!.url,blob);
    let bytes=0;
    for (const [key,b] of [...recent].reverse()) {
      bytes += b.size;
      if (bytes > 72_000_000) recent.delete(key);
    }
    return blob;
  } finally {
    const next = waiting.shift();
    if (next) next(); else active--;
  }
}

function media(c: Card) {
  const key=c.delivery!.url, cached=recent.get(key);
  if (cached) return Promise.resolve(cached);
  if (!pending.has(key)) pending.set(key, download(c).finally(()=>pending.delete(key)));
  return pending.get(key)!;
}
export function useMovie(c: Card) {
  const [state,set] = useState({url:"", error:""});
  useEffect(()=>{
    if (!c.delivery) return;
    let ended=false, url="";
    set({url:"",error:""});
    media(c).then(blob=>{
      if (!ended) { url=URL.createObjectURL(blob); set({url,error:""}); }
    },()=>{if (!ended) set({url:"",error:"Couldn’t load the video. Try downloading it."});});
    return ()=>{ended=true; if(url) URL.revokeObjectURL(url);};
  },[c.delivery?.url]);
  return c.delivery ? state : {url:promoSrc(c,"video"),error:""};
}

function frame(blob:Blob) {
  return new Promise<{poster:string;duration:number}>((resolve,reject)=>{
    const video=document.createElement("video"), url=URL.createObjectURL(blob);
    const timeout=window.setTimeout(()=>finish(),15000);
    function finish(result?: {poster:string;duration:number}) {
      clearTimeout(timeout);
      video.onloadeddata=video.onseeked=video.onerror=null;
      video.removeAttribute("src"); video.load(); URL.revokeObjectURL(url);
      if (result) resolve(result); else reject(Error("Preview unavailable"));
    }
    const draw=()=>{
      try {
        const canvas=document.createElement("canvas");
        canvas.width=320; canvas.height=Math.min(720,Math.round(320*video.videoHeight/video.videoWidth));
        canvas.getContext("2d")!.drawImage(video,0,0,canvas.width,canvas.height);
        finish({poster:canvas.toDataURL("image/jpeg",0.82),duration:video.duration});
      } catch { finish(); }
    };
    video.muted=true; video.playsInline=true; video.preload="auto";
    video.onerror=()=>finish();
    video.onloadeddata=()=>{
      if (video.duration>0.5 && Number.isFinite(video.duration)) {
        video.onseeked=draw; video.currentTime=0.4;
      } else draw();
    };
    video.src=url;
  });
}

// Store only the tiny cover and duration for an immutable attachment. On a
// non-secure LAN origin the optional browser cache may be unavailable.
async function preview(c:Card) {
  const key="/shorts-poster/v1"+c.delivery!.url;
  const cache=await globalThis.caches?.open("fridae-shorts-posters").catch(()=>null);
  const saved=await cache?.match(key).catch(()=>null);
  if (saved) return saved.json();
  const data=await frame(await media(c));
  if (cache) void cache.put(key,new Response(JSON.stringify(data))).catch(()=>{});
  return data;
}
export function DeliveryCover({c}:{c:Card}) {
  const el=useRef<HTMLSpanElement>(null);
  const [error,setError]=useState("");
  useEffect(()=>{
    const node=el.current;
    if (!node || c.poster) return;
    let live=true;
    const load=async()=>{
      try {
        const {poster,duration}=await preview(c);
        if (lib.get().get(c.id)===c && /^data:image\/jpeg;base64,/.test(poster)) {
          c.poster=poster;c.duration=duration;lib.poke();
        }
      } catch (e) { if (live) setError(e instanceof Error ? e.message : "Preview unavailable"); }
    };
    const observer=new IntersectionObserver(entries=>{
      if (entries.some(e=>e.isIntersecting)) {observer.disconnect();void load();}
    });
    observer.observe(node);
    return ()=>{live=false;observer.disconnect();};
  },[c]);
  return c.poster ? <img src={c.poster} alt="" draggable={false}/> :
    <span ref={el} class="sh-loading">{error || <span class="pr-spin" aria-label="Loading preview"/>}</span>;
}
