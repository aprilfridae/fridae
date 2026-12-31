import { heading, kindOf, type Kind } from "../manager/servers";
import type { Chat, Member, State } from "../store";
import { needsCount, needsStrong } from "../review/model";
import { ago, noSlash } from "../util";
import { SW, bornAt, memberOf, splitExpert, swTip, thingOf } from "./team";
import { TROUBLE_SHORT, bare, isHome, machineOf, troubleOf } from "../remote/route";
import { movingTo } from "../remote/move";
import { noteWhen, pageStart, shrink, xpOld, xpOpen, xpTab, xpWhen } from "./fold";
import { projectBadge, shortAgo, type ProjectBadge } from "./badge";
import { ALL_PROJECTS } from "./scope";
import { groupProjects, projectBadgeFor, resolveActiveScope } from "./ProjectBar";
import type { Mood } from "../ui/BotFace";
import { byBot, countJobs, dueLine, lineOf, dueOf, moodOf, type Due, type Manager } from "../manager/model";
import { SECTIONS, SETTLED_FIRST, orgOf, secOpen, settledAll, settling, snoozedNow, wakeLabel, type SecId } from "./org";

export const BOXES: [string, string][] = [["game", "Games"], ["program", "Programs"], ["website", "Websites"]];
export const boxOfProject = (x: { box?: string; kind?: string; type?: string }) =>
  BOXES.some((b) => b[0] === x.box) ? x.box! : (x.kind || x.type) === "game" ? "game" : "program";
export const nameKey = (x: { name?: string; path: string }) => (x.name || "").trim().toLowerCase() || x.path;

export type Slice = Pick<State, "nav" | "chats" | "projects" | "review" | "reviewDone" | "saved" | "teams" | "ais" | "machines" | "here"> & {
  defaultAi: string;
  scope?: string;
  query?: string;
  /** chats with an unsent message (chat/draftMarks.ts) */ drafts?: ReadonlySet<string>;
  /** the projects' managers, by project (manager/model.ts) */ managers?: Record<string, Manager>; /** what they have running by the clock */ due?: Record<string, Due[]>;
  /** the chats of the user's bots themselves (settings/bots.ts) */ homes?: ReadonlySet<string>; /** which of the two the project on show gets another one of; "" when there may be none */ bots?: Kind | "";
  /** the Bots' own rows and nothing else, for the Bots page */ only?: "bots";
};

export const isChat = (p: Chat) => !p.helper && !p.persistent && !p.agentOwner;

export function projState(s: Pick<State, "review" | "reviewDone" | "chats">, path: string) {
  const r = s.review[path];
  return {
    n: needsCount(r, s.reviewDone),
    strong: needsStrong(r, s.reviewDone),
    working: s.chats.some((p) => p.busy && p.project === path),
  };
}

type Expert = { id: string; name?: string; expert?: string; runsOn?: string; at?: number; ai?: string; member?: Member; pane?: Chat; when: number };

export function expertsOf(s: Slice, p: Chat): Expert[] {
  const all = new Map<string, any>();
  const put = (id: string, more: any) => {
    const x = all.get(id) || { id };
    for (const k in more) if (more[k] !== undefined && more[k] !== null && more[k] !== "") x[k] = more[k];
    all.set(id, x);
  };
  const liveIds = new Set<string>();
  const savedChats = (s.saved.chats || []) as any[];
  for (const h of s.chats) if (h.parent === p.id) liveIds.add(h.id);
  for (const c of savedChats) if (c.parent === p.id) liveIds.add(c.id);
  const team = s.teams[p.id];
  if (team?.run) {
    const openIds = new Set(s.chats.map((h) => h.id)), savedIds = new Set(savedChats.map((c) => c.id));
    for (const m of team.members || []) {
      if (!m?.id) continue;
      if (openIds.has(m.id) || savedIds.has(m.id) || !["merged", "stopped"].includes(m.status || "")) {
        liveIds.add(m.id);
        put(m.id, { name: m.name, expert: m.role, member: m });
      }
    }
  }
  for (const x of p.xps) if (liveIds.has(x.id)) put(x.id, { name: x.name, expert: x.expert, runsOn: x.runsOn, at: x.at });
  for (const c of savedChats) if (c.parent === p.id) put(c.id, { name: c.name, expert: c.expert, ai: c.ai });
  for (const h of s.chats) if (h.parent === p.id) put(h.id, { name: h.name, expert: h.expert, runsOn: h.runsOn, pane: h });
  for (const x of all.values()) x.when = xpWhen.get(x.id) || (x.pane && !x.pane.replay ? pageStart : 0);
  return [...all.values()].sort((a, b) => (bornAt(b.id) - bornAt(a.id)) || ((b.at || 0) - (a.at || 0)));
}

const xpRecent = (x: Expert, front: string | null) => !!x.pane?.busy || !!x.member || x.id === front;

const XP_LAST: Record<string, string> = {
  Stopped: "stopped",
  "Needs attention": "stopped with an error",
  "Needs you": "waiting for an answer",
};
export function xpState(h: Chat): [string, string] {
  const step = h.now === "Working" ? "" : h.now || "starting";
  const words = h.busy ? (step ? "working · " + step : "working") : XP_LAST[h.last] || (h.started ? "finished" : "starting");
  return [words, h.busy ? " live" : h.started && h.last !== "Stopped" && h.last !== "Needs attention" ? " ok" : ""];
}

export type ExpertRow = { t: "expert"; key: string; id: string; of: string; cls: string; dot: string; ai: string; who: string; job: string; small: string; tip: string; on: boolean; tab: number };
export type MoreRow = { t: "more"; key: string; id: string; text: string; open: boolean; tip: string };
export type BoxRow = { t: "box"; key: string; id: string; domId: string; cls: string; label: string; inert: boolean; rows: Row[] };
export type ThreadCardRow = {
  t: "card"; key: string; id: string; name: string;
  projectPath: string; projectName: string; badge: ProjectBadge; hostName: string; age: string;
  on: boolean; live: boolean; saved: boolean; count: number; open: boolean; active: boolean;
  tip: string; ai: string; pinned: boolean; asking: boolean; updated: number;
  /** finished while you were elsewhere */ unread: boolean;
  /** something typed there was not sent */ draft: boolean;
  /** when a snoozed chat comes back, as words; else "" */ wake: string;
  sec: SecId;
  /** Settle is there for every open chat, whichever computer it is on */ act: boolean;
  /** the chat's own worktree branch, when it works in one; else "" */ branch: string;
  /** when the turn it works on began; 0 while it is free, or waits for the user */ since: number;
  /** what it is doing now, in plain words; "" while it is free, or waits for the user */ doing: string;
  /** the project's manager: how its jobs stand, in words ("" = none open); undefined for every other chat */ jobs?: string;
  /** a Bot answers here, not one of the AIs: how it is */ bot?: Mood; /** what it does next by the clock, and when it did that last */ nextUp?: string; nextAt?: number; nextFrom?: number;
  /** the jobs it has finished */ finished?: number;
};
/** A section's or a group's heading: folds what is under it. */
export type SecRow = { t: "sec"; key: string; id: string; label: string; n: number; open: boolean; grp: boolean; first: boolean; tip: string; /** another one can be made here */ plus?: Kind | "" };
/** "N earlier" at the end of Settled. */
export type FewRow = { t: "few"; key: string; n: number };
/** One thing a Bot has running by the clock, under the Bot that is open. */
export type DueRow = { t: "due"; key: string; name: string; time: string; state: "ran" | "failed" | "running" | "next" | "off"; first: boolean; tip: string };
export type Row = DueRow | ThreadCardRow | ExpertRow | MoreRow | BoxRow | SecRow | FewRow;

const AI_FALLBACK: Record<string, string> = { chatgpt: "ChatGPT", opencode: "OpenCode", gemini: "Gemini", cursor: "Cursor", grokbot: "Grok Bot" };

const DUE_MOST = 8;
export function rowsOf(s: Slice): Row[] {
  const { nav, chats, projects } = s, view = nav.view, rows: Row[] = [];
  const savedChats = (s.saved.chats || []) as any[];
  noteWhen(chats, savedChats);
  const aiName = (id?: string) => s.ais.find((x) => x[0] === id)?.[1] ?? (id && AI_FALLBACK[id]) ?? "Claude";
  const chatAi = (p: Chat) => p.ai || s.defaultAi;
  const front = view === "chat" ? nav.chat : null;
  const localHostName = (s.here || "").trim() || "This computer";
  const hostFor = (id: string) => {
    const mid = machineOf(id);
    if (!mid) return localHostName;
    const m = s.machines.find((x) => x.id === mid), t = troubleOf(mid);
    return (m?.name || mid) + (t ? " · " + (TROUBLE_SHORT[t] || t) : "");
  };

  const expert = (x: Expert, lead: Chat | null, tab: string): ExpertRow => {
    const key = "x:" + x.id, h = x.pane, [who, job] = splitExpert(x.name, x.expert), on = x.id === front;
    const m = x.member || memberOf(s.teams, x.id), sw = m && SW[m.status || ""], doing = !!(h?.busy && (!m || m.status === "working"));
    const state: [string, string] = sw && !doing ? [sw.word, sw.dot] : h ? xpState(h) : [x.when ? ago(x.when / 1000) : "closed", ""];
    const aiId = m?.ai || (h ? chatAi(h) : x.ai || (lead ? chatAi(lead) : s.defaultAi));
    const ai = x.runsOn || (m?.ai ? aiName(m.ai) + (m.model ? " · " + m.model : "") : aiName(aiId));
    const thing = thingOf(projects, lead ? lead.project : nav.proj);
    return {
      t: "expert", key, id: x.id, of: lead ? lead.id : "", on, dot: state[1], ai: aiId,
      cls: (on ? " on" : "") + (doing ? " busy" : ""), who, job,
      small: `${state[0]} · ${ai}`,
      tip: [[who, job, state[0], ai].filter(Boolean).join(" · ") + ".", sw ? swTip(m!.status, thing, m!.role) : "", lead ? "" : "The chat that started it is closed."].filter(Boolean).join(" "),
      tab: !lead || tab === key ? 0 : -1,
    };
  };

  const groups = groupProjects(projects, s.machines);
  const activeScope = resolveActiveScope(s.scope || "", groups, nav.proj);
  const pathMeta = new Map<string, { key: string; name: string; badge: ProjectBadge }>();
  for (const g of groups) {
    const meta = { key: g.key, name: g.name, badge: g.badge };
    for (const p of g.paths) { pathMeta.set(p, meta); pathMeta.set(noSlash(p), meta); }
  }
  const metaFor = (projPath: string) => {
    if (!projPath || isHome(projPath)) return { key: "__loose__", name: "No project", badge: projectBadge("") };
    const hit = pathMeta.get(projPath) || pathMeta.get(noSlash(projPath));
    if (hit) return hit;
    const pr = projects.find((x) => x.path === projPath || noSlash(x.path) === noSlash(projPath));
    const rawName = pr?.name || bare(projPath).split(/[\\/]/).filter(Boolean).pop() || "Project";
    return { key: rawName.trim().toLowerCase() || projPath, name: rawName, badge: projectBadgeFor(projects, projPath, rawName) };
  };

  const pins = new Set<string>((s.saved as any).pinned || []);
  const savedById = new Map<string, any>(), savedByBare = new Map<string, any>();
  for (const c of savedChats) {
    if (!c?.id) continue;
    savedById.set(c.id, c);
    const rawId = bare(c.id), prev = savedByBare.get(rawId);
    if (!prev || (c.updated || 0) > (prev.updated || 0)) savedByBare.set(rawId, c);
  }

  type CardItem = {
    id: string; name: string; projPath: string; groupKey: string; projName: string; badge: ProjectBadge;
    ts: number; saved: boolean; pane?: Chat; ai: string; branch: string;
  };
  const byBare = new Map<string, CardItem>();
  const rank = (x: CardItem) => [+(x.id === front), +(!!x.pane?.busy), +(movingTo(x.id) === null), x.ts];
  const beatsOpen = (a: CardItem, b: CardItem) => {
    const ra = rank(a), rb = rank(b);
    for (let i = 0; i < ra.length; i++) if (ra[i] !== rb[i]) return ra[i] > rb[i];
    return false;
  };

  const runs = new Map(Object.values(s.managers || {}).filter((m) => m.chat && !m.twin).map((m) => [m.chat, m]));
  const twinChats = new Set(Object.values(s.managers || {}).filter((m) => m.twin && !m.used && m.chat).map((m) => m.chat));
  for (const p of chats) {
    if (!isChat(p)) continue;
    if (!(p.started || p.busy || p.id === front || (!p.own && p.want) || runs.has(p.id) || !!s.homes?.has(p.id))) continue;
    const meta = metaFor(p.project || ""), rawId = bare(p.id);
    const savedMeta = savedById.get(p.id) || savedByBare.get(rawId);
    const cand: CardItem = {
      id: p.id, name: p.name || "New chat", projPath: p.project || "",
      groupKey: meta.key, projName: !!s.homes?.has(p.id) ? "All projects" : meta.name, badge: meta.badge,
      ts: Math.max(savedMeta?.updated || 0, bornAt(rawId) / 1000), saved: false, pane: p, ai: !!s.homes?.has(p.id) ? "" : chatAi(p),
      branch: p.branch || savedMeta?.branch || "",
    };
    const prev = byBare.get(rawId);
    if (!prev || beatsOpen(cand, prev)) byBare.set(rawId, cand);
  }

  for (const c of savedChats) {
    if (!c?.id || c.parent || c.persistent || c.agent_owner) continue;
    const meta = metaFor(c.project || ""), rawId = bare(c.id);
    const cand: CardItem = {
      id: c.id, name: c.name || "Untitled", projPath: c.project || "",
      groupKey: meta.key, projName: meta.name, badge: meta.badge,
      ts: c.updated || bornAt(rawId) / 1000, saved: true, ai: c.ai || s.defaultAi, branch: typeof c.branch === "string" ? c.branch : "",
    };
    const prev = byBare.get(rawId);
    if (!prev || (prev.saved && cand.ts > prev.ts)) byBare.set(rawId, cand);
  }

  const q = (s.query || "").trim().toLowerCase();
  const visible = [...byBare.values()].filter((item) => {
    if (twinChats.has(item.id)) return false;
    if (activeScope !== ALL_PROJECTS && item.groupKey !== activeScope) return false;
    return !q || `${item.name}\0${item.projName}\0${hostFor(item.id)}`.toLowerCase().includes(q);
  });
  const hidden = new Set(settling.get().ids), now = Date.now() / 1000;
  const botChats = Object.values(s.managers || {}).filter((m) => m.id && !m.twin).map((m) => m.chat);
  const cardRows = (item: CardItem, sec: SecId): Row[] => {
    const out: Row[] = [], runner = runs.get(item.id);
    const p = item.pane, xs = p ? expertsOf(s, p) : [], o = orgOf(s.saved, item.id), hostName = hostFor(item.id);
    const active = xs.some((x) => xpRecent(x, front)), open = xs.length > 0 && !!p && xpOpen(p.id, active);
    const at = xs.filter((x) => x.pane?.busy).length, on = item.id === front;
    const live = !!p && (p.busy || at > 0), asking = !!p?.asking && !on, draft = !on && !!s.drafts?.has(item.id);
    const unread = !!o.unread && !on && sec !== "settled", wake = (sec === "snoozed" || sec === "pinned") && snoozedNow(o, now) ? wakeLabel(o.snooze!) : "";
    const state = p ? (p.busy ? p.doing || p.now || "Working" : p.last) : "Settled";
    const tip = [
      item.projName, item.name, runner?.status || "", asking ? "needs you: a question waits for your answer" : "",
      draft ? "has a message you did not send" : "", unread ? "finished while you were elsewhere" : "", wake ? "snoozed until " + wake : "",
      pins.has(item.id) ? "pinned" : "", item.branch ? "on its own branch, " + item.branch : "", aiName(item.ai), state,
      xs.length ? `${xs.length} ${xs.length === 1 ? "expert" : "experts"}${at ? `, ${at} working` : ""}` : "",
      hostName,
    ].filter(Boolean).join(" · ");

    const clock = runner && byBot(runner) ? dueOf(runner, s.due || {}, botChats) : [], upNext = clock.find((d) => d.next && !d.running), open_ = runner ? lineOf(runner, countJobs(runner, chats)) : "";
    out.push({
      t: "card", key: "c:" + item.id, id: item.id, name: item.name,
      projectPath: item.projPath, projectName: item.projName, badge: item.badge,
      hostName, age: shortAgo(item.ts), on, live, saved: item.saved,
      count: xs.length, open, active, tip, ai: item.ai, pinned: pins.has(item.id), asking, updated: item.ts,
      unread, draft, wake, sec, act: !!p && !p.persistent && !runner && !s.homes?.has(item.id), branch: item.branch,
      since: p?.busy && !p.asking ? p.since || 0 : 0, doing: p?.busy && !p.asking ? p.doing || "" : "",
      ...(runner && byBot(runner) ? { bot: moodOf(runner, countJobs(runner, chats), !!p?.busy), finished: countJobs(runner, chats).done } : !!s.homes?.has(item.id) ? { bot: p?.busy ? "busy" as const : "calm" as const } : null),
      ...(runner ? { jobs: open_ || (byBot(runner) ? (p?.busy ? "Working" : "") || (upNext ? "" : runner.role || (runner.bot?.state === "making" ? "Being made" : "Nothing to do")) : "") } : null),
      ...(upNext ? { nextUp: upNext.name, nextAt: upNext.next!, nextFrom: upNext.last || upNext.made } : null),
    });

    if (on && clock.length) {
      const lines = clock.map((d) => ({ d, l: dueLine(d, now) })).sort((x, y) => x.l.at - y.l.at), soon = lines.find((x) => x.l.state === "next" && x.d.next);
      for (const { d, l } of lines.slice(0, DUE_MOST)) out.push({ t: "due", key: "u:" + d.id, name: d.name, time: l.time, state: l.state, first: d.id === soon?.d.id, tip: d.name + " · " + d.when + (l.state === "failed" ? " · it did not work the last time" : "") });
      if (lines.length > DUE_MOST) out.push({ t: "due", key: "u:more:" + item.id, name: `${lines.length - DUE_MOST} more`, time: "", state: "off", first: false, tip: "Ask the Bot for all of them." });
    }

    if (p && xs.length > 0 && (open || shrink.has("k:" + p.id))) {
      const recent = xs.filter((x) => xpRecent(x, nav.chat)), old = xs.filter((x) => !xpRecent(x, nav.chat));
      const olds = "o:" + p.id, showOld = recent.length > 0 && old.length > 0 && xpOld.has(p.id);
      const shown = (recent.length === 0 ? old : recent.concat(showOld ? old : [])).map((x) => "x:" + x.id);
      const kept = xpTab.get(p.id) || "";
      const tab = shown.includes(kept) ? kept : shown.includes("x:" + nav.chat) ? "x:" + nav.chat : shown[0];
      const inside: Row[] = (recent.length ? recent : old).map((x) => expert(x, p, tab));
      if (recent.length > 0 && old.length > 0) {
        inside.push({
          t: "more", key: "m:" + p.id, id: p.id, open: showOld, text: old.length + " earlier",
          tip: `${old.length === 1 ? "One finished expert" : old.length + " finished experts"}. Press to ${showOld ? "hide" : "show"} ${old.length === 1 ? "it." : "them."}`,
        });
        if (showOld || shrink.has(olds)) {
          inside.push({ t: "box", key: olds, id: p.id, domId: "old-" + p.id, cls: "s-kids", label: "Earlier experts of " + p.name, inert: !showOld, rows: old.map((x) => expert(x, p, tab)) });
        }
      }
      out.push({ t: "box", key: "k:" + p.id, id: p.id, domId: "kids-" + p.id, cls: "s-kids tree", label: "Experts of " + p.name, inert: !open, rows: inside });
    }
    return out;
  };

  /* Which section each chat sits in. A closed chat is settled (its pin is kept for when it is opened again); an open
     one is pinned, snoozed, working or active. A chat that asks the user is no longer snoozed (the server wakes it),
     so one snoozed after it asked stays snoozed; "Needs you" beats working. */
  const byTime = (a: CardItem, b: CardItem) => b.ts - a.ts;
  const asks = (x: CardItem) => !!x.pane?.asking && x.id !== front;
  const lists: Record<SecId, CardItem[]> = { pinned: [], active: [], working: [], snoozed: [], settled: [] };
  type Group = { key: string; label: string; items: CardItem[]; hand: boolean };
  const gmap = new Map<string, Group>(), loose: CardItem[] = [], grouped: CardItem[] = [];
  const leads: CardItem[] = [];
  for (const item of visible) {
    if (runs.has(item.id) || !!s.homes?.has(item.id)) { leads.push(item); continue; }
    if (hidden.has(item.id)) continue;
    const o = orgOf(s.saved, item.id);
    if (!item.pane) lists.settled.push(item);
    else if (pins.has(item.id)) lists.pinned.push(item);
    else if (snoozedNow(o, now)) lists.snoozed.push(item);
    else grouped.push(item);
  }
  /* Groups: a hand-made one by its name; else a chat, the chats it started and its forks, under the first chat's name. */
  const rootsUsed = new Set<string>();
  for (const item of grouped) { const o = orgOf(s.saved, item.id); if (o.group == null && o.root) rootsUsed.add(o.root); }
  const nameOf = (id: string) => byBare.get(bare(id))?.name || savedById.get(id)?.name || "Group";
  for (const item of grouped) {
    const o = orgOf(s.saved, item.id);
    const key = o.group ? "n:" + o.group : o.group === "" ? "" : o.root ? "r:" + o.root : rootsUsed.has(item.id) ? "r:" + item.id : "";
    if (!key) { loose.push(item); continue; }
    const g = gmap.get(key) || { key, label: o.group || nameOf(key.slice(2)), items: [], hand: !!o.group };
    g.items.push(item); gmap.set(key, g);
  }
  const shownGroups: Group[] = [];
  for (const g of gmap.values()) {
    if (g.hand || g.items.length > 1) shownGroups.push(g); else loose.push(...g.items);
  }
  for (const item of loose) (item.pane?.busy && !asks(item) ? lists.working : lists.active).push(item);
  lists.pinned.sort(byTime); lists.working.sort(byTime); lists.settled.sort(byTime);
  lists.active.sort((a, b) => (+asks(b) - +asks(a)) || byTime(a, b));
  lists.snoozed.sort((a, b) => (orgOf(s.saved, a.id).snooze || 0) - (orgOf(s.saved, b.id).snooze || 0));
  for (const g of shownGroups) g.items.sort(byTime);
  shownGroups.sort((a, b) => byTime(a.items[0], b.items[0]));

  /* The Bots and leads come before the chats: they are the ones you talk to. The project's first one leads; with every project shown,
     those that need the user come first, then those at work. */
  const load = (x: CardItem) => { const m = runs.get(x.id), n = m && countJobs(m, chats); return n ? (n.needs ? 2 : 0) + (n.working ? 1 : 0) : 0; };
  const later = (x: CardItem) => +!!runs.get(x.id)?.id;
  if (s.only) return leads.flatMap((x) => cardRows(x, "active"));
  let first = true;
  if (leads.length || (s.bots && activeScope !== ALL_PROJECTS)) {
    leads.sort(activeScope === ALL_PROJECTS ? (a, b) => load(b) - load(a) || byTime(a, b) : (a, b) => later(a) - later(b) || byTime(a, b));
    /* the server's Bots, then the leads of projects that are elsewhere */
    for (const kind of ["Bot", "lead"] as Kind[]) {
      const items = leads.filter((x) => kindOf(runs.get(x.id)?.project || x.id) === kind), n = items.length, plus = s.bots === kind;
      if (!n && (!plus || activeScope === ALL_PROJECTS)) continue;
      const id = kind === "Bot" ? "bots" : "leads", open = !!q || secOpen(id), label = heading(kind, 2);
      rows.push({ t: "sec", key: "h:" + id, id, label: heading(kind, n), n, open, grp: false, first, tip: `Press to ${open ? "fold" : "show"}.`, plus: plus ? kind : "" });
      first = false;
      if (n && (open || shrink.has("s:" + id))) rows.push({ t: "box", key: "s:" + id, id, domId: "sec-" + id, cls: "s-fold s-sec", label, inert: !open, rows: items.flatMap((x) => cardRows(x, "active")) });
    }
  }
  for (const [id, label] of SECTIONS) {
    const items = lists[id], inGroups = id === "active" ? shownGroups.reduce((n, g) => n + g.items.length, 0) : 0;
    const n = items.length + inGroups;
    if (!n) continue;
    const key = "s:" + id, open = !!q || secOpen(id);
    rows.push({ t: "sec", key: "h:" + id, id, label, n, open, grp: false, first, tip: `${n} ${n === 1 ? "chat" : "chats"}. Press to ${open ? "fold" : "show"}.` });
    first = false;
    if (!open && !shrink.has(key)) continue;
    const inside: Row[] = [];
    const few = id === "settled" && !q && !settledAll.on && items.length > SETTLED_FIRST;
    for (const item of few ? items.slice(0, SETTLED_FIRST) : items) inside.push(...cardRows(item, id));
    if (few) inside.push({ t: "few", key: "few", n: items.length - SETTLED_FIRST });
    if (id === "active") {
      for (const g of shownGroups) {
        const gk = "g:" + g.key, gOpen = !!q || secOpen(gk);
        inside.push({ t: "sec", key: "h:" + gk, id: gk, label: g.label, n: g.items.length, open: gOpen, grp: true, first: false, tip: `A group of ${g.items.length}. Press to ${gOpen ? "fold" : "show"}.` });
        if (gOpen || shrink.has(gk)) {
          const kids: Row[] = [];
          for (const item of g.items) kids.push(...cardRows(item, item.pane?.busy && !asks(item) ? "working" : "active"));
          inside.push({ t: "box", key: gk, id: g.key, domId: "grp-" + g.key, cls: "s-fold s-grp", label: g.label, inert: !gOpen, rows: kids });
        }
      }
    }
    rows.push({ t: "box", key, id, domId: "sec-" + id, cls: "s-fold s-sec", label, inert: !open, rows: inside });
  }
  return rows;
}
