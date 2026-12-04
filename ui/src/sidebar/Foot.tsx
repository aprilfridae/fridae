/* The sidebar's foot: the update button when an update is on its way or ready, then the control center: one switch
   of the app's places, Chat, Overview, Settings, Usage and, while the project in front (or last in front) is a game,
   Promos at the end. The sidebar turns into the list of the place in front (Overview's maps, Settings' pages, Usage's
   AIs, a game's promos); the one in front is lit, its background sliding to it, and pressing another goes there
   (Chat, or Settings or Usage pressed again, closes Settings or Usage: back to where you were), sliding there
   (screen.ts). Promos grows into
   the switch and shrinks out of it as a game comes to the front and goes. Then one dot while something the chat in
   front needs is not connected. The foot stays in sight and in reach while Settings or Usage is open; its height is
   --foot-h, so their list stops above it. The Chat, Usage and Settings icons are from the Noun Project
   (THIRD_PARTY.md). */
import { useEffect, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { store, useStore } from "../store";
import { H } from "../chat/host";
import { host } from "../host";
import { isGameProj } from "../project/kind";
import { closeRoutines, closeSetup, closeUsage, openRoutines, openSetup, openUsage } from "../windows";
import { goScreen } from "../screen";

/* "Restart to update", or how far the download is. With chats at work the first press only asks. */
function Update() {
  const u = useStore((s) => (s.status && s.status.update) || null) || {}, polls = useStore((s) => s.polls);
  const [sure, setSure] = useState(false), [going, setGoing] = useState(false), t = useRef(0), tip = useRef<string | undefined>(undefined), said = useRef("");
  const ready = u.status === "ready", busy = u.status === "downloading";
  /* "Restarting..." stands until the status is next asked for: if the app is still here then, the button is back */
  useEffect(() => { setGoing(false); }, [polls]);
  if (ready) tip.current = "Version " + u.latest + (u.notes ? "\n\n" + u.notes : "");
  const press = async () => {
    if (!ready) return;
    if (store.get().chats.some((p) => p.busy) && !sure) { setSure(true); clearTimeout(t.current); t.current = setTimeout(() => setSure(false), 4000) as unknown as number; return; }
    setGoing(true); await api("/api/update", { action: "install" });
  };
  const words = going ? "Restarting..." : sure && ready ? "Chats are working. Restart anyway?" : ready ? "Restart to update" : busy ? "Updating " + Math.round((u.progress || 0) * 100) + "%" : "";
  if (words) said.current = words;   /* out of sight it keeps its last words, as it keeps its tooltip */
  return <button class={"upd" + (busy ? " busy" : "")} id="b-update" hidden={!ready && !busy} title={tip.current} onClick={press}>{said.current}</button>;
}

export function Foot() {
  /* on a brand-new install the welcome card walks through signing in, so the dot waits until that card is done */
  const welcome = useStore((s) => !!(s.status && (s.status as any).first_run));
  const off = useStore((s) => s.notConnected), usage = useStore((s) => s.usageOpen), setup = useStore((s) => s.settings.open), routines = useStore((s) => s.routinesOpen);
  const view = useStore((s) => s.nav.view), game = useStore((s) => isGameProj(s.nav.proj ?? s.nav.home));
  const said = off ? "Not connected: " + off.join(", ") + ". Press to see how to fix it." : undefined;
  const foot = useRef<HTMLDivElement>(null), seg = useRef<HTMLElement>(null);
  const here = setup ? "setup" : usage ? "usage" : routines ? "routines" : view === "all" ? "overview" : view === "promos" ? "promos" : "chat";
  /* the lit icon's background slides from the last one to it (again once Promos has grown in or shrunk away) */
  useEffect(() => { requestAnimationFrame(() => H.slideMark(seg.current)); const t = setTimeout(() => H.slideMark(seg.current), 260); return () => clearTimeout(t); }, [here, game]);
  /* Chat and Overview are pages of the window: Settings, Usage or Routines over them closes first */
  const toPage = (v: string) => goScreen(() => { closeSetup(); closeUsage(); closeRoutines(); if (v === "all" ? view !== "all" : view !== v) (v === "all" ? host.showAll() : host.setView(v)); });
  useEffect(() => {
    const el = foot.current; if (!el) return;
    const ro = new ResizeObserver(() => document.documentElement.style.setProperty("--foot-h", el.offsetHeight + "px"));
    ro.observe(el); return () => ro.disconnect();
  }, []);
  return (
    <div class="side-foot" ref={foot}>
      <Update />
      <div class="foot-row">
        <nav class="seg foot-seg" ref={seg} aria-label="Where you are">
          <button class={here === "chat" ? "on" : ""} id="b-chat" aria-label="Chat" title="Chat" aria-pressed={here === "chat" ? "true" : "false"} onClick={() => toPage("chat")}>
            <svg aria-hidden="true" width="16" height="16" viewBox="6 6 88 88" fill="currentColor"><path d="m77.801 11.199h-55.602c-6.8008 0-12.199 5.5-12.199 12.199v34.199c0 6.6992 5.5 12.199 12.199 12.199l5.8008 0.003906-1.6992 14.199c-0.60156 3.6992 3.5 6.1016 6.5 3.8984l18.5-18.199h26.5c6.8008 0 12.199-5.5 12.199-12.199v-34.102c0-6.7969-5.5-12.199-12.199-12.199zm-49.102 35.301c-3.3008 0-6-2.6992-6-6s2.6992-6 6-6 6.1016 2.6992 6.1016 6-2.8008 6-6.1016 6zm21.301 0c-3.3008 0-6-2.6992-6-6s2.6992-6 6-6 6.1016 2.6992 6.1016 6c-0.10156 3.3008-2.8008 6-6.1016 6zm21.301 0c-3.3008 0-6-2.6992-6-6s2.6992-6 6-6 6.1016 2.6992 6.1016 6c-0.10156 3.3008-2.8008 6-6.1016 6z" /></svg>
          </button>
          <button class={here === "overview" ? "on" : ""} id="b-ov" aria-label="Overview" title="Overview: every project and its chats, and the map of your knowledge" aria-pressed={here === "overview" ? "true" : "false"} onClick={() => toPage("all")}>
            <svg aria-hidden="true" width="16" height="16" viewBox="0 0 16 16" fill="currentColor"><rect x="1.5" y="1.5" width="5.5" height="5.5" rx="1.6" /><rect x="9" y="1.5" width="5.5" height="5.5" rx="1.6" /><rect x="1.5" y="9" width="5.5" height="5.5" rx="1.6" /><rect x="9" y="9" width="5.5" height="5.5" rx="1.6" /></svg>
          </button>
          <button class={here === "setup" ? "on" : ""} id="b-setup" aria-label="Settings" title="Settings" aria-pressed={here === "setup" ? "true" : "false"} onClick={() => (here === "setup" ? closeSetup() : openSetup())}>
            <svg aria-hidden="true" width="16" height="16" viewBox="1 1 98 98" fill="currentColor"><path fill-rule="evenodd" d="m50 73.988c-5.9609 0.054688-12.047-2.1172-16.965-7.0391-15.082-15.078-4.3359-40.965 16.965-40.965 21.297 0 32.047 25.887 16.965 40.965-4.918 4.918-11.004 7.0898-16.965 7.0391zm0-70.809h-3.8594v0.003906c-1.4727 0-3.8711-0.19531-4.2773 2.3125-0.67188 4.1719-1.0859 7.9883-6.1133 10.074-8.5859 3.5586-11.328-6.1992-15.012-2.5195l-7.668 7.668c-3.6836 3.6836 6.0742 6.4219 2.5195 15.012-3.4609 8.3555-12.238 3.8867-12.391 8.6562v11.195c0.085937 2.7188 3.3047 2.6992 5.25 3.0117 6.8906 1.1055 10.16 9.0352 6.0781 14.688-1.2539 1.7383-3.5039 3.9219-1.4609 5.9648l7.668 7.668c3.6875 3.6875 6.418-6.0781 15.008-2.5195 8.3633 3.4688 3.8867 12.234 8.6562 12.387 3.1875 0.050781 8.0078 0.050781 11.195 0 4.7695-0.15234 0.29688-8.918 8.6562-12.387 8.5898-3.5625 11.316 6.207 15.008 2.5195l7.668-7.668c2.043-2.043-0.20312-4.2266-1.4609-5.9648-4.082-5.6523-0.80859-13.578 6.0781-14.688 1.9453-0.3125 5.1641-0.29688 5.25-3.0117v-11.195c-0.14844-4.7695-8.9297-0.29688-12.387-8.6523-3.5547-8.5898 6.1992-11.328 2.5195-15.012l-7.668-7.668c-3.6836-3.6836-6.4258 6.0742-15.012 2.5195-5.0312-2.082-5.4414-5.9023-6.1133-10.074-0.40625-2.5117-2.8047-2.3125-4.2773-2.3125l0.003906-0.007812z" /></svg>
          </button>
          <button class={here === "usage" ? "on" : ""} id="b-use" aria-label="Usage" title="Usage" aria-pressed={here === "usage" ? "true" : "false"} onClick={() => (here === "usage" ? closeUsage() : openUsage())}>
            <svg aria-hidden="true" width="16" height="16" viewBox="5 5 90 90" fill="currentColor"><path fill-rule="evenodd" d="M30.55,60.926h15.2c0.467,0,0.851,0.166,1.149,0.5c0.334,0.301,0.5,0.684,0.5,1.15 v23.65c0,0.465-0.166,0.85-0.5,1.148c-0.299,0.334-0.683,0.5-1.149,0.5h-15.2c-0.467,0-0.866-0.166-1.199-0.5 c-0.334-0.299-0.5-0.684-0.5-1.148v-23.65c0-0.467,0.166-0.85,0.5-1.15C29.684,61.092,30.083,60.926,30.55,60.926z M5,35.727 c0-0.434,0.167-0.801,0.5-1.102c0.3-0.332,0.684-0.5,1.149-0.5h15.201c0.467,0,0.866,0.168,1.199,0.5 c0.301,0.301,0.45,0.668,0.45,1.102v50.5c0,0.465-0.149,0.85-0.45,1.148c-0.333,0.334-0.732,0.5-1.199,0.5H6.649 c-0.466,0-0.85-0.166-1.149-0.5C5.167,87.076,5,86.691,5,86.227V35.727z M54.25,12.125H69.5c0.467,0,0.851,0.168,1.149,0.5 c0.334,0.268,0.5,0.635,0.5,1.102v72.5c0,0.465-0.166,0.85-0.5,1.148c-0.299,0.334-0.683,0.5-1.149,0.5H54.25 c-0.433,0-0.816-0.166-1.149-0.5c-0.301-0.299-0.451-0.684-0.451-1.148v-72.5c0-0.467,0.15-0.834,0.451-1.102 C53.434,12.293,53.817,12.125,54.25,12.125z M76.55,35.727c0-0.434,0.15-0.801,0.45-1.102c0.3-0.332,0.684-0.5,1.149-0.5h15.25 c0.434,0,0.817,0.168,1.15,0.5c0.301,0.301,0.45,0.668,0.45,1.102v50.5c0,0.465-0.149,0.85-0.45,1.148 c-0.333,0.334-0.717,0.5-1.15,0.5h-15.25c-0.466,0-0.85-0.166-1.149-0.5c-0.3-0.299-0.45-0.684-0.45-1.148V35.727z" /></svg>
          </button>
          <button class={here === "routines" ? "on" : ""} id="b-routines" aria-label="Director" title="Director: autonomous agents, jobs, plans, connections & skills marketplace" aria-pressed={here === "routines" ? "true" : "false"} onClick={() => (here === "routines" ? closeRoutines() : openRoutines("overview"))}>
            <svg aria-hidden="true" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><circle cx="8" cy="8" r="5.5" /><circle cx="8" cy="8" r="1.8" fill="currentColor" stroke="none" /></svg>
          </button>
          {/* a game's promo videos: only while a game is (or was last) in front; it grows in and shrinks away */}
          <button class={(here === "promos" ? "on" : "") + (game ? "" : " gone")} id="b-promos" aria-label="Promos" title="Promos: promo videos made from your gameplay clips" aria-pressed={here === "promos" ? "true" : "false"}
            aria-hidden={game ? undefined : "true"} tabIndex={game ? undefined : -1} onClick={() => toPage("promos")}>
            <svg aria-hidden="true" width="16" height="16" viewBox="0 0 16 16" fill="currentColor"><path fill-rule="evenodd" d="M3.5 2h9A2.5 2.5 0 0 1 15 4.5v7a2.5 2.5 0 0 1-2.5 2.5h-9A2.5 2.5 0 0 1 1 11.5v-7A2.5 2.5 0 0 1 3.5 2zm3 3.2v5.6c0 .4.45.65.8.43l4.3-2.8a.5.5 0 0 0 0-.86l-4.3-2.8a.5.5 0 0 0-.8.43z" /></svg>
          </button>
        </nav>
        <button class="conn" id="b-conn" hidden={welcome || !off || !off.length} title={said} aria-label={said} onClick={() => openSetup(off && off.every((x) => x === "Roblox Studio" || x === "Blender") ? "tools" : "connections")}><span class="dot miss"></span></button>
      </div>
    </div>
  );
}
