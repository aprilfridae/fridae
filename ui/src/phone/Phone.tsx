/* A phone's own layer: the places of the dock under the starry bar, the bar at the foot of the screen (Console.tsx), and
   the movement between them and the screens that open over them. Everything on it is the app's own: the sidebar's list,
   Settings' list, Stats, the map, the chat with its bar and message box. */
import { useEffect, useLayoutEffect, useRef } from "preact/hooks";
import { useStore } from "../store";
import { listen, still } from "../util";
import { playRows } from "../screen";
import { closeProject, pd, stripOpen } from "../project/strip";
import { List } from "../sidebar/List";
import { RenameBox } from "../sidebar/Rename";
import { SettleNotice } from "../sidebar/SettleNotice";
import { settling, sideNote } from "../sidebar/org";
import { PhoneHead } from "../sidebar/SideHead";
import { NavList } from "../settings/NavList";
import { resolvePage, showPage } from "../settings/state";
import { Console, settingsFind } from "./Console";
import { phoneSettings } from "./link";
import { phone } from "./mode";
import { useGestures, type Slide } from "./gestures";
import { back as goBack, items, move, partOf, tab, topOf, useBack, type Tab } from "./nav";

const one = (q: string) => document.querySelector<HTMLElement>(q);
/* The parts of the page a place or a screen is made of. */
const LAYER: Partial<Record<Tab, string>> = { stats: "#ud", map: ".stage", shorts: ".stage" };
const partsOf = (part: string, here: Tab) => (part === "root" ? [".ph-root", ".ph-sky", LAYER[here] || ""] : [part === "stage" ? ".stage" : "#sd"])
  .map((q) => (q ? one(q) : null)).filter((x): x is HTMLElement => !!x);
const every = () => [...document.querySelectorAll<HTMLElement>(".ph-root, .ph-sky, .stage, #sd, #ud")];

const EASE = "cubic-bezier(0.22, 1, 0.36, 1)";
let front = "", was: Tab = "chats", wasChat = false, playing: Animation[] = [], turn = 0;

const fade = (els: Iterable<Element>, on: boolean, duration: number, delay = 0) =>
  [...els].map((el) => el.animate([{ opacity: on ? 0 : 1 }, { opacity: on ? 1 : 0 }], { duration, delay, easing: "ease", fill: "both" }));

/* `ph-place` is for what the place in front is made of: a chat that is still sliding away keeps its top bar. */
function place(shown: HTMLElement[], live: HTMLElement[]) {
  const here = front === "root" ? partsOf(front, was) : [];
  for (const el of every()) {
    const on = shown.includes(el);
    el.classList.toggle("ph-front", on);
    el.classList.toggle("ph-place", here.includes(el));
    el.inert = !live.includes(el);
    if (!on) el.style.zIndex = "";
  }
}
/* The movement is over, or there was none: a place lies under the bar at the foot, a screen over it. */
function rest() {
  const now = partsOf(front, was);
  now.forEach((el) => { el.style.zIndex = front === "root" ? "" : "42"; });
  place(now, now);
}

/* The strip where the phone shows the time takes the colour of the bar under it: a place's sky, or else the page's. */
let swatch: CanvasRenderingContext2D | null = null;
function tint(sky: boolean) {
  const under = one(sky ? ".ph-sky .sky" : "body");
  if (!under || !(swatch ||= document.createElement("canvas").getContext("2d", { willReadFrequently: true }))) return;
  swatch.fillStyle = getComputedStyle(under).backgroundColor; swatch.fillRect(0, 0, 1, 1);
  one("meta[name=theme-color]")?.setAttribute("content", `rgb(${[...swatch.getImageData(0, 0, 1, 1).data.slice(0, 3)].join(" ")})`);
}

/* The bar at the foot and the message box are the same box of glass at the same place. While one screen gives way to the
   other the box stays where it is, takes the other's height, and only what is in it changes. The round button is in the
   same corner of both. `w` is how far the screen itself slides. Returns what to undo when it is over, or null when the
   chat has no message box. */
function join(coming: boolean, ms: number, w: number) {
  const stage = one(".stage")!, bar = one(".ph-bar"), box = stage.querySelector<HTMLElement>(".composer"), dock = box?.closest<HTMLElement>(".dock");
  if (!bar || !box || !dock || !box.offsetHeight) return null;
  const how = { duration: ms, easing: EASE, fill: "both" as const }, rise = bar.offsetHeight - box.offsetHeight + "px";
  const inBox = box.querySelectorAll(":scope > :not(.cm-glass, .sprout, [hidden])"), inBar = bar.querySelectorAll(".ph-tools, .foot-seg"), round = bar.querySelectorAll(".ph-new");
  const away = { transform: `translateX(${-w}px)` }, here = { transform: "none" };
  stage.classList.add("ph-join"); bar.parentElement!.classList.add("ph-ghost");
  const anims = [
    dock.animate(coming ? [away, here] : [here, away], how),
    box.animate(coming ? [{ "--rise": rise }, { "--rise": "0px" }] : [{ "--rise": "0px" }, { "--rise": rise }], how),
    ...(coming ? [...fade(inBar, false, 120), ...fade(inBox, true, 200, 70), ...fade(round, false, 120, 270)]
      : [...fade(round, true, 60), ...fade(inBox, false, 120, 50), ...fade(inBar, true, 200, 90)]),
  ];
  return { anims, undo: () => { stage.classList.remove("ph-join"); bar.parentElement!.classList.remove("ph-ghost"); } };
}

/* A finger that goes to the right takes the screen along, and what is under it comes into view. `at` is how far it is. */
let at = 0;
const beneath = () => partsOf(partOf(topOf(items.get().slice(0, -1))), was);
const push = (over: HTMLElement[], under: HTMLElement[], px: number) => {
  const p = px / Math.max(1, over[0]?.offsetWidth || 1);
  over.forEach((el) => { el.style.transform = px ? `translateX(${px}px)` : ""; });
  under.forEach((el) => { el.style.transform = px ? `translateX(${-22 * (1 - p)}%)` : ""; el.style.opacity = px ? String(0.4 + 0.6 * p) : ""; });
};
const slide: Slide = {
  ready: () => !!front && front !== "root" && !playing.length && !!items.get().at(-1)?.screen,
  by(px) {
    const over = partsOf(front, was), under = beneath();
    if (over.some((el) => under.includes(el))) return; // the map is under its chat on the same stage
    if (!at && px) { over.forEach((el) => { el.style.zIndex = "43"; }); place([...under, ...over], over); }
    push(over, under, at = Math.max(0.01, px));
  },
  done(go) {
    if (go) { goBack(); return; }
    if (!at) return;
    const over = partsOf(front, was), under = beneath(), from = at, mine = ++turn;
    push(over, under, at = 0);
    if (still()) { rest(); return; }
    const how = { duration: 240, easing: EASE }, p = from / Math.max(1, over[0].offsetWidth);
    const all = playing = [...over.map((el) => el.animate([{ transform: `translateX(${from}px)` }, { transform: "none" }], how)),
      ...under.map((el) => el.animate([{ transform: `translateX(${-22 * (1 - p)}%)`, opacity: 0.4 + 0.6 * p }, { transform: "translateX(-22%)", opacity: 0.4 }], how))];
    void Promise.allSettled(all.map((a) => a.finished)).then(() => { if (playing === all) playing = []; if (mine === turn) rest(); all.forEach((a) => anew((a.effect as KeyframeEffect).target as HTMLElement)); });
  },
};

function arrange(here: Tab) {
  const top = topOf(), part = partOf(top), to = partsOf(part, here), chat = top?.k === "chat" || wasChat;
  wasChat = top?.k === "chat";
  playing.forEach((a) => a.finish()); playing = [];
  if (part === front || !front) {
    const moved = part === "root" && front === "root" && here !== was;
    front = part; was = here;
    rest();
    if (moved) playRows(() => one(here === "settings" ? ".ph-tab.on .st-nav-in" : ".ph-tab.on .side-list"));
    return;
  }
  const from = partsOf(front, was), mine = ++turn, back = move.back;
  /* the map is drawn on the same stage as the chat that opens from it: nothing slides, and the bars change over it */
  const same = from.some((el) => to.includes(el));
  front = part; was = here;
  /* a screen that was pushed off goes on from where the finger let go of it, with its own bar */
  const pushed = back ? at : 0, w = from[0]?.offsetWidth || 1, p = pushed / w;
  if (at) { every().forEach((el) => { el.style.transform = el.style.opacity = ""; }); at = 0; }
  if (move.quick || still() || (same && !chat)) { rest(); return; }
  (back ? from : to).forEach((el) => { el.style.zIndex = same ? "" : "43"; });
  place([...from, ...to], to);
  const ms = back ? Math.round(320 - 160 * p) : 380, how = { duration: ms, easing: EASE, fill: "both" as const };
  const over = back ? from : to, under = back ? to : from, bar = chat && !pushed ? join(!back, ms, same ? 0 : one(".stage")!.offsetWidth) : null;
  playing = same ? [...fade(document.querySelectorAll(".ph-sky, .ph-shade"), back, 200), ...(bar?.anims || fade(document.querySelectorAll(".ph-tools, .ph-bar .foot-seg"), back, 200))] : [
    ...over.map((el) => el.animate(back ? [{ transform: `translateX(${pushed}px)` }, { transform: "translateX(100%)" }] : [{ transform: "translateX(100%)" }, { transform: "none" }], how)),
    ...under.map((el) => el.animate(back ? [{ transform: `translateX(${-22 * (1 - p)}%)`, opacity: 0.4 + 0.6 * p }, { transform: "none", opacity: 1 }] : [{ transform: "none", opacity: 1 }, { transform: "translateX(-22%)", opacity: 0.4 }], how)),
    ...(bar?.anims || []),
  ];
  const all = playing;
  void Promise.allSettled(all.map((a) => a.finished)).then(() => {
    if (playing === all) playing = []; // finish() on one that is over would bring it back, and hold it there
    if (mine === turn) rest();
    bar?.undo();
    all.forEach((a) => { a.cancel(); anew((a.effect as KeyframeEffect).target as HTMLElement); });
  });
}
/* Chrome can hold on to what an element had from its parents when its movement began: a row of buttons that was `inert`
   then stays deaf to presses afterwards. A change to its own style makes it look again. */
function anew(el: HTMLElement) { el.style.setProperty("--anew", "1"); el.style.removeProperty("--anew"); }

function SettingsTab({ open }: { open: boolean }) {
  const nav = useRef<HTMLDivElement>(null), query = settingsFind.use(), page = useStore((s) => s.settings.page);
  return <NavList nav={nav} open={open} query={query} page={resolvePage(page)}
    go={(id, target) => { phoneSettings(id); if (target) showPage(id, target); settingsFind.set(""); }} />;
}

export function Phone() {
  const on = phone.use(), here = tab.use(), list = items.use(), part = partOf(topOf(list));
  const first = useStore((s) => !!s.status.first_run || s.wizardPreview), panel = pd.use().open, strip = stripOpen.use();
  /* a line about something is over whatever has opened since the last one */
  const notes = useRef<HTMLDivElement>(null), said = sideNote.use().n + settling.use().n;
  useEffect(() => { const el = notes.current; if (el?.matches(":popover-open")) el.hidePopover(); el?.showPopover?.(); }, [on, said]);
  useBack(on && panel && !strip, closeProject);
  useGestures(on, slide);
  useLayoutEffect(() => {
    if (!on) { front = ""; every().forEach((el) => { el.classList.remove("ph-front", "ph-place"); el.style.zIndex = ""; if (el.matches(".stage")) el.inert = false; }); return; }
    /* Settings and Stats are drawn by the app a moment after they are asked for */
    const frame = requestAnimationFrame(() => arrange(here));
    return () => cancelAnimationFrame(frame);
  }, [on, part, here, list.length]);
  useEffect(() => {
    if (!on) return;
    const now = () => tint(part === "root"), off = listen(window, "themechange usertheme", now);
    now();
    return () => { off(); if (!phone.get()) tint(false); };
  }, [on, part]);
  if (!on) return null;
  return <>
    <div class="ph-root">
      <div class={"ph-tab" + (here === "chats" ? " on" : "")} inert={here !== "chats"}><List /><RenameBox /></div>
      <div class={"ph-tab" + (here === "settings" ? " on" : "")} inert={here !== "settings"}><SettingsTab open={here === "settings"} /></div>
    </div>
    <div class="ph-sky"><PhoneHead /></div>
    <Console off={part !== "root" || first} />
    <div class={"ph-notes" + (part === "root" ? " over" : "")} ref={notes} popover="manual"><SettleNotice /></div>
  </>;
}
