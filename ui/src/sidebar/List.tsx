import { useEffect, useLayoutEffect, useRef } from "preact/hooks";
import { store, useStore } from "../store";
import { host } from "../host";
import { isHome } from "../remote/route";
import { useNavSlide } from "../ui/slide";
import { drawn, endEase, isEasing } from "./ease";
import { autoXpOpen, grow, redraw, xpTab } from "./fold";
import { nameKey, rowsOf, type Row } from "./model";
import { groupProjects, resolveActiveScope } from "./ProjectBar";
import { ALL_PROJECTS, projectScope, setProjectScope, sidebarSearch } from "./scope";
import { closeMenu, openRowMenu } from "./ProjectMenu";
import { ProjectBadgeMark } from "../ui/projectIcon";
import { ExpertRowView, FewRowView, MoreRowView, SecRowView, ThreadCardRowView } from "./rows";
import { markRead, settling } from "./org";
import { halt, listen, noSlash } from "../util";
import { onPhone, phone } from "../phone/mode";
import { items, showsChat } from "../phone/nav";
import { fullName, saidOf } from "../phone/said";
import { useRowTouch } from "../phone/touch";

const navNow = () => store.get().nav;

function draw(r: Row): any {
  switch (r.t) {
    case "card": return onPhone() ? <ThreadCardRowView key={r.key} {...r} on={r.id === navNow().chat} name={fullName(r.id, r.name)} said={saidOf(r)} /> : <ThreadCardRowView key={r.key} {...r} />;
    case "expert": return <ExpertRowView key={r.key} {...r} />;
    case "more": return <MoreRowView key={r.key} {...r} />;
    case "sec": return <SecRowView key={r.key} {...r} />;
    case "few": return <FewRowView key={r.key} {...r} />;
    case "box": return <div key={r.key} class={r.cls} id={r.domId || undefined} role="group" aria-label={r.label} inert={r.inert}><div class="s-in">{r.rows.map(draw)}</div></div>;
  }
}

/* On a phone what is at work comes before what is not: that is what it is taken out for. */
export function workFirst(rows: Row[]): Row[] {
  const at = rows.findIndex((r) => r.t === "sec" && r.id === "active"), work = rows.filter((r) => (r.t === "sec" || r.t === "box") && r.id === "working");
  if (at < 0 || !work.length) return rows;
  const rest = rows.filter((r) => !work.includes(r)), out = [...rest.slice(0, at), ...work, ...rest.slice(at)];
  return out.map((r, i) => (r.t === "sec" && r.first !== (i === 0) ? { ...r, first: i === 0 } : r));
}

export function List() {
  const nav = useStore("nav"), chats = useStore("chats"), projects = useStore("projects");
  const review = useStore("review"), reviewDone = useStore("reviewDone"), saved = useStore("saved");
  const teams = useStore("teams"), ais = useStore("ais"), machines = useStore("machines");
  const here = useStore("here");
  const defaultAi = useStore((s) => { const d = s.status?.ai?.default; return s.ais.some((a) => a[0] === d) ? d : "claude"; });
  const inModal = useStore((s) => s.settings.open || s.usageOpen);
  const scope = projectScope.use(), query = sidebarSearch.use();
  const list = useRef<HTMLElement>(null), pill = useRef<HTMLDivElement>(null), front = useRef<string | null>(null);
  redraw.use(); settling.use(); items.use();
  /* on a phone the list fills the screen: the chat it marks is the one last opened, and none is being read */
  const small = phone.use(), reading = !small || showsChat();
  useRowTouch(list);

  /* the chat in front is read; and a snoozed chat comes back when its time passes, with nothing else to redraw it */
  useEffect(() => { if (nav.view === "chat" && reading) markRead(nav.chat); }, [nav.chat, nav.view, saved, reading]);
  useEffect(() => {
    const off = listen(document, "visibilitychange", () => { const n = navNow(); if (n.view === "chat" && (!onPhone() || showsChat())) markRead(n.chat); });
    const tick = window.setInterval(() => redraw.poke(), 30000);
    return () => { off(); clearInterval(tick); };
  }, []);

  useEffect(() => {
    const p = chats.find((x) => x.id === nav.chat);
    if (p?.helper && p.parent && nav.view === "chat") autoXpOpen(p.parent);
  }, [nav.chat]);

  useEffect(() => {
    if (scope === ALL_PROJECTS || !nav.proj || isHome(nav.proj) || nav.view !== "chat") return;
    const hit = projects.find((p: any) => p.path === nav.proj || noSlash(p.path) === noSlash(nav.proj!));
    if (hit) { const k = nameKey(hit); if (k !== scope) setProjectScope(k); }
  }, [nav.proj, nav.view, projects]);

  if (grow.size && list.current) endEase();
  const at = document.activeElement as HTMLElement | null;
  const had = list.current && at && list.current.contains(at) ? at.dataset.k || "" : "";
  /* a phone's list stays as it is under the chat that opens from it: there is no chat beside it to leave something to */
  const all = rowsOf({ nav: small ? { ...nav, chat: null, view: "list" } : nav, chats, projects, review, reviewDone, saved, teams, ais, machines, here, defaultAi, scope, query }), rows = small ? workFirst(all) : all;

  useLayoutEffect(() => {
    const el = list.current;
    if (!el) return;
    const now = document.activeElement as HTMLElement | null;
    if (had && (!now || !el.contains(now) || now.dataset.k !== had)) {
      [...el.querySelectorAll<HTMLElement>("[data-k]")].find((n) => n.dataset.k === had)?.focus({ preventScroll: true });
    }
    drawn();
    const f = nav.view === "chat" ? nav.chat : null;
    if (f !== front.current) { front.current = f; el.querySelector(".s-row.on")?.scrollIntoView({ block: "nearest" }); }
  });

  useNavSlide(list, pill, ".s-row.on", undefined, {
    /* While a modal panel (or Promos/Knowledge) covers this list, its layout
       differs (padding, visibility): don't track it there. On return the pill
       snaps fresh onto the active chat instead of springing from the stale
       modal-layout spot, which left it stranded between rows. */
    open: !(inModal || nav.view === "promos" || nav.view === "all"),
    freshKey: scope + "\0" + query,
    track: isEasing,
    onRow: (row) => { pill.current?.classList.toggle("is-xp", !!row && row.classList.contains("sx")); },
  });

  const keys = (ev: KeyboardEvent) => {
    if (ev.key === "ContextMenu" || (ev.key === "F10" && ev.shiftKey)) {
      const row = (ev.target as Element).closest<HTMLElement>("[data-k]");
      if (row && openRowMenu(row.dataset.k || "", row)) { halt(ev); }
      return;
    }
    if (!["ArrowDown", "ArrowUp", "ArrowLeft", "ArrowRight"].includes(ev.key) || ev.altKey || ev.ctrlKey || ev.metaKey) return;
    const all = [...list.current!.querySelectorAll("button")].filter((b) => !b.closest("[inert]"));
    const me = document.activeElement as HTMLElement, i = all.indexOf(me as HTMLButtonElement);
    if (i < 0) return;
    if (ev.key === "ArrowDown" || ev.key === "ArrowUp") {
      const to = all[i + (ev.key === "ArrowDown" ? 1 : -1)];
      if (to) { ev.preventDefault(); to.focus(); }
      return;
    }
    const tw = (me.matches(".s-more") ? me : me.closest(".s-chat")?.querySelector<HTMLElement>(".t3-xp-btn")) as HTMLElement | null;
    if (tw && (tw.getAttribute("aria-expanded") === "true") !== (ev.key === "ArrowRight")) { ev.preventDefault(); tw.click(); }
    else if (ev.key === "ArrowLeft" && me.dataset.of) {
      const to = all.find((n) => n.dataset.k === me.dataset.of);
      if (to) { ev.preventDefault(); to.focus(); }
    }
  };

  const context = (ev: MouseEvent) => {
    ev.preventDefault();
    if (onPhone()) return; // a hold opens it (phone/touch.ts)
    const row = (ev.target as Element).closest<HTMLElement>("[data-k]");
    if (!row) return;
    openRowMenu(row.dataset.k || "", ev.button === 2 || ev.clientX || ev.clientY ? { x: ev.clientX, y: ev.clientY } : row);
  };

  const focused = (ev: FocusEvent) => {
    const b = ev.target as HTMLElement;
    if (!b.matches?.(".s-row.sx") || !b.dataset.of) return;
    const lead = b.dataset.of.slice(2);
    if (xpTab.get(lead) !== b.dataset.k) { xpTab.set(lead, b.dataset.k!); redraw.poke(); }
  };

  const groups = groupProjects(projects, machines);
  const activeScope = resolveActiveScope(scope, groups, nav.proj);
  const activeGroup = activeScope === ALL_PROJECTS ? null : groups.find((g) => g.key === activeScope) || null;
  const trimmedQ = query.trim();

  return (
    <nav class="side-list" id="proj-list" ref={list} onKeyDown={keys} onContextMenu={context} onScroll={() => closeMenu(false)} onFocusIn={focused}>
      <div class="slide-hi side-hi" ref={pill} aria-hidden="true" />
      {rows.length > 0 ? rows.map(draw) : (
        <div class="t3-empty">
          {trimmedQ ? <p class="t3-empty-msg">No chats match &ldquo;{trimmedQ}&rdquo;</p>
            : !projects.length ? (
              <><p class="t3-empty-msg">Create a project to get started.</p><button type="button" class="pill sm main" onClick={() => host.showNewProject()}>New project</button></>
            ) : activeGroup ? (
              <><ProjectBadgeMark badge={activeGroup.badge} size="lg" /><p class="t3-empty-msg">No chats in {activeGroup.name} yet.</p><button type="button" class="pill sm main" onClick={() => host.newChat(activeGroup.primary.path)}>New chat</button></>
            ) : <p class="t3-empty-msg">No chats yet.</p>}
        </div>
      )}
    </nav>
  );
}
