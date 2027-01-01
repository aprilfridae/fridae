import type { ComponentChildren } from "preact";
import { useEffect, useRef, useState } from "preact/hooks";
import { still } from "../motion";
import { api } from "../api";
import { store, useStore } from "../store";
import { H } from "../chat/host";
import { host } from "../host";
import { installs } from "../settings/catalog";
import { shortsEnabled } from "../promos/model";
import { closeSetup, closeUsage, openSetup, openUsage } from "../windows";
import { goScreen } from "../screen";
import { botsPage, engines, enterBots, leaveBots } from "../bots/page";
import { managers } from "../manager/model";
import { solid } from "../ui/icons";

const ChatIcon = <svg aria-hidden="true" width="16" height="16" viewBox="6 6 88 88" fill="currentColor"><path d="m77.801 11.199h-55.602c-6.8008 0-12.199 5.5-12.199 12.199v34.199c0 6.6992 5.5 12.199 12.199 12.199l5.8008 0.003906-1.6992 14.199c-0.60156 3.6992 3.5 6.1016 6.5 3.8984l18.5-18.199h26.5c6.8008 0 12.199-5.5 12.199-12.199v-34.102c0-6.7969-5.5-12.199-12.199-12.199zm-49.102 35.301c-3.3008 0-6-2.6992-6-6s2.6992-6 6-6 6.1016 2.6992 6.1016 6-2.8008 6-6.1016 6zm21.301 0c-3.3008 0-6-2.6992-6-6s2.6992-6 6-6 6.1016 2.6992 6.1016 6c-0.10156 3.3008-2.8008 6-6.1016 6zm21.301 0c-3.3008 0-6-2.6992-6-6s2.6992-6 6-6 6.1016 2.6992 6.1016 6c-0.10156 3.3008-2.8008 6-6.1016 6z" /></svg>;
const UsageIcon = <svg aria-hidden="true" width="16" height="16" viewBox="5 5 90 90" fill="currentColor"><path fill-rule="evenodd" d="M30.55,60.926h15.2c0.467,0,0.851,0.166,1.149,0.5c0.334,0.301,0.5,0.684,0.5,1.15 v23.65c0,0.465-0.166,0.85-0.5,1.148c-0.299,0.334-0.683,0.5-1.149,0.5h-15.2c-0.467,0-0.866-0.166-1.199-0.5 c-0.334-0.299-0.5-0.684-0.5-1.148v-23.65c0-0.467,0.166-0.85,0.5-1.15C29.684,61.092,30.083,60.926,30.55,60.926z M5,35.727 c0-0.434,0.167-0.801,0.5-1.102c0.3-0.332,0.684-0.5,1.149-0.5h15.201c0.467,0,0.866,0.168,1.199,0.5 c0.301,0.301,0.45,0.668,0.45,1.102v50.5c0,0.465-0.149,0.85-0.45,1.148c-0.333,0.334-0.732,0.5-1.199,0.5H6.649 c-0.466,0-0.85-0.166-1.149-0.5C5.167,87.076,5,86.691,5,86.227V35.727z M54.25,12.125H69.5c0.467,0,0.851,0.168,1.149,0.5 c0.334,0.268,0.5,0.635,0.5,1.102v72.5c0,0.465-0.166,0.85-0.5,1.148c-0.299,0.334-0.683,0.5-1.149,0.5H54.25 c-0.433,0-0.816-0.166-1.149-0.5c-0.301-0.299-0.451-0.684-0.451-1.148v-72.5c0-0.467,0.15-0.834,0.451-1.102 C53.434,12.293,53.817,12.125,54.25,12.125z M76.55,35.727c0-0.434,0.15-0.801,0.45-1.102c0.3-0.332,0.684-0.5,1.149-0.5h15.25 c0.434,0,0.817,0.168,1.15,0.5c0.301,0.301,0.45,0.668,0.45,1.102v50.5c0,0.465-0.149,0.85-0.45,1.148 c-0.333,0.334-0.717,0.5-1.15,0.5h-15.25c-0.466,0-0.85-0.166-1.149-0.5c-0.3-0.299-0.45-0.684-0.45-1.148V35.727z" /></svg>;
const SetupIcon = <svg aria-hidden="true" width="16" height="16" viewBox="1 1 98 98" fill="currentColor"><path fill-rule="evenodd" d="m50 73.988c-5.9609 0.054688-12.047-2.1172-16.965-7.0391-15.082-15.078-4.3359-40.965 16.965-40.965 21.297 0 32.047 25.887 16.965 40.965-4.918 4.918-11.004 7.0898-16.965 7.0391zm0-70.809h-3.8594v0.003906c-1.4727 0-3.8711-0.19531-4.2773 2.3125-0.67188 4.1719-1.0859 7.9883-6.1133 10.074-8.5859 3.5586-11.328-6.1992-15.012-2.5195l-7.668 7.668c-3.6836 3.6836 6.0742 6.4219 2.5195 15.012-3.4609 8.3555-12.238 3.8867-12.391 8.6562v11.195c0.085937 2.7188 3.3047 2.6992 5.25 3.0117 6.8906 1.1055 10.16 9.0352 6.0781 14.688-1.2539 1.7383-3.5039 3.9219-1.4609 5.9648l7.668 7.668c3.6875 3.6875 6.418-6.0781 15.008-2.5195 8.3633 3.4688 3.8867 12.234 8.6562 12.387 3.1875 0.050781 8.0078 0.050781 11.195 0 4.7695-0.15234 0.29688-8.918 8.6562-12.387 8.5898-3.5625 11.316 6.207 15.008 2.5195l7.668-7.668c2.043-2.043-0.20312-4.2266-1.4609-5.9648-4.082-5.6523-0.80859-13.578 6.0781-14.688 1.9453-0.3125 5.1641-0.29688 5.25-3.0117v-11.195c-0.14844-4.7695-8.9297-0.29688-12.387-8.6523-3.5547-8.5898 6.1992-11.328 2.5195-15.012l-7.668-7.668c-3.6836-3.6836-6.4258 6.0742-15.012 2.5195-5.0312-2.082-5.4414-5.9023-6.1133-10.074-0.40625-2.5117-2.8047-2.3125-4.2773-2.3125l0.003906-0.007812z" /></svg>;
const PromosIcon = <svg aria-hidden="true" width="16" height="16" viewBox="8.33 8.33 83.34 83.34" fill="currentColor"><path fill-rule="evenodd" d="m63.336 13.543c3.4453 0 6.2227-0.003907 8.4609 0.17969 2.2773 0.18359 4.2773 0.58203 6.1289 1.5234 2.9414 1.5 5.3281 3.8867 6.8281 6.8281 0.94141 1.8516 1.3398 3.8516 1.5234 6.1289 0.18359 2.2383 0.17969 5.0156 0.17969 8.4609v26.672c0 3.4453 0.003907 6.2227-0.17969 8.4609-0.18359 2.2773-0.58203 4.2773-1.5234 6.1289-1.5 2.9414-3.8867 5.3281-6.8281 6.8281-1.8516 0.94141-3.8516 1.3398-6.1289 1.5234-2.2383 0.18359-5.0156 0.17969-8.4609 0.17969h-26.672c-3.4453 0-6.2227 0.003907-8.4609-0.17969-2.2773-0.18359-4.2773-0.58203-6.1289-1.5234-2.9414-1.5-5.3281-3.8867-6.8281-6.8281-0.94141-1.8516-1.3398-3.8516-1.5234-6.1289-0.18359-2.2383-0.17969-5.0156-0.17969-8.4609v-26.672c0-3.4453-0.003907-6.2227 0.17969-8.4609 0.18359-2.2773 0.58203-4.2773 1.5234-6.1289 1.5-2.9414 3.8867-5.3281 6.8281-6.8281 1.8516-0.94141 3.8516-1.3398 6.1289-1.5234 2.2383-0.18359 5.0156-0.17969 8.4609-0.17969zm-19.883 21.184c-1.207 0.085938-2.3164 0.69141-3.0391 1.6602-0.83203 1.1094-0.83203 3.0977-0.83203 7.0742v13.078c0 3.9766 0 5.9648 0.83203 7.0742 0.72266 0.96875 1.832 1.5742 3.0391 1.6602 1.3828 0.10156 3.0547-0.97656 6.3984-3.1289l10.176-6.5391c2.9023-1.8633 4.3555-2.7969 4.8555-3.9805 0.44141-1.0391 0.44141-2.2109 0-3.25-0.5-1.1836-1.9531-2.1172-4.8555-3.9805l-10.176-6.5391c-3.3438-2.1523-5.0156-3.2305-6.3984-3.1289z" /></svg>;

/* a Bot's face, as a sign */
const BotsIcon = solid(16, 32, <path fill-rule="evenodd" d="M16 2.500c8.200 0 13.500 5.300 13.500 13.500S24.200 29.500 16 29.500 2.500 24.200 2.500 16 7.800 2.500 16 2.500Zm-4.200 9.200a1.900 1.900 0 0 0-1.900 1.900v3.800a1.900 1.900 0 0 0 3.800 0v-3.800a1.900 1.900 0 0 0-1.900-1.900Zm8.400 0a1.900 1.900 0 0 0-1.900 1.900v3.800a1.900 1.900 0 0 0 3.800 0v-3.800a1.900 1.900 0 0 0-1.900-1.900Z" />);

function Update() {
  const u = useStore((s) => s.status?.update || null) || {}, polls = useStore("polls");
  const [sure, setSure] = useState(false), [going, setGoing] = useState(false);
  const t = useRef(0), tip = useRef<string | undefined>(undefined);
  const ready = u.status === "ready", busy = u.status === "downloading";
  useEffect(() => { setGoing(false); }, [polls]);
  useEffect(() => () => clearTimeout(t.current), []);
  if (ready) tip.current = "Version " + u.latest + (u.notes ? "\n\n" + u.notes : "");
  const press = async () => {
    if (!ready) return;
    if (store.get().chats.some((p) => p.busy) && !sure) {
      setSure(true); clearTimeout(t.current); t.current = setTimeout(() => setSure(false), 4000) as unknown as number;
      return;
    }
    setGoing(true);
    await api("/api/update", { action: "install" });
  };
  const phase = going ? "starting" : sure && ready ? "confirm" : ready ? "ready" : "download";
  const percent = Math.round(Math.min(1, Math.max(0, u.progress || 0)) * 100);
  const words = { starting: "Restarting…", confirm: "Chats busy. Restart anyway?", ready: "Restart to update", download: "Downloading" }[phase];
  return (
    <button class="upd" id="b-update" hidden={!ready && !busy} title={tip.current} onClick={press}
      aria-disabled={!ready} data-phase={phase}>
      {/* Only a change of phase animates the label. Polls update the number and line in place. */}
      <span class="upd-face" key={phase}>
        {phase !== "confirm" && <svg aria-hidden="true" width="16" height="16" viewBox="0 0 24 24" fill="none"
          stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
          <path d={phase === "download" ? "M12 3v12m-5-5 5 5 5-5M4 16v4h16v-4" : "M4 10a8 8 0 1 1 1 7M4 4v6h6"} />
        </svg>}
        {words}
        {phase === "download" && <span class="upd-percent">{percent}%</span>}
      </span>
      {phase === "download" && <span class="upd-line" style={{ transform: `scaleX(${percent / 100})` }} />}
    </button>
  );
}

const NavBtn = ({ id, label, title, active, show = true, onClick, children }: {
  id: string; label: string; title: string; active: boolean; show?: boolean; onClick: () => void; children: ComponentChildren;
}) => (
  <button
    class={(active ? "on" : "") + (show ? "" : " gone")} id={id} aria-label={label} title={title}
    aria-pressed={active} aria-hidden={show ? undefined : "true"} tabIndex={show ? undefined : -1}
    onClick={onClick}
  >
    {children}
  </button>
);

export function Foot() {
  const welcome = useStore((s) => !!(s.status as any)?.first_run);
  const off = useStore("notConnected"), usage = useStore("usageOpen");
  const setup = useStore((s) => s.settings.open);
  const view = useStore((s) => s.nav.view), available = installs.use().shorts === "on", shorts = useStore(s => available && shortsEnabled(s.status, s.projects.find(p => p.path === (s.nav.proj ?? s.nav.home))));
  const said = off ? `Not connected: ${off.join(", ")}. Press to see how to fix it.` : undefined;
  /* Bots live on a Linux server: with none of one's own or linked, and no Bot from before, there is no page for them */
  const has = Object.keys(engines.use()).length + Object.keys(managers.use()).length > 0;
  const inBots = botsPage.use(), foot = useRef<HTMLDivElement>(null), seg = useRef<HTMLElement>(null);
  const here = setup ? "setup" : usage ? "usage" : view === "promos" ? "promos" : inBots && view === "chat" ? "bots" : "chat";

  useEffect(() => {
    requestAnimationFrame(() => H.slideMark(seg.current));
    const t = setTimeout(() => H.slideMark(seg.current), 260);
    return () => clearTimeout(t);
  }, [here, shorts, has]);
  useEffect(() => {
    const el = foot.current;
    if (!el) return;
    let lastH = -1, shown = false;
    const ro = new ResizeObserver((entries) => {
      const h = Math.round(entries[0]?.borderBoxSize?.[0]?.blockSize ?? el.offsetHeight);
      if (h > 0 && h !== lastH) {
        // On desktop the project list sits below this row. Ease it from its previous
        // position on show/hide without reserving an empty row when there's no update.
        const visible = !!el.querySelector(".upd:not([hidden])");
        const list = el.nextElementSibling;
        if (lastH > 0 && shown !== visible && list?.matches(".side-body-wrap") && !still()) {
          list.animate(
            [{ transform: `translateY(${lastH - h}px)` }, { transform: "none" }],
            { duration: 180, easing: getComputedStyle(el).getPropertyValue("--ease").trim() },
          );
        }
        shown = visible;
        lastH = h;
        document.documentElement.style.setProperty("--foot-h", h + "px");
      }
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const toPage = (v: string) => goScreen(() => { closeSetup(); closeUsage(); if (view !== v) host.setView(v); });
  return (
    <div class="side-foot" ref={foot}>
      <Update />
      <div class="foot-row">
        <nav class="seg foot-seg" ref={seg} aria-label="Where you are">
          <NavBtn id="b-chat" label="Chat" title="Chat" active={here === "chat"} onClick={() => { toPage("chat"); leaveBots(); }}>{ChatIcon}</NavBtn>
          <NavBtn id="b-bots" label="Bots" title="Bots" show={has} active={here === "bots"} onClick={() => { toPage("chat"); void enterBots(); }}>{BotsIcon}</NavBtn>
          <NavBtn id="b-promos" label="Shorts" title="Shorts" active={here === "promos"} show={shorts} onClick={() => toPage("promos")}>{PromosIcon}</NavBtn>
          <NavBtn id="b-use" label="Stats" title="Stats: AI usage and socials" active={here === "usage"} onClick={() => (here === "usage" ? closeUsage() : openUsage())}>{UsageIcon}</NavBtn>
          <NavBtn id="b-setup" label="Settings" title="Settings" active={here === "setup"} onClick={() => (here === "setup" ? closeSetup() : openSetup())}>{SetupIcon}</NavBtn>
        </nav>
        <button class="conn" id="b-conn" hidden={welcome || !off?.length} title={said} aria-label={said} onClick={() => openSetup(off?.every((x) => x === "Roblox Studio" || x === "Blender") ? "tools" : "ais")}>
          <span class="dot miss" />
        </button>
      </div>
    </div>
  );
}
