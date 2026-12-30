/* Shared reactive store and local cell primitives for Preact screens. */
import { useEffect, useReducer, useRef } from "preact/hooks";
import { remembered } from "./saved";

export type Project = { plugin_access?:{roblox:boolean; shorts:boolean}; shorts?: boolean; path: string; name: string; type?: string; kind?: string; bible?: boolean; kind_set?: boolean; machine?: string; box?: string; box_set?: boolean; icon?: string; icon_color?: string };
export type Machine = { id: string; name: string; addr: string; port: number; fp: string; online: boolean; last_seen?: number; paired?: boolean; trouble?: string };
export type ProjReply = { projects: Project[]; default_parent?: string; default_parent_plain?: string; git?: boolean };
export type ReviewItem = { id: string; title?: string; summary?: string; status: string; blocking?: boolean; created?: number; media?: string[] };
export type NeedCard = { id: string; title?: string; note?: string; auto?: string };
export type ReviewReply = { project: string; key: string; items?: ReviewItem[]; needs?: NeedCard[]; via?: string };
export type Answered = { at: number; gone?: boolean; said?: string };
export type Light = { list: string[]; at: number; from: HTMLElement | null };
export type Nav = { view: string; proj: string | null; chat: string | null; home: string | null };
export type XpLink = { id: string; name: string; expert: string; runsOn: string; at: number };
export type Chat = {
  id: string; name: string; project: string; own: boolean; want: boolean; parent: string; helper: boolean;
  started: boolean; busy: boolean; now: string; last: string; ai: string; runsOn: string; expert: string;
  replay: boolean; persistent?: boolean; agentOwner?: string; asking?: boolean; when: number; xps: XpLink[];
  /** the chat's own worktree branch, when it works in one */ branch?: string;
  /** when the turn it works on began, 0 while it is free */ since?: number;
  /** what it is doing now, in plain words; "" while it is free */ doing?: string;
};
export type Steps = { n: number; recent: { label: string; t: number }[] };
export type Member = { id: string; name?: string; role?: string; status?: string; ai?: string; model?: string };
export type Team = { run: string | null; members: Member[] };
export type Ai = [string, string, string, string];
export type FollowUp = "queue" | "steer";
export type Sum = { total: number; input: number; output: number; cached: number; cacheWrite: number; cost: number; costed: number; turns: number; quiet: number };
export type UsageDay = { at: number; by: Record<string, Sum> };
export type Learned = { at: number; kind: string; action: string; by: string };
export type UsageToday = { all: Sum; first: boolean; rows: [string, Sum, string, string][]; today: Record<string, Sum>; days: UsageDay[]; records: any[]; learned?: Learned[] };
export type EngineRow = { text: string; short: string; button: string; error: string; bar: number; ready: boolean; running: boolean; title: string };

export type State = {
  projects: Project[]; projReply: ProjReply;
  review: Record<string, ReviewReply>; reviewDone: Record<string, Answered>;
  reviewJump: { path: string; id?: string; n: number } | null;
  light: Light | null; status: any; polls: number; ais: Ai[]; curProj: string;
  settings: { open: boolean; page: string; n: number; target?: string };
  usageOpen: boolean; usage: UsageToday | null;
  gh: any; ghNote: string; ghBusy: boolean; engine: EngineRow | null;
  saved: { chats: any[]; deleted: any[] }; setupOut: string; scale: number; sideW: number;
  theme: { id: string; mode: string }; followUp: FollowUp;
  nav: Nav; chats: Chat[]; steps: Record<string, Steps>; teams: Record<string, Team>;
  notConnected: string[] | null; machines: Machine[]; here: string; /** this computer's id, as others name it */ hereId: string;
  wizardPreview: boolean;
};

const readFollowUp = (): FollowUp => remembered("followup") === "steer" ? "steer" : "queue";
let state: State = {
  projects: [], projReply: { projects: [] }, review: {}, reviewDone: {}, reviewJump: null, light: null,
  status: {}, polls: 0, ais: [], curProj: "", settings: { open: false, page: "general", n: 0 },
  usageOpen: false, usage: null, gh: null, ghNote: "", ghBusy: false,
  engine: null, saved: { chats: [], deleted: [] }, setupOut: "", scale: 100, sideW: 260,
  theme: { id: "fridae", mode: "dark" }, followUp: readFollowUp(),
  nav: { view: "chat", proj: null, chat: null, home: null }, chats: [], steps: {}, teams: {},
  notConnected: null, machines: [], here: "", hereId: "", wizardPreview: false,
};
const subs = new Set<() => void>();

export const store = {
  get: () => state,
  set(patch: Partial<State>) {
    let changed = false;
    for (const k in patch) if (!Object.is((patch as any)[k], (state as any)[k])) changed = true;
    if (!changed) return;
    state = { ...state, ...patch };
    subs.forEach((f) => f());
  },
  subscribe(f: () => void) { subs.add(f); return () => { subs.delete(f); }; },
};

/** A field of the store, or what `by` makes of it; draws the component again when that changes. */
export function useStore<K extends keyof State>(by: K): State[K];
export function useStore<T>(by: (s: State) => T): T;
export function useStore(by: any) {
  const select = typeof by === "string" ? (s: any) => s[by] : by;
  const [, again] = useReducer((n: number) => n + 1, 0);
  const value = select(state), last = useRef(value), sel = useRef(select);
  last.current = value; sel.current = select;
  useEffect(() => {
    const check = () => { if (!Object.is(sel.current(state), last.current)) again(0); };
    check();
    return store.subscribe(check);
  }, []);
  return value;
}

export function cell<T>(first: T) {
  let v = first, ver = 0;
  const on = new Set<() => void>();
  return {
    get: () => v,
    set(next: T) { v = next; ver++; on.forEach((f) => f()); },
    poke() { ver++; on.forEach((f) => f()); },
    use(): T {
      const [, again] = useReducer((n: number) => n + 1, 0), seen = useRef(ver);
      seen.current = ver;
      useEffect(() => {
        on.add(again as any);
        if (seen.current !== ver) (again as any)(0);
        return () => { on.delete(again as any); };
      }, []);
      return v;
    },
  };
}
export function useAgain() { return useReducer((n: number) => n + 1, 0)[1] as unknown as () => void; }
