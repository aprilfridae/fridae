/* What the sidebar shows, worked out from the store: each project with one state mark, No project when such chats
   exist, and New project (at the top; Overview is in the bottom switch, Foot.tsx). The project in front shows its chats under it, and under a chat the experts it started,
   each a chat of its own. Every row is plain values, so a row whose values did not change is not drawn again. */
import type { Chat, Member, State } from "../store";
import { needsCount, needsStrong } from "../review/model";
import { ago } from "../util";
import { SW, bornAt, memberOf, splitExpert, swTip, thingOf } from "./team";
import { TROUBLE_SHORT, bare, isHome, machineOf, troubleOf } from "../remote/route";
import { movingTo } from "../remote/move";
import { XP_IDLE, boxShut, earlierOpen, noteWhen, pageStart, projOpen, shrink, xpOld, xpOpen, xpTab, xpWhen } from "./fold";
import { boxOrder, ordered } from "./order";
import { projectBadge, shortAgo, type ProjectBadge } from "./badge";
import { ALL_PROJECTS } from "./scope";
import { groupProjects, resolveActiveScope } from "./ProjectBar";

/* The sidebar's boxes, in their order: where each project's computer says it belongs (`box`, app-rs projects.rs),
   else, from a computer on an older version, by its kind */
export const BOXES: [string, string][] = [["game", "Games"], ["program", "Programs"], ["website", "Websites"]];
export const boxOfProject = (x: { box?: string; kind?: string; type?: string }) => (BOXES.some((b) => b[0] === x.box) ? x.box! : (x.kind || x.type) === "game" ? "game" : "program");
/* a project's key for its folding and its place: its name, as projects of the same name are one row */
export const nameKey = (x: { name?: string; path: string }) => (x.name || "").trim().toLowerCase() || x.path;

/* the part of the store the sidebar reads */
export type Slice = Pick<State, "nav" | "chats" | "projects" | "review" | "reviewDone" | "saved" | "teams" | "ais" | "machines" | "directorChatIds" | "agentChatIds" | "here"> & { defaultAi: string; scope?: string; query?: string };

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

/* an expert, from wherever it is known: its Lead's live helpers, saved helpers, or active swarm members */
type Expert = { id: string; name?: string; expert?: string; runsOn?: string; at?: number; ai?: string; member?: Member; pane?: Chat; when: number };
/* The live or still-stored experts a chat started, newest first. */
export function expertsOf(s: Slice, p: Chat): Expert[] {
  const all = new Map<string, any>();
  const put = (id: string, more: any) => { const x = all.get(id) || { id }; for (const k in more) if (more[k] !== undefined && more[k] !== null && more[k] !== "") x[k] = more[k]; all.set(id, x); };
  const liveIds = new Set<string>();
  const openMap = new Map<string, Chat>(s.chats.map((h) => [h.id, h]));
  const savedMap = new Map<string, any>((s.saved.chats || []).map((c: any) => [c.id, c]));
  for (const h of s.chats) if (h.parent === p.id) liveIds.add(h.id);
  for (const c of s.saved.chats || []) if (c.parent === p.id) liveIds.add(c.id);
  const team = s.teams[p.id];
  if (team && team.run) {
    for (const m of team.members || []) {
      if (!m || !m.id) continue;
      if (openMap.has(m.id) || savedMap.has(m.id) || !["merged", "stopped"].includes(m.status || "")) {
        liveIds.add(m.id);
        put(m.id, { name: m.name, expert: m.role, member: m });
      }
    }
  }
  for (const x of p.xps) if (liveIds.has(x.id)) put(x.id, { name: x.name, expert: x.expert, runsOn: x.runsOn, at: x.at });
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
export type ThreadCardRow = {
  t: "card"; key: string; id: string; name: string;
  projectPath: string; projectName: string; badge: ProjectBadge; hostName: string; age: string;
  on: boolean; live: boolean; saved: boolean; count: number; open: boolean; active: boolean;
  tip: string; ai: string; pinned: boolean; asking: boolean; updated: number;
};
export type Row =
  | ThreadCardRow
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

export function rowsOf(s: Slice, _now: number): Row[] {
  const { nav, chats, projects } = s, view = nav.view, rows: Row[] = [];
  noteWhen(chats, s.saved.chats || []);
  const aiName = (id?: string) => { const a = s.ais.find((x) => x[0] === id); return a ? a[1] : id === "chatgpt" ? "ChatGPT" : id === "opencode" ? "OpenCode" : id === "gemini" ? "Gemini" : id === "cursor" ? "Cursor" : "Claude"; };
  const chatAi = (p: Chat) => p.ai || s.defaultAi;
  const front = view === "chat" ? nav.chat : null;
  const machine = (id?: string) => s.machines.find((m) => m.id === id);
  const localHostName = (s.here || "").trim() || "This Mac";
  const hostFor = (id: string) => {
    const mid = machineOf(id);
    if (!mid) return localHostName;
    const m = machine(mid);
    const t = troubleOf(mid);
    return (m?.name || mid) + (t ? " · " + (TROUBLE_SHORT[t] || t) : "");
  };

  /* One expert's row: who and what for, then its state and its AI. */
  const expert = (x: Expert, lead: Chat | null, tab: string): ExpertRow => {
    const key = "x:" + x.id, h = x.pane, [who, job] = splitExpert(x.name, x.expert), on = x.id === nav.chat && view === "chat";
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

  const groups = groupProjects(projects, s.machines);
  const activeScope = resolveActiveScope(s.scope || "", groups, nav.proj);
  const normPath = (p: string) => p.replace(/[\\/]+$/, "");
  const pathMeta = new Map<string, { key: string; name: string; badge: ProjectBadge }>();
  for (const g of groups) {
    for (const p of g.paths) {
      const meta = { key: g.key, name: g.name, badge: g.badge };
      pathMeta.set(p, meta);
      pathMeta.set(normPath(p), meta);
    }
  }
  const metaFor = (projPath: string) => {
    if (!projPath || isHome(projPath)) return { key: "__loose__", name: "No project", badge: projectBadge("") };
    const hit = pathMeta.get(projPath) || pathMeta.get(normPath(projPath));
    if (hit) return hit;
    const pr = projects.find((x) => x.path === projPath || normPath(x.path) === normPath(projPath));
    const rawName = pr?.name || bare(projPath).split(/[\\/]/).filter(Boolean).pop() || "Project";
    return { key: rawName.trim().toLowerCase() || projPath, name: rawName, badge: projectBadge(rawName, pr?.icon, pr?.icon_color) };
  };

  const pins = new Set<string>((s.saved as any).pinned || []);
  const savedById = new Map<string, any>();
  const savedByBare = new Map<string, any>();
  for (const c of (s.saved.chats || []) as any[]) {
    if (!c || !c.id) continue;
    savedById.set(c.id, c);
    const rawId = bare(c.id);
    const prev = savedByBare.get(rawId);
    if (!prev || (c.updated || 0) > (prev.updated || 0)) savedByBare.set(rawId, c);
  }

  type CardItem = {
    id: string; name: string; projPath: string; groupKey: string; projName: string; badge: ProjectBadge;
    hostName: string; ts: number; saved: boolean; pane?: Chat; savedObj?: any; ai: string;
  };
  const byBare = new Map<string, CardItem>();
  const openRank = (x: CardItem): [number, number, number, number] => [
    x.id === front ? 1 : 0,
    x.pane?.busy ? 1 : 0,
    movingTo(x.id) === null ? 1 : 0,
    x.ts,
  ];
  const beatsOpen = (cand: CardItem, prev: CardItem) => {
    const a = openRank(cand), b = openRank(prev);
    for (let i = 0; i < a.length; i++) {
      if (a[i] !== b[i]) return a[i] > b[i];
    }
    return false;
  };

  for (const p of chats) {
    if (!isChat(p, s.directorChatIds, s.agentChatIds)) continue;
    if (!(p.started || p.busy || p.id === front || (!p.own && p.want))) continue;
    const meta = metaFor(p.project || "");
    const rawId = bare(p.id);
    const savedMeta = savedById.get(p.id) || savedByBare.get(rawId);
    const bornSec = bornAt(rawId) / 1000;
    const ts = Math.max(savedMeta?.updated || 0, bornSec);
    const cand: CardItem = {
      id: p.id,
      name: p.name || "New chat",
      projPath: p.project || "",
      groupKey: meta.key,
      projName: meta.name,
      badge: meta.badge,
      hostName: hostFor(p.id),
      ts,
      saved: false,
      pane: p,
      ai: chatAi(p),
    };
    const prev = byBare.get(rawId);
    if (!prev || beatsOpen(cand, prev)) byBare.set(rawId, cand);
  }

  for (const c of (s.saved.chats || []) as any[]) {
    if (!c || !c.id || c.parent || isSavedAgentOwned(c, s.directorChatIds, s.agentChatIds)) continue;
    const meta = metaFor(c.project || "");
    const rawId = bare(c.id);
    const cand: CardItem = {
      id: c.id,
      name: c.name || "Untitled",
      projPath: c.project || "",
      groupKey: meta.key,
      projName: meta.name,
      badge: meta.badge,
      hostName: hostFor(c.id),
      ts: c.updated || bornAt(rawId) / 1000,
      saved: true,
      savedObj: c,
      ai: c.ai || s.defaultAi,
    };
    const prev = byBare.get(rawId);
    if (prev && (!prev.saved || prev.ts >= cand.ts)) continue;
    byBare.set(rawId, cand);
  }
  const items = [...byBare.values()];

  const q = (s.query || "").trim().toLowerCase();
  const visible = items.filter((item) => {
    if (activeScope !== ALL_PROJECTS && item.groupKey !== activeScope) return false;
    if (q) {
      const hay = `${item.name}\0${item.projName}\0${item.hostName}`.toLowerCase();
      if (!hay.includes(q)) return false;
    }
    return true;
  });

  visible.sort((a, b) => (+pins.has(b.id) - +pins.has(a.id)) || (b.ts - a.ts));

  for (const item of visible) {
    const p = item.pane;
    const xs = p ? expertsOf(s, p) : [];
    const active = xs.some((x) => xpRecent(x, front));
    const open = xs.length > 0 && !!p && xpOpen(p.id, active);
    const at = xs.filter((x) => x.pane && x.pane.busy).length;
    const on = item.id === front;
    const live = !!p && (p.busy || at > 0);
    const asking = !!p?.asking && !on;
    const age = shortAgo(item.ts);
    const state = p ? (p.busy ? p.now || "Working" : p.last) : "Saved";
    const xsMany = xs.length === 1 ? "expert" : xs.length + " experts";
    const tip = [
      item.projName,
      item.name,
      asking ? "a question waits for your answer" : "",
      pins.has(item.id) ? "pinned to the top" : "",
      aiName(item.ai),
      state,
      xs.length ? (xs.length === 1 ? "1 expert" : xsMany) + (at ? ", " + at + " working" : "") : "",
      item.hostName,
    ].filter(Boolean).join(" · ");

    rows.push({
      t: "card",
      key: "c:" + item.id,
      id: item.id,
      name: item.name,
      projectPath: item.projPath,
      projectName: item.projName,
      badge: item.badge,
      hostName: item.hostName,
      age,
      on,
      live,
      saved: item.saved,
      count: xs.length,
      open,
      active,
      tip,
      ai: item.ai,
      pinned: pins.has(item.id),
      asking,
      updated: item.ts,
    });

    if (p && xs.length > 0 && (open || shrink.has("k:" + p.id))) {
      const kids = "k:" + p.id;
      const recent = xs.filter((x) => xpRecent(x, nav.chat)), old = xs.filter((x) => !xpRecent(x, nav.chat)), olds = "o:" + p.id;
      const showOld = recent.length > 0 && old.length > 0 && xpOld.has(p.id);
      const flat = recent.length === 0 ? old : recent.concat(showOld ? old : []);
      const shown = flat.map((x) => "x:" + x.id), kept = xpTab.get(p.id) || "";
      const tab = shown.includes(kept) ? kept : shown.includes("x:" + nav.chat) ? "x:" + nav.chat : shown[0];
      const inside: Row[] = (recent.length ? recent : old).map((x) => expert(x, p, tab));
      if (recent.length > 0 && old.length > 0) {
        inside.push({
          t: "more", key: "m:" + p.id, id: p.id, open: showOld, text: old.length + " earlier",
          tip: (old.length === 1 ? "One finished expert" : old.length + " finished experts") + ". Press to " + (showOld ? "hide" : "show") + (old.length === 1 ? " it." : " them."),
        });
        if (showOld || shrink.has(olds)) {
          inside.push({ t: "box", key: olds, id: p.id, domId: "old-" + p.id, cls: "s-kids", label: "Earlier experts of " + p.name, inert: !showOld, rows: old.map((x) => expert(x, p, tab)) });
        }
      }
      rows.push({ t: "box", key: kids, id: p.id, domId: "kids-" + p.id, cls: "s-kids tree", label: "Experts of " + p.name, inert: !open, rows: inside });
    }
  }

  return rows;
}
