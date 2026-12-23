/* The phone's own layer: the tabs, the bar of tabs, the pages that open over them, and the movement between screens. */
import { useLayoutEffect, useRef, useState } from "preact/hooks";
import { useStore } from "../store";
import { settling, undoSettle } from "../sidebar/org";
import { sideNote } from "../sidebar/org";
import { still } from "../util";
import { phone } from "./mode";
import { goTab, items, move, partOf, tab, topOf, type Screen, type Tab } from "./nav";
import { ChatsTab, newChat } from "./Chats";
import { ChangesPage, JobsPage, ProjectPage, ProjectsTab, SetupPage } from "./Projects";
import { SettingsTab } from "./SettingsTab";
import { GLIDE } from "./Sheet";
import { toast, toastGone, toasted } from "./toast";
import { ChatsIcon, ComposeIcon, FoldersIcon, SettingsIcon, StatsIcon } from "./icons";
import "./phone.css";

const TABS: [Tab, string, preact.JSX.Element][] = [["chats", "Chats", ChatsIcon], ["projects", "Projects", FoldersIcon], ["stats", "Stats", StatsIcon], ["settings", "Settings", SettingsIcon]];

/* --- which part of the page is in front, and how it gets there --- */
const elsOf = (part: string): HTMLElement[] => (part === "root" ? [".ph-root", ...(tab.get() === "stats" ? ["#ud"] : [])]
  : part === "stage" ? [".stage"] : part === "settings" ? ["#sd"] : [`.ph-page[data-part="${part}"]`])
  .map((q) => document.querySelector<HTMLElement>(q)).filter((x): x is HTMLElement => !!x);
const every = () => [...document.querySelectorAll<HTMLElement>(".ph-root, .stage, #sd, #ud, .ph-page")];
let front = "", playing: Animation[] = [], turn = 0;

function place(shown: HTMLElement[], live: HTMLElement[]) {
  for (const el of every()) {
    const on = shown.includes(el);
    el.classList.toggle("ph-front", on);
    el.inert = !live.includes(el);
    if (!on) el.style.zIndex = "";
  }
}
function arrange(done: () => void) {
  const part = partOf(topOf()), to = elsOf(part);
  playing.forEach((a) => a.finish()); playing = [];
  if (part === front || !front) { front = part; to.forEach((el) => { el.style.zIndex = part === "root" ? "" : "40"; }); place(to, to); done(); return; }
  const from = elsOf(front), mine = ++turn, back = move.back, n = items.get().filter((i) => i.screen).length;
  front = part;
  to.forEach((el) => { if (part !== "root") el.style.zIndex = String(40 + n * 2); });
  if (back) from.forEach((el) => { el.style.zIndex = String(41 + (n + 1) * 2); });
  const end = () => { if (mine !== turn) return; place(elsOf(front), elsOf(front)); done(); };
  if (move.quick || still()) { place(to, to); end(); return; }
  place([...from, ...to], to);
  const how = { duration: back ? 300 : 360, easing: GLIDE };
  const over = back ? from : to, under = back ? to : from;
  playing = [
    ...over.map((el) => el.animate(back ? [{ transform: "none" }, { transform: "translateX(100%)" }] : [{ transform: "translateX(100%)" }, { transform: "none" }], { ...how, fill: "both" })),
    ...under.map((el) => el.animate(back ? [{ transform: "translateX(-22%)", opacity: 0.5 }, { transform: "none", opacity: 1 }] : [{ transform: "none", opacity: 1 }, { transform: "translateX(-22%)", opacity: 0.5 }], { ...how, fill: "both" })),
  ];
  const all = playing;
  void Promise.allSettled(all.map((a) => a.finished)).then(() => { end(); all.forEach((a) => a.cancel()); });
}

const PAGES: Record<string, (s: any) => preact.JSX.Element> = {
  project: (s) => <ProjectPage key={s.path} path={s.path} />, setup: () => <SetupPage />, changes: () => <ChangesPage />, jobs: () => <JobsPage />,
};

function Toast() {
  const t = toasted.use(), s = settling.use(), undo = s.ids.length > 0 && !s.done, note = sideNote.use(), seen = useRef(0);
  useLayoutEffect(() => { if (note.n && note.n !== seen.current) { seen.current = note.n; toast(note.text); } }, [note.n]);
  const last = useRef<any>(null), on = undo || !!t;
  if (undo) last.current = { text: s.ids.length === 1 ? `Settled “${s.names[0]}”` : `Settled ${s.ids.length} chats`, undo: true };
  else if (t) last.current = t;
  const v = last.current;
  return (
    <div class={"ph-toast" + (on ? " on" : "")} role="status" aria-live="polite" inert={!on}>
      {v && <span>{v.text}</span>}
      {v?.undo ? <button type="button" onClick={undoSettle}>Undo</button> : v?.more ? <span key={v.n} ref={(el) => { if (el && !el.firstChild) el.append(v.more); }} onClick={toastGone} /> : null}
    </div>
  );
}

export function Phone() {
  const on = phone.use(), here = tab.use(), list = items.use(), asks = useStore((s) => s.chats.some((c) => c.asking));
  const first = useStore((s) => !!s.status.first_run || s.wizardPreview);
  /* a page stays drawn until it has moved out of view */
  const [kept, keep] = useState<Screen[]>([]), was = useRef<Screen[]>([]);
  const pages = list.map((i) => i.screen).filter((s): s is Screen => !!s && !!PAGES[s.k]);
  const drawn = [...pages, ...[...was.current, ...kept].filter((s, i, a) => a.indexOf(s) === i && !pages.some((p) => p.k === s.k))];
  const topPart = partOf(topOf(list));
  useLayoutEffect(() => {
    if (!on) { front = ""; every().forEach((el) => { el.classList.remove("ph-front"); el.style.zIndex = ""; if (el.matches(".stage")) el.inert = false; }); return; }
    const now = pages; was.current = drawn;
    /* Settings and Stats are drawn by the app a moment after they are asked for */
    const frame = requestAnimationFrame(() => arrange(() => { was.current = now; if (drawn.length !== now.length) keep(now); }));
    return () => cancelAnimationFrame(frame);
  }, [on, topPart, here, list.length]);
  if (!on) return null;
  return <>
    <div class="ph-root">
      {([["chats", ChatsTab], ["projects", ProjectsTab], ["settings", SettingsTab]] as const).map(([id, View]) => <div key={id} class={"ph-tab" + (here === id ? " on" : "")} inert={here !== id}><View /></div>)}
    </div>
    <div class="ph-dock" inert={topPart !== "root" || first}>
      <nav class="ph-tabs" aria-label="Main">
        <i class="ph-tabs-hi" style={{ transform: `translateX(${TABS.findIndex((t) => t[0] === here) * 100}%)` }} aria-hidden="true" />
        {TABS.map(([id, name, icon]) => <button type="button" key={id} aria-current={here === id ? "page" : undefined} onClick={() => goTab(id)}>{icon}<span>{name}</span>{id === "chats" && asks && <i class="ph-dot" role="img" aria-label="A chat needs an answer" />}</button>)}
      </nav>
      <button type="button" class="ph-new" aria-label="New chat" onClick={newChat}>{ComposeIcon}</button>
    </div>
    {drawn.map((s) => <div class="ph-page" key={s.k} data-part={s.k}>{PAGES[s.k](s)}</div>)}
    <Toast />
  </>;
}
