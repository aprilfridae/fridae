import { useEffect, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { at } from "../remote/route";
import { store } from "../store";
import { quiet } from "../util";

const origins:Record<string,string> = {
  youtube: "https://accounts.google.com", instagram: "https://www.facebook.com",
  tiktok: "https://www.tiktok.com", elevenlabs: "https://elevenlabs.io",
};
const providers: Record<string,string> = { youtube: "Google", instagram: "Meta", tiktok: "TikTok", elevenlabs: "ElevenLabs" };
type Status = { providers: Record<string,boolean>; creative: boolean; audio: { music:boolean; sound_effect:boolean } };
type Pending = { platform:string; attempt:string; url:string };
type Notice = { platform:string; text:string };

export function useShortsLogin(machine:string, refresh:()=>unknown) {
  const [status,set] = useState<Status|null>();
  const [pending,wait] = useState<Pending>();
  const [notice,show] = useState<Notice>();
  const [working,lock] = useState(false);
  const alive = useRef(true);
  const send = (body:object) => quiet(at(machine,"/api/shorts/login"),body);
  function update(result:any) { set(result?.ok && result.version===1 ? result : null); }
  const reload = async () => update(await send({action:"status"}));
  useEffect(()=>{ alive.current=true; void reload(); return ()=>{alive.current=false;}; },[]);
  useEffect(()=>{
    if (!pending) return;
    let closed=false, timer:ReturnType<typeof setTimeout>;
    const {platform,attempt} = pending;
    const poll = async () => {
      const r = await send({action:"poll",attempt});
      if (closed) return;
      if (r?.phase==="waiting" || r?.phase==="exchanging") {
        timer=setTimeout(poll,1500);
        return;
      }
      wait(undefined);
      if (r?.phase==="success") { void refresh(); void reload(); }
      else show({platform,text:r?.phase==="denied" ? "Sign-in canceled." : r?.phase==="expired" ?
        "This sign-in expired. Try again." : "Could not connect. Check the account and its permissions, then try again."});
    };
    timer=setTimeout(poll,1000);
    return ()=>{closed=true;clearTimeout(timer);if (!alive.current) void send({action:"cancel",attempt});};
  },[pending]);
  const cancel = async () => {
    if (!pending) return;
    const r=await send({action:"cancel",attempt:pending.attempt});
    if (r?.phase==="waiting" || r?.phase==="expired") wait(undefined);
  };
  const change = async (body:object) => {
    lock(true); show(undefined);
    const r = await send(body);
    if (r?.ok) update(r);
    else show({platform:"elevenlabs",text:"Could not save ElevenLabs settings. Try again."});
    lock(false);
  };
  const start = async (platform:string,owner?:string) => {
    if (working || pending) return;
    if (!status?.providers[platform]) {
      const text=!status ? (machine ? "Check that this computer is online and running the latest version of Fridae." :
        "Update the local app or choose a paired server under Manage accounts on.") :
        !status.providers.elevenlabs ? "Browser sign-in needs a public HTTPS callback address on this server." :
        "Register this server with "+providers[platform]+" to enable browser sign-in.";
      show({platform,text}); void reload(); return;
    }
    lock(true); show(undefined);
    // Open synchronously to keep the user's browser gesture, then detach the tab.
    const browser = store.get().status?.web_mode || !/^(127\.0\.0\.1|localhost|\[::1\])$/.test(location.hostname);
    const tab = browser ? window.open("about:blank","_blank") : null;
    if (tab) tab.opener=null;
    try {
      const r = await send({action:"start",platform,owner});
      if (!r?.ok || !r.attempt || new URL(r.url).origin!==origins[platform]) throw Error();
      if (!alive.current) { tab?.close(); void send({action:"cancel",attempt:r.attempt}); return; }
      wait({platform,attempt:r.attempt,url:r.url});
      if (tab && !tab.closed) tab.location.replace(r.url);
      else if (!browser) await quiet("/api/open-url",{url:r.url});
    } catch {
      tab?.close();
      show({platform,text:"Could not open sign-in. Check the server setup and try again."});
    } finally { lock(false); }
  };
  return {start,change,cancel,pending,notice,status,providers,busy:working || !!pending || status===undefined};
}
export type Login = ReturnType<typeof useShortsLogin>;
