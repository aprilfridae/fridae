/* What the sidebar shows, worked out from the store: each project with one state mark, No project when such chats
   exist, and New project (at the top; Overview is in the bottom switch, Foot.tsx). The project in front shows its chats under it, and under a chat the experts it started,
   each a chat of its own. Every row is plain values, so a row whose values did not change is not drawn again. */
import type { Chat, Member, State } from "../store";
import { needsCount, needsStrong } from "../review/model";
import { ago } from "../util";
import { SW, bornAt, memberOf, splitExpert, swTip, thingOf } from "./team";
import { TROUBLE_SHORT, bare, machineOf, troubleOf } from "../remote/route";
import { XP_IDLE, boxShut, earlierOpen, noteWhen, pageStart, projOpen, shrink, xpOld, xpOpen, xpTab, xpWhen } from "./fold";
import { boxOrder, ordered } from "./order";

/* The sidebar's boxes, in their order: where each project's computer says it belongs (`box`, app-rs projects.rs),
   else, from a computer on an older version, by its kind */
export const BOXES: [string, string][] = [["game", "Games"], ["program", "Programs"], ["website", "Websites"]];
export const boxOfProject = (x: { box?: string; kind?: string; type?: string }) => (BOXES.some((b) => b[0] === x.box) ? x.box! : (x.kind || x.type) === "game" ? "game" : "program");
/* a project's key for its folding and its place: its name, as projects of the same name are one row */
export const nameKey = (x: { name?: string; path: string }) => (x.name || "").trim().toLowerCase() || x.path;

/* the part of the store the sidebar reads */
export type Slice = Pick<State, "nav" | "chats" | "projects" | "review" | "reviewDone" | "saved" | "teams" | "ais" | "machines" | "directorChatIds" | "agentChatIds"> & { defaultAi: string };

/* the page in front is a project's tab, or one of the pages of no one project: Overview and New project */
export const isPage = (v: string) => v === "newproj" || v === "all";
/* the user's own chats (not experts, helpers, standing Director chats, or server-agent spawned chats) */
export const isChat = (p: Chat, directorIds?: string[], agentIds?: string[]) =>
  !p.helper &&
  !p.persistent &&
  !p.agentOwner &&
  !(directorIds && directorIds.includes(p.id)) &&
  !(agentIds && agentIds.includes(p.id)) &&
  (p.name || "").trim().toLowerCase() !== "director";
const isSavedAgentOwned = (c: any, directorIds: string[], agentIds?: string[]) =>
  !!c.persistent ||
  !!c.agent_owner ||
  directorIds.includes(c.id) ||
  !!(agentIds && agentIds.includes(c.id)) ||
  (c.name || "").trim().toLowerCase() === "director";

/* one mark per project: how much waits for the user, and whether anything works on it */
export function projState(s: Pick<State, "review" | "reviewDone" | "chats">, path: string) {
  const r = s.review[path];
  return { n: needsCount(r, s.reviewDone), strong: needsStrong(r, s.reviewDone), working: s.chats.some((p) => p.busy && p.project === path) };
}
/* the chats listed for a project: started ones, plus the one in front */
export function projectChats(s: Pick<State, "chats" | "nav" | "directorChatIds" | "agentChatIds">, key: string) {
  return s.chats.filter(
    (p) => isChat(p, s.directorChatIds, s.agentChatIds) && p.project === key && (p.started || p.busy || p.id === s.nav.chat || (!!key && !p.started))
  );
}

/* an expert, from wherever it is known: its Lead's team, the Lead's conversation, the saved chats, the open ones */
type Expert = { id: string; name?: string; expert?: string; runsOn?: string; at?: number; ai?: string; member?: Member; pane?: Chat; when: number };
/* The experts a chat started, newest first. */
export function expertsOf(s: Slice, p: Chat): Expert[] {
  const all = new Map<string, any>();
  const put = (id: string, more: any) => { const x = all.get(id) || { id }; for (const k in more) if (more[k] !== undefined && more[k] !== null && more[k] !== "") x[k] = more[k]; all.set(id, x); };
  /* the members of its team's run, if it leads one: first, so what the chat itself knows of each wins */
  const team = s.teams[p.id];
  if (team && team.run) for (const m of team.members || []) if (m && m.id) put(m.id, { name: m.name, expert: m.role, member: m });
  for (const x of p.xps) put(x.id, { name: x.name, expert: x.expert, runsOn: x.runsOn, at: x.at });
  for (const c of s.saved.chats || []) if (c.parent === p.id) put(c.id, { name: c.name, expert: c.expert, ai: c.ai });
  for (const h of s.chats) if (h.parent === p.id) put(h.id, { name: h.name, expert: h.expert, runsOn: h.runsOn, pane: h });
  /* an open expert nothing is known of was open when the page loaded: it counts from then; one put back from a
     saved chat that the list of saved chats never named counts as old */
  for (const x of all.values()) x.when = xpWhen.get(x.id) || (x.pane && !x.pane.replay ? pageStart : 0);
  return [...all.values()].sort((a, b) => (bornAt(b.id) - bornAt(a.id)) || ((b.at || 0) - (a.at || 0)));
}
/* at work now, the chat in front, or a member of a team's run that is going */
const xpRecent = (x: Expert, front: string | null) => !!(x.pane && x.pane.busy) || !!x.member || x.id === front;
/* an expert's state in a few words, and the class of its dot */
export function xpState(h: Chat): [string, string] {
  const words = h.busy ? "working · " + (h.now || "starting") : h.last === "Stopped" ? "stopped" : h.last === "Needs attention" ? "stopped with an error" : h.last === "Needs you" ? "waiting for an answer" : h.started ? "finished" : "starting";
  return [words, h.busy ? " live" : h.started && h.last !== "Stopped" && h.last !== "Needs attention" ? " ok" : ""];
}

export type ExpertRow = { t: "expert"; key: string; id: string; of: string; cls: string; dot: string; ai: string; who: string; job: string; small: string; turnTip: string; tip: string; on: boolean; tab: number };
export type MoreRow = { t: "more"; key: string; id: string; text: string; open: boolean; tip: string };
export type BoxRow = { t: "box"; key: string; id: string; domId: string; cls: string; label: string; inert: boolean; rows: Row[] };
export type SecRow = { t: "sec"; key: string; label: string; action: "new-loose" | "new-proj"; tip: string; divider?: boolean; active?: boolean };
export type EarlierToggleRow = { t: "earlier-toggle"; key: string; scope: string; count: number; open: boolean };
export type PastChatRow = { t: "past"; key: string; id: string; name: string; ai: string; updated: number; where: string };
export type Row =
  /* `where`: the paired computer it is on ("" here), with "offline" while it cannot be reached (`off`) */
  /* `open`: its chats show under it; `fold`: its key for folding and its place (`nameKey`); `box`: its box */
  | { t: "proj"; key: string; path: string; name: string; game: boolean; cls: string; n: number; strong: boolean; working: boolean; ais: string; where: string; off: boolean; open: boolean; fold: string; box: string; front: boolean; xp: boolean }
  /* a box's heading: Games, Programs or Websites, with how many projects are in it */
  | { t: "cat"; key: string; box: string; label: string; shut: boolean; n: number }
  /* `where`: in a project on more than one computer, the other computer a chat runs on ("" on this one) */
  /* `pinned`: kept at the top of its project's chats (Pin to top in its menu) */
  | { t: "chat"; key: string; id: string; name: string; on: boolean; live: boolean; count: number; open: boolean; active: boolean; tip: string; ai: string; where: string; pinned: boolean; asking: boolean }
  /* a project with its chats (the one in front), in a box of its own */
  | { t: "pbox"; key: string; path: string; on: boolean; off: boolean; rows: Row[]; box?: string; fold?: string }
  | SecRow | EarlierToggleRow | PastChatRow
  | ExpertRow | MoreRow | BoxRow;

export function rowsOf(s: Slice, now: number): Row[] {
  const { nav, chats, projects } = s, view = nav.view, top: Row[] = [];
  let rows = top;
  noteWhen(chats, s.saved.chats || []);
  const byId = new Map(chats.map((p) => [p.id, p]));
  const aiName = (id?: string) => { const a = s.ais.find((x) => x[0] === id); return a ? a[1] : id === "chatgpt" ? "ChatGPT" : "Claude"; };
  const chatAi = (p: Chat) => p.ai || s.defaultAi;
  /* A project of the same name on more than one of the user's computers is one project here, its chats together, each
     saying which computer it runs on: switching the computer a chat runs on changes nothing else (ui/src/remote/
     move.ts). `keys`: the project's path on each computer, this computer's first. */
  const inFront = (keys: string[]) => keys.includes(nav.proj || "\u0000") && !isPage(view);
  /* with one of its chats in front the project's row only brightens: the chat's row carries the mark */
  const marked = (keys: string[]) => (inFront(keys) ? (view === "chat" && !!nav.chat && byId.has(nav.chat) ? " on in" : " on") : "");
  const front = view === "chat" ? nav.chat : null;
  /* an expert is in front (not one of the user's own chats) */
  const xpFront = !!front && !!byId.get(front)?.helper;

  /* One expert's row: who and what for, then its state and its AI. */
  const expert = (x: Expert, lead: Chat | null, tab: string): ExpertRow => {
    const key = "x:" + x.id, h = x.pane, [who, job] = splitExpert(x.name, x.expert), on = x.id === nav.chat && view === "chat";
    /* a member of a team's run says its state in the run (parked, being checked, merged...); while it works, what it
       is doing, as any expert does */
    const m = x.member || memberOf(s.teams, x.id), sw = m && SW[m.status || ""], doing = !!(h && h.busy && (!m || m.status === "working"));
    const state: [string, string] = sw && !doing ? [sw.word, sw.dot] : h ? xpState(h) : [x.when ? ago(x.when / 1000) : "closed", ""];
    const aiId = (m && m.ai) || (h ? chatAi(h) : x.ai || (lead ? chatAi(lead) : s.defaultAi));
    const ai = x.runsOn || (m && m.ai ? aiName(m.ai) + (m.model ? " · " + m.model : "") : aiName(aiId));
    const turn = !!(m && m.studio_turn), thing = thingOf(projects, lead ? lead.project : nav.proj);
    return {
      t: "expert", key, id: x.id, of: lead ? lead.id : "", on, dot: state[1], ai: aiId,
      cls: (on ? " on" : "") + (doing ? " busy" : "") + (turn ? " st-turn" : ""), who, job,
      small: state[0] + " · " + ai,
      turnTip: turn ? "It has the Studio turn: the only one changing the live place right now. The others carry on with their own copies." : "",
      tip: [[who, job, state[0], ai].filter(Boolean).join(" · ") + ".", sw ? swTip(m!.status, thing, m!.role) : "", turn ? "It has the Studio turn." : "", lead ? "" : "The chat that started it is closed."].filter(Boolean).join(" "),
      tab: !lead || tab === key ? 0 : -1,
    };
  };
  const machine = (id?: string) => s.machines.find((m) => m.id === id);
  /* the chats of the project in front, each with its experts under it: of each computer's copy of it, newest first,
     so a new chat sits at the top as in T3 Code's sidebar (by when it was started, so a chat keeps its place while it
     works or when it runs on another computer) */
  /* the chats pinned to the top: first, newest first among themselves too (GET /api/history's `pinned`) */
  const pins = new Set<string>((s.saved as any).pinned || []);
  const chatsOf = (keys: string[], earlierScope?: string) => {
    const mine = keys.flatMap((k) => projectChats(s, k)), many = keys.length > 1;
    mine.sort((a, b) => (+pins.has(b.id) - +pins.has(a.id)) || bornAt(bare(b.id)) - bornAt(bare(a.id)));
    for (const p of mine) {
      const xs = expertsOf(s, p), active = xs.some((x) => xpRecent(x, front)), open = xs.length > 0 && xpOpen(p.id, active), at = xs.filter((x) => x.pane && x.pane.busy).length, on = p.id === front;
      const state = p.busy ? p.now || "Working" : p.last, kids = "k:" + p.id, xsMany = xs.length === 1 ? "expert" : xs.length + " experts";
      const runsOn = machineOf(p.id), where = many && runsOn ? (machine(runsOn) || { name: "" }).name : "";
      rows.push({ t: "chat", key: "c:" + p.id, id: p.id, name: p.name, on, live: p.busy || at > 0, count: xs.length, open, active, ai: chatAi(p), where, pinned: pins.has(p.id),
        /* an AI's question waits for the user there (ask_user): a dot, on chats other than the one in front */
        asking: !!p.asking && !on,
        tip: [p.name, p.asking ? "a question waits for your answer" : "", pins.has(p.id) ? "pinned to the top" : "", aiName(chatAi(p)), state, xs.length ? (xs.length === 1 ? "1 expert" : xsMany) + (at ? ", " + at + " working" : "") : "", where ? "runs on " + where : ""].filter(Boolean).join(" · ") });
      if (!open && !shrink.has(kids)) continue;
      /* those at work now, then finished experts directly when none are active or behind a single toggle when some are */
      const recent = xs.filter((x) => xpRecent(x, nav.chat)), old = xs.filter((x) => !xpRecent(x, nav.chat)), olds = "o:" + p.id;
      const showOld = recent.length > 0 && old.length > 0 && xpOld.has(p.id);
      const flat = recent.length === 0 ? old : recent.concat(showOld ? old : []);
      const shown = flat.map((x) => "x:" + x.id), kept = xpTab.get(p.id) || "";
      const tab = shown.includes(kept) ? kept : shown.includes("x:" + nav.chat) ? "x:" + nav.chat : shown[0];
      const inside: Row[] = (recent.length ? recent : old).map((x) => expert(x, p, tab));
      if (recent.length > 0 && old.length > 0) {
        inside.push({ t: "more", key: "m:" + p.id, id: p.id, open: showOld, text: old.length + " earlier",
          tip: (old.length === 1 ? "One finished expert" : old.length + " finished experts") + ". Press to " + (showOld ? "hide" : "show") + (old.length === 1 ? " it." : " them.") });
        if (showOld || shrink.has(olds)) inside.push({ t: "box", key: olds, id: p.id, domId: "old-" + p.id, cls: "s-kids", label: "Earlier experts of " + p.name, inert: !showOld, rows: old.map((x) => expert(x, p, tab)) });
      }
      rows.push({ t: "box", key: kids, id: p.id, domId: "kids-" + p.id, cls: "s-kids tree", label: "Experts of " + p.name, inert: !open, rows: inside });
    }
    /* an expert that is open while the chat that started it is closed */
    for (const h of chats) if (h.helper && !byId.has(h.parent) && keys.includes(h.project)) rows.push(expert({ id: h.id, name: h.name, expert: h.expert, runsOn: h.runsOn, pane: h, when: 0 }, null, ""));
    /* inline collapsible Earlier section for saved closed chats in this project */
    if (earlierScope) {
      const keySet = new Set(keys);
      const past = (s.saved.chats || [])
        .filter((c: any) => !c.parent && !isSavedAgentOwned(c, s.directorChatIds, s.agentChatIds) && keySet.has(c.project || "") && !byId.has(c.id))
        .slice(0, 30);
      if (past.length) {
        const isOpen = earlierOpen(earlierScope);
        rows.push({ t: "earlier-toggle", key: "et:" + earlierScope, scope: earlierScope, count: past.length, open: isOpen });
        if (isOpen) {
          for (const c of past) {
            const runsOn = machineOf(c.id), where = many && runsOn ? (machine(runsOn) || { name: "" }).name : "";
            rows.push({ t: "past", key: "past:" + c.id, id: c.id, name: c.name || "Untitled", ai: c.ai || s.defaultAi, updated: c.updated || 0, where });
          }
        }
      }
    }
  };

  /* 1. Chats section directly below pinned Director: loose (unattached) chats + inline collapsible Earlier */
  const homeKeys = ["", ...s.machines.map((m) => m.id + "~")];
  const openLoose = homeKeys.flatMap((k) =>
    chats.filter((p) => isChat(p, s.directorChatIds, s.agentChatIds) && p.project === k && !p.own && !p.want && (p.started || p.busy || p.id === front))
  );
  openLoose.sort((a, b) => (+pins.has(b.id) - +pins.has(a.id)) || bornAt(bare(b.id)) - bornAt(bare(a.id)));
  const homeKeySet = new Set(homeKeys);
  const earlierLoose = (s.saved.chats || [])
    .filter((c: any) => !c.parent && !isSavedAgentOwned(c, s.directorChatIds, s.agentChatIds) && homeKeySet.has(c.project || "") && !byId.has(c.id))
    .slice(0, 30);

  top.push({ t: "sec", key: "sec:chats", label: "Chats", action: "new-loose", tip: "Start a new chat" });
  rows = top;
  if (openLoose.length) {
    for (const p of openLoose) {
      const xs = expertsOf(s, p), active = xs.some((x) => xpRecent(x, front)), open = xs.length > 0 && xpOpen(p.id, active), at = xs.filter((x) => x.pane && x.pane.busy).length, on = p.id === front;
      const state = p.busy ? p.now || "Working" : p.last, kids = "k:" + p.id, xsMany = xs.length === 1 ? "expert" : xs.length + " experts";
      const runsOn = machineOf(p.id), where = runsOn ? (machine(runsOn) || { name: "" }).name : "";
      rows.push({ t: "chat", key: "c:" + p.id, id: p.id, name: p.name, on, live: p.busy || at > 0, count: xs.length, open, active, ai: chatAi(p), where, pinned: pins.has(p.id),
        asking: !!p.asking && !on,
        tip: [p.name, p.asking ? "a question waits for your answer" : "", pins.has(p.id) ? "pinned to the top" : "", aiName(chatAi(p)), state, xs.length ? (xs.length === 1 ? "1 expert" : xsMany) + (at ? ", " + at + " working" : "") : "", where ? "runs on " + where : ""].filter(Boolean).join(" · ") });
      if (open || shrink.has(kids)) {
        const recent = xs.filter((x) => xpRecent(x, nav.chat)), old = xs.filter((x) => !xpRecent(x, nav.chat)), olds = "o:" + p.id;
        const showOld = recent.length > 0 && old.length > 0 && xpOld.has(p.id);
        const flat = recent.length === 0 ? old : recent.concat(showOld ? old : []);
        const shown = flat.map((x) => "x:" + x.id), kept = xpTab.get(p.id) || "";
        const tab = shown.includes(kept) ? kept : shown.includes("x:" + nav.chat) ? "x:" + nav.chat : shown[0];
        const inside: Row[] = (recent.length ? recent : old).map((x) => expert(x, p, tab));
        if (recent.length > 0 && old.length > 0) {
          inside.push({ t: "more", key: "m:" + p.id, id: p.id, open: showOld, text: old.length + " earlier",
            tip: (old.length === 1 ? "One finished expert" : old.length + " finished experts") + ". Press to " + (showOld ? "hide" : "show") + (old.length === 1 ? " it." : " them.") });
          if (showOld || shrink.has(olds)) inside.push({ t: "box", key: olds, id: p.id, domId: "old-" + p.id, cls: "s-kids", label: "Earlier experts of " + p.name, inert: !showOld, rows: old.map((x) => expert(x, p, tab)) });
        }
        rows.push({ t: "box", key: kids, id: p.id, domId: "kids-" + p.id, cls: "s-kids tree", label: "Experts of " + p.name, inert: !open, rows: inside });
      }
    }
  }
  if (earlierLoose.length) {
    const isOpen = earlierOpen("loose");
    top.push({ t: "earlier-toggle", key: "et:loose", scope: "loose", count: earlierLoose.length, open: isOpen });
    if (isOpen) {
      for (const c of earlierLoose) {
        const runsOn = machineOf(c.id), where = runsOn ? (machine(runsOn) || { name: "" }).name : "";
        top.push({ t: "past", key: "past:" + c.id, id: c.id, name: c.name || "Untitled", ai: c.ai || s.defaultAi, updated: c.updated || 0, where });
      }
    }
  }

  /* 2. Hairline divider + Projects section */
  top.push({ t: "sec", key: "sec:projects", label: "Projects", action: "new-proj", tip: "New project", divider: true, active: view === "newproj" });
  /* the AIs a project's open chats run on, in the order first used ("claude gemini") */
  const aisOf = (keys: string[]) => [...new Set(keys.flatMap((k) => projectChats(s, k)).filter((p) => p.started || p.busy).map(chatAi))].join(" ");
  /* a project's box: its row, then its chats while it is open (several may be); folded, none of them, the chat in
     front too (folding the project you are in folds it away; the project's row stays marked as the one in front) */
  const boxed = (keys: string[], head: Row, off: boolean, open = inFront(keys), extra: { box?: string; fold?: string } = {}) => {
    const inner: Row[] = [head]; rows = inner;
    const fold = extra.fold;
    const earlierScope = fold !== undefined ? "p:" + fold : undefined;
    /* A project's chats fold away in a window (.p-seg), which eases open and shut (ease.ts, foldProj); while it eases
       shut it is kept, inert. */
    if (fold !== undefined && (open || shrink.has("p:" + fold))) {
      const all: Row[] = []; rows = all; chatsOf(keys, earlierScope);
      if (all.length) inner.push({ t: "box", key: "ps:" + all[0].key, id: fold, domId: "", cls: "p-seg", label: "Chats", inert: !open, rows: all });
    }
    else if (open) chatsOf(keys, earlierScope);
    rows = top;
    top.push({ t: "pbox", key: "pb:" + keys[0], path: keys[0], on: inFront(keys), off, rows: inner, ...extra });
  };
  /* a project or chat only on another of the user's computers says which, and "offline" while it cannot be reached */
  const where = (id?: string) => { const m = machine(id), t = id ? troubleOf(id) : ""; return m ? m.name + (t ? " · " + TROUBLE_SHORT[t] : "") : ""; };
  const off = (id?: string) => !!id && !!troubleOf(id);
  /* each project once, by name: this computer's copy first, then each paired computer's in the list's order */
  const byName = new Map<string, typeof projects>();
  for (const x of projects) { const n = nameKey(x), g = byName.get(n); if (g) g.push(x); else byName.set(n, [x]); }
  /* Each project, under the heading of its box (Games, Programs, Websites: as this computer's copy, else the first,
     says), in the order the user dragged them (order.ts). A box with no projects has no heading; a folded box still
     lists the project in front. */
  const inBox = new Map<string, string[]>();
  for (const [n, g] of byName) { const b = boxOfProject(g.find((x) => !x.machine) || g[0]), l = inBox.get(b); if (l) l.push(n); else inBox.set(b, [n]); }
  for (const [b, label] of boxOrder(BOXES)) {
    const names = inBox.get(b); if (!names) continue;
    const shut = boxShut(b);
    top.push({ t: "cat", key: "cat:" + b, box: b, label, shut, n: names.length });
    for (const n of ordered(b, names)) {
      const g = byName.get(n)!, here = g.filter((x) => !x.machine), list = here.concat(g.filter((x) => !!x.machine)), x = list[0], keys = list.map((y) => y.path);
      if (shut && !inFront(keys)) continue;
      const st = keys.map((k) => projState(s, k)), elsewhere = here.length ? [] : list;
      const state = { n: st.reduce((a, b2) => a + b2.n, 0), strong: st.some((y) => y.strong), working: st.some((y) => y.working) };
      /* only on other computers: their names; also here: nothing (it is here) */
      const whereTo = elsewhere.map((y) => where(y.machine)).filter(Boolean).join(" · "), allOff = elsewhere.length > 0 && elsewhere.every((y) => off(y.machine));
      const open = projOpen(n, inFront(keys));
      boxed(keys, { t: "proj", key: "p:" + x.path, path: x.path, name: x.name, game: (x.kind || x.type) === "game", cls: marked(keys), ...state, ais: aisOf(keys), where: whereTo, off: allOff, open, fold: n, box: b, front: inFront(keys), xp: inFront(keys) && xpFront }, allOff, open, { box: b, fold: n });
    }
  }
  return top;
}
