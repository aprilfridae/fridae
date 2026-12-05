/* The sidebar's list: New project, the boxes (Games, Programs, Websites) with each project, the chats and experts of the one in front, No project and New
   project. It is one list that scrolls as a whole. Rows keep their elements from one draw to the next (keys), so the
   keyboard stays on the row it was on, and only the rows whose values changed are drawn again (rows.tsx). */
import { useEffect, useLayoutEffect, useRef } from "preact/hooks";
import { useStore } from "../store";
import { drawn, endEase, foldProj, sideCalm } from "./ease";
import { autoXpOpen, grow, redraw, xpTab } from "./fold";
import { rowsOf, type Row } from "./model";
import { closeMenu, menu, openRowMenu } from "./ProjectMenu";
import { keyMove, startDrag } from "./drag";
import { CatRow, ChatRow, EarlierToggleRowView, ExpertRowView, MoreRowView, PastChatRowView, ProjectRow, SecHeaderRow } from "./rows";

function draw(r: Row, menuAt: string): any {
  switch (r.t) {
    case "proj": return <ProjectRow key={r.key} path={r.path} name={r.name} game={r.game} cls={r.cls} n={r.n} strong={r.strong} working={r.working} menu={menuAt === r.path} ais={r.ais} where={r.where} open={r.open} fold={r.fold} front={r.front} xp={r.xp} />;
    case "cat": return <CatRow key={r.key} box={r.box} label={r.label} shut={r.shut} n={r.n} />;
    case "chat": return <ChatRow key={r.key} id={r.id} name={r.name} on={r.on} live={r.live} count={r.count} open={r.open} active={r.active} tip={r.tip} ai={r.ai} where={r.where} pinned={r.pinned} asking={r.asking} />;
    case "sec": return <SecHeaderRow key={r.key} label={r.label} action={r.action} tip={r.tip} divider={r.divider} active={r.active} />;
    case "earlier-toggle": return <EarlierToggleRowView key={r.key} scope={r.scope} count={r.count} open={r.open} />;
    case "past": return <PastChatRowView key={r.key} id={r.id} name={r.name} ai={r.ai} updated={r.updated} where={r.where} />;
    /* a project and, the one in front, its chats: a box of its own */
    case "pbox": return <div key={r.key} class={"pbox" + (r.on ? " on" : "") + (r.off ? " off" : "")} data-box={r.path} data-cat={r.box} data-fold={r.fold}>{r.rows.map((x) => draw(x, menuAt))}</div>;
    case "expert": return <ExpertRowView key={r.key} id={r.id} of={r.of} cls={r.cls} dot={r.dot} ai={r.ai} who={r.who} job={r.job} small={r.small} turnTip={r.turnTip} tip={r.tip} on={r.on} tab={r.tab} />;
    case "more": return <MoreRowView key={r.key} id={r.id} text={r.text} open={r.open} tip={r.tip} />;
    /* a chat's experts: a window (.s-kids) over its rows (.s-in), which eases open and shut as a whole (ease.ts) */
    case "box": return <div key={r.key} class={r.cls} id={r.domId || undefined} role="group" aria-label={r.label} inert={r.inert}><div class="s-in">{r.rows.map((x) => draw(x, menuAt))}</div></div>;
  }
}

export function List() {
  const nav = useStore((s) => s.nav), chats = useStore((s) => s.chats), projects = useStore((s) => s.projects), review = useStore((s) => s.review), reviewDone = useStore((s) => s.reviewDone);
  const saved = useStore((s) => s.saved), teams = useStore((s) => s.teams), ais = useStore((s) => s.ais), machines = useStore((s) => s.machines), directorChatIds = useStore((s) => s.directorChatIds), agentChatIds = useStore((s) => s.agentChatIds), defaultAi = useStore((s) => { const d = ((s.status || {}).ai || {}).default; return s.ais.some((a) => a[0] === d) ? d : "claude"; });
  const m = menu.use(), list = useRef<HTMLElement>(null), front = useRef<string | null>(null), addWas = useRef<number | null>(null);
  redraw.use();
  /* an expert in front is shown in the sidebar transiently under its chat (without persisting xpFold) */
  useEffect(() => {
    const p = chats.find((x) => x.id === nav.chat);
    if (p && p.helper && p.parent && nav.view === "chat") autoXpOpen(p.parent);
  }, [nav.chat]);
  /* a list is about to open: an ease still going ends first, and where New project is now is noted (it is pinned,
     so it goes its own way) */
  addWas.current = null;
  if (grow.size && list.current) endEase();
  /* the row the keyboard is on, noted before anything moves (an expert's row may change lists) */
  const at = document.activeElement as HTMLElement | null, had = list.current && at && list.current.contains(at) ? at.dataset.k || "" : "";
  const rows = rowsOf({ nav, chats, projects, review, reviewDone, saved, teams, ais, machines, directorChatIds, agentChatIds, defaultAi }, Date.now());
  useLayoutEffect(() => {
    const el = list.current; if (!el) return;
    const now = document.activeElement as HTMLElement | null;
    if (had && (!now || !el.contains(now) || now.dataset.k !== had)) {
      const again = [...el.querySelectorAll<HTMLElement>("[data-k]")].find((n) => n.dataset.k === had);
      if (again) again.focus({ preventScroll: true });
    }
    drawn(addWas.current);
    /* a newly marked chat is brought into sight */
    const f = nav.view === "chat" ? nav.chat : null;
    if (f !== front.current) { front.current = f; const n = el.querySelector(".s-row.on"); if (n) n.scrollIntoView({ block: "nearest" }); }
  });
  const menuKey = (ev: KeyboardEvent) => {
    if (!(ev.key === "ContextMenu" || (ev.key === "F10" && ev.shiftKey))) return false;
    const row = (ev.target as Element).closest<HTMLElement>("[data-k]"); if (!row || !openRowMenu(row.dataset.k || "", row)) return false;
    ev.preventDefault(); ev.stopPropagation();
    return true;
  };
  /* the arrow keys go from row to row; right and left show and hide a chat's experts (and its earlier ones), and
     left on an expert goes to its chat */
  const keys = (ev: KeyboardEvent) => {
    if (menuKey(ev) || keyMove(ev, list.current!)) return;
    if (!["ArrowDown", "ArrowUp", "ArrowLeft", "ArrowRight"].includes(ev.key) || ev.altKey || ev.ctrlKey || ev.metaKey) return;
    const all = [...list.current!.querySelectorAll("button")].filter((b) => !b.closest("[inert]")), me = document.activeElement as HTMLElement, i = all.indexOf(me as HTMLButtonElement);
    if (i < 0) return;
    if (ev.key === "ArrowDown" || ev.key === "ArrowUp") { const to = all[i + (ev.key === "ArrowDown" ? 1 : -1)]; if (to) { ev.preventDefault(); to.focus(); } return; }
    /* on a project's row, → shows its chats and ← folds them away */
    if (me.matches(".pbox > .proj") && me.dataset.fold) {
      const open = me.getAttribute("aria-expanded") === "true";
      if (open !== (ev.key === "ArrowRight")) { ev.preventDefault(); foldProj(me.dataset.fold, !open); }
      return;
    }
    if (me.matches(".s-earlier-btn")) {
      const open = me.getAttribute("aria-expanded") === "true";
      if (open !== (ev.key === "ArrowRight")) { ev.preventDefault(); me.click(); }
      return;
    }
    const chat = me.closest(".s-chat"), tw = (me.matches(".s-more") ? me : chat && chat.querySelector<HTMLElement>(".s-tw")) as HTMLElement | null;
    if (tw && (tw.getAttribute("aria-expanded") === "true") !== (ev.key === "ArrowRight")) { ev.preventDefault(); tw.click(); }
    else if (ev.key === "ArrowLeft" && me.dataset.of) { const to = all.find((n) => n.dataset.k === me.dataset.of); if (to) { ev.preventDefault(); to.focus(); } }
  };
  /* a right-click (a Control-click on a Mac) on a project, a chat, an expert or No project opens its menu; anywhere
     else in the list there is nothing to offer, and the web view's own menu (Reload, Inspect...) stays away too */
  const context = (ev: MouseEvent) => {
    ev.preventDefault();
    const row = (ev.target as Element).closest<HTMLElement>("[data-k]"); if (!row) return;
    /* from the keyboard there is no pointer: the menu opens under the row */
    openRowMenu(row.dataset.k || "", ev.button === 2 || ev.clientX || ev.clientY ? { x: ev.clientX, y: ev.clientY } : row);
  };
  /* the expert the keyboard is on is the one Tab comes back to */
  const focused = (ev: FocusEvent) => {
    const b = ev.target as HTMLElement; if (!b.matches || !b.matches(".s-row.sx") || !b.dataset.of) return;
    const lead = b.dataset.of.slice(2);
    if (xpTab.get(lead) !== b.dataset.k) { xpTab.set(lead, b.dataset.k!); redraw.poke(); }
  };
  return <nav class="side-list" id="proj-list" ref={list} onKeyDown={keys} onPointerDown={(ev) => startDrag(ev as PointerEvent, list.current!)} onContextMenu={context} onScroll={() => closeMenu(false)} onFocusIn={focused}>{rows.map((r) => draw(r, m.on && m.kind === "p" ? m.path : ""))}</nav>;
}
