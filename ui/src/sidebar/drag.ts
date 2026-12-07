/* Dragging a chat onto another project (dragChat), a project to another place in its box (Games, Programs, Websites), or a box's heading to move the whole
   box (its heading and its projects) among the others, after T3 Code's sidebar drag (Sidebar.pointer.ts, MIT; see
   THIRD_PARTY.md): the drag starts only once the pointer has moved 6px, so a press still opens the project or folds
   the box; what is dragged follows the pointer while the others slide out of its way; the list scrolls near its
   edges; Escape, the window losing focus or the pointer being taken away put it back; a drag swallows the click that
   ends it. Alt+↑ and Alt+↓ move the project or box the keyboard is on. The orders are kept by order.ts. */
import { placeAt, placeBox } from "./order";
import { dropTarget, moveChat } from "./moveChat";
import { machineOf } from "../remote/route";
import { cssZoom } from "../util";

const START = 6, EDGE = 36, SLIDE = "transform 160ms cubic-bezier(0.2, 0, 0, 1)";
const reduced = () => { try { return matchMedia("(prefers-reduced-motion: reduce)").matches; } catch (e) { return false; } };
/* the projects of a box as shown now, and the key of each (data-fold) */
const boxesOf = (list: HTMLElement, cat: string) => [...list.querySelectorAll<HTMLElement>(":scope > .pbox")].filter((b) => b.dataset.cat === cat);
const keyOf = (b: HTMLElement) => b.dataset.fold || "";
/* the boxes as shown now: each heading with the projects under it, moved as one */
type Group = { key: string; els: HTMLElement[] };
function groupsOf(list: HTMLElement): Group[] {
  const out: Group[] = [];
  let g: Group | null = null;
  for (const el of [...list.children] as HTMLElement[]) {
    if (el.matches(".p-cat")) { g = { key: el.dataset.cat || "", els: [el] }; out.push(g); }
    else if (g && el.matches(".pbox") && el.dataset.cat === g.key) g.els.push(el);
    else g = null;
  }
  return out;
}

/* Frame-rate-independent edge auto-scroll helper shared across sidebar drag handlers so 120Hz ProMotion keeps 60Hz scroll velocity. */
function makeEdgeScroller(list: HTMLElement, getY: () => number, isOn: () => boolean, onScrolled: () => void) {
  let raf = 0, prev = 0, acc = 0;
  const tick = (now: number) => {
    raf = 0;
    if (!isOn()) { prev = 0; acc = 0; return; }
    const lr = list.getBoundingClientRect(), y = getY(), up = y - lr.top, down = lr.bottom - y;
    const v = up < EDGE ? -Math.ceil((EDGE - up) / 4) : down < EDGE ? Math.ceil((EDGE - down) / 4) : 0;
    if (!v) { prev = 0; acc = 0; return; }
    const dt = prev && now > prev ? Math.min(50, Math.max(1, now - prev)) : 8.333;
    prev = now;
    acc += v * (dt / 16.667);
    const whole = Math.trunc(acc);
    if (whole !== 0) {
      acc -= whole;
      list.scrollTop += whole;
      onScrolled();
    }
    raf = requestAnimationFrame(tick);
  };
  return {
    kick() { if (!raf) { prev = 0; raf = requestAnimationFrame(tick); } },
    stop() { if (raf) { cancelAnimationFrame(raf); raf = 0; } prev = 0; acc = 0; },
  };
}

/* A thing dragged among others in a column: each unit is one or more elements moved as one. `withMargin`: a unit's
   top includes its first element's top margin (a box heading's air above it). `land(to)` saves the new place. */
function dragAmong(ev: PointerEvent, list: HTMLElement, units: HTMLElement[][], i: number, withMargin: boolean, land: (to: number) => void) {
  const y0 = ev.clientY, id = ev.pointerId, mine = units[i], all = units.flat();
  let s0 = list.scrollTop;
  let on = false, to = i, lastY = y0;
  let rects: { top: number; bottom: number }[] = [], lift = 0;
  const dy = () => lastY - y0 + (list.scrollTop - s0);
  const each = (u: HTMLElement[], f: (el: HTMLElement) => void) => u.forEach(f);
  /* where it would land, and the others moved out of its way */
  const place = () => {
    const d = dy(), r = rects[i], top = r.top + d, bottom = r.bottom + d;
    to = i;
    for (let j = i + 1; j < units.length; j++) if (bottom > (rects[j].top + rects[j].bottom) / 2) to = j;
    for (let j = i - 1; j >= 0; j--) if (top < (rects[j].top + rects[j].bottom) / 2) to = j;
    each(mine, (el) => (el.style.transform = `translateY(${d}px)`));
    units.forEach((u, j) => {
      if (j === i) return;
      const shift = to > i && j > i && j <= to ? -lift : to < i && j < i && j >= to ? lift : 0;
      each(u, (el) => (el.style.transform = shift ? `translateY(${shift}px)` : ""));
    });
  };
  /* near the list's top or bottom edge, it scrolls on its own while the pointer is held there */
  const edge = makeEdgeScroller(list, () => lastY, () => on, place);
  const begin = () => {
    on = true; s0 = list.scrollTop;
    rects = units.map((u) => {
      const a = u[0].getBoundingClientRect(), b = u[u.length - 1].getBoundingClientRect();
      return { top: a.top - (withMargin ? parseFloat(getComputedStyle(u[0]).marginTop) || 0 : 0), bottom: b.bottom };
    });
    const gap = i + 1 < units.length ? rects[i + 1].top - rects[i].bottom : rects[i].top - rects[i - 1].bottom;
    lift = rects[i].bottom - rects[i].top + Math.max(0, gap);
    try { list.setPointerCapture(id); } catch (e) {}
    document.body.classList.add("p-dragging");
    each(mine, (el) => el.classList.add("dragging"));
    const slide = reduced() ? "" : SLIDE;
    all.forEach((el) => { if (!mine.includes(el)) el.style.transition = slide; });
  };
  let moveRaf = 0;
  const move = (e: PointerEvent) => {
    if (e.pointerId !== id) return;
    lastY = e.clientY;
    if (!on) { if (Math.abs(lastY - y0) < START) return; begin(); }
    e.preventDefault();
    if (!moveRaf) moveRaf = requestAnimationFrame(() => { moveRaf = 0; if (on) place(); });
    edge.kick();
  };
  /* everything back where it was drawn, nothing slid */
  const clear = () => {
    all.forEach((el) => { el.style.transition = ""; el.style.transform = ""; });
    each(mine, (el) => el.classList.remove("dragging")); document.body.classList.remove("p-dragging");
  };
  const done = (keep: boolean) => {
    if (moveRaf) { cancelAnimationFrame(moveRaf); moveRaf = 0; }
    removeEventListener("pointermove", move, true); removeEventListener("pointerup", up, true); removeEventListener("pointercancel", cancel, true);
    removeEventListener("keydown", key, true); removeEventListener("blur", cancel);
    edge.stop();
    try { list.releasePointerCapture(id); } catch (e) {}
    if (!on) return;
    /* the click that ends a drag opens nothing; after Escape it comes when the button is let go */
    const swallow = (c: Event) => { c.stopPropagation(); c.preventDefault(); };
    const release = () => setTimeout(() => removeEventListener("click", swallow, true), 0);
    addEventListener("click", swallow, true);
    if (keep) release();
    else { const let_go = () => { removeEventListener("pointerup", let_go, true); release(); }; addEventListener("pointerup", let_go, true); setTimeout(let_go, 4000); }
    /* the list was drawn again meanwhile (a project came or went): nothing is saved */
    if (all.some((el) => !el.isConnected)) { clear(); return; }
    if (!keep || to === i) {
      if (reduced()) { clear(); return; }
      each(mine, (el) => { el.style.transition = SLIDE; el.style.transform = ""; });
      all.forEach((el) => { if (!mine.includes(el)) el.style.transform = ""; });
      setTimeout(clear, 170);
      return;
    }
    /* it settles into its new place, then the list is drawn in the new order and nothing needs moving */
    const r = rects, final = to > i ? r[to].bottom - r[i].bottom : r[to].top - r[i].top;
    const landed = () => { clear(); land(to); };
    if (reduced()) { landed(); return; }
    each(mine, (el) => { el.style.transition = SLIDE; el.style.transform = `translateY(${final}px)`; });
    setTimeout(landed, 170);
  };
  const up = (e: PointerEvent) => { if (e.pointerId === id) done(true); };
  const cancel = () => done(false);
  const key = (e: KeyboardEvent) => { if (e.key === "Escape" && on) { e.preventDefault(); e.stopPropagation(); done(false); } };
  addEventListener("pointermove", move, true); addEventListener("pointerup", up, true); addEventListener("pointercancel", cancel, true);
  addEventListener("keydown", key, true); addEventListener("blur", cancel);
}

/* A chat's row dragged onto another project's row (or anywhere in that project's box, or No project) moves the chat
   there (moveChat.ts). Its name follows the pointer; the row it would land on lights up, and nothing lights where it
   can't go (another computer's project, or the one it is in). The list scrolls near its edges; Escape, the window
   losing focus or the pointer being taken away leave it where it was; a drag swallows the click that ends it. */
function dragChat(ev: PointerEvent, list: HTMLElement, row: HTMLElement, id: string) {
  const x0 = ev.clientX, y0 = ev.clientY, pid = ev.pointerId;
  let on = false, ghost: HTMLElement | null = null, over: HTMLElement | null = null, to: string | null = null, lastX = x0, lastY = y0;
  const mark = (el: HTMLElement | null) => { if (over === el) return; if (over) over.classList.remove("drop-on"); over = el; if (el) el.classList.add("drop-on"); };
  /* the project row under the pointer: a project's own row, or the row of the box the pointer is in */
  const aim = () => {
    const z = cssZoom();
    if (ghost) ghost.style.transform = `translate(${(lastX + 14) / z}px, ${(lastY + 10) / z}px)`;
    const hit = document.elementFromPoint(lastX, lastY), box = hit && hit.closest<HTMLElement>("#proj-list .pbox");
    const looseDrop = !box && hit ? hit.closest<HTMLElement>("#proj-list [data-drop-loose]") : null;
    const target = box ? box.querySelector<HTMLElement>(":scope > .proj[data-k]") : (looseDrop || (hit && hit.closest<HTMLElement>("#proj-list .proj[data-k]")));
    const targetKey = target ? (target === looseDrop ? (machineOf(id) ? "none:" + machineOf(id) : "none") : target.dataset.k || "") : "";
    to = target ? dropTarget(id, targetKey) : null;
    mark(to !== null ? target : null);
    if (ghost) ghost.classList.toggle("can", to !== null);
  };
  const edge = makeEdgeScroller(list, () => lastY, () => on, aim);
  const begin = () => {
    on = true;
    ghost = document.createElement("div");
    ghost.className = "chat-ghost";
    ghost.setAttribute("aria-hidden", "true");
    ghost.textContent = (row.querySelector("b") || row).textContent || "Chat";
    document.body.appendChild(ghost);
    document.body.classList.add("c-dragging");
    row.classList.add("dragging");
    try { list.setPointerCapture(pid); } catch (e) {}
  };
  let moveRaf = 0;
  const move = (e: PointerEvent) => {
    if (e.pointerId !== pid) return;
    lastX = e.clientX; lastY = e.clientY;
    if (!on) { if (Math.hypot(lastX - x0, lastY - y0) < START) return; begin(); }
    e.preventDefault();
    if (!moveRaf) moveRaf = requestAnimationFrame(() => { moveRaf = 0; if (on) aim(); });
    edge.kick();
  };
  const done = (keep: boolean) => {
    if (moveRaf) { cancelAnimationFrame(moveRaf); moveRaf = 0; }
    removeEventListener("pointermove", move, true); removeEventListener("pointerup", up, true); removeEventListener("pointercancel", cancel, true);
    removeEventListener("keydown", key, true); removeEventListener("blur", cancel);
    edge.stop();
    try { list.releasePointerCapture(pid); } catch (e) {}
    if (!on) return;
    const swallow = (c: Event) => { c.stopPropagation(); c.preventDefault(); };
    const release = () => setTimeout(() => removeEventListener("click", swallow, true), 0);
    addEventListener("click", swallow, true);
    if (keep) release();
    else { const let_go = () => { removeEventListener("pointerup", let_go, true); release(); }; addEventListener("pointerup", let_go, true); setTimeout(let_go, 4000); }
    if (ghost) ghost.remove();
    mark(null);
    row.classList.remove("dragging"); document.body.classList.remove("c-dragging");
    if (keep && to !== null) moveChat(id, to);
  };
  const up = (e: PointerEvent) => { if (e.pointerId === pid) done(true); };
  const cancel = () => done(false);
  const key = (e: KeyboardEvent) => { if (e.key === "Escape" && on) { e.preventDefault(); e.stopPropagation(); done(false); } };
  addEventListener("pointermove", move, true); addEventListener("pointerup", up, true); addEventListener("pointercancel", cancel, true);
  addEventListener("keydown", key, true); addEventListener("blur", cancel);
}

export function startDrag(ev: PointerEvent, list: HTMLElement) {
  if (ev.button !== 0 || ev.altKey || ev.ctrlKey || ev.metaKey || ev.shiftKey) return;
  const t = ev.target as Element;
  if (t.closest(".t3-xp-btn")) return;
  /* a chat's row: to another project (only when project rows are present in the sidebar) */
  const chat = t.closest<HTMLElement>(".s-chat > .s-row");
  if (chat) {
    if (!list.querySelector(".proj")) return;
    const k = chat.dataset.k || "";
    if (k.startsWith("c:")) dragChat(ev, list, chat, k.slice(2));
    return;
  }
  /* a box's heading: the whole box among the others */
  const cat = t.closest<HTMLElement>(".side-list > .p-cat");
  if (cat) {
    const groups = groupsOf(list), i = groups.findIndex((g) => g.els[0] === cat);
    if (groups.length < 2 || i < 0) return;
    dragAmong(ev, list, groups.map((g) => g.els), i, true, (to) => placeBox(groups.map((g) => g.key), groups[i].key, to));
    return;
  }
  const row = t.closest<HTMLElement>(".pbox > .proj");
  if (!row || t.closest(".p-more, .p-new, .p-fold, .need")) return;
  const box = row.parentElement as HTMLElement, c = box.dataset.cat || "";
  if (!c || !box.dataset.fold) return;
  const sibs = boxesOf(list, c), i = sibs.indexOf(box);
  if (sibs.length < 2 || i < 0) return;
  dragAmong(ev, list, sibs.map((b) => [b]), i, false, (to) => placeAt(c, sibs.map(keyOf), keyOf(box), to));
}

/* the row the keyboard was on, found again once the list is drawn in its new order (a moved row can lose it) */
function refocus(list: HTMLElement, k: string | undefined) {
  requestAnimationFrame(() => { const again = [...list.querySelectorAll<HTMLElement>("[data-k]")].find((n) => n.dataset.k === k); if (again && document.activeElement !== again) again.focus({ preventScroll: true }); if (again) again.scrollIntoView({ block: "nearest" }); });
}
/* Alt+↑ / Alt+↓ on a project's row: it moves one place in its box; on a box's heading, the box moves one place among
   the boxes. True when it was handled. */
export function keyMove(ev: KeyboardEvent, list: HTMLElement): boolean {
  if (!ev.altKey || ev.ctrlKey || ev.metaKey || (ev.key !== "ArrowUp" && ev.key !== "ArrowDown")) return false;
  const step = ev.key === "ArrowDown" ? 1 : -1, t = ev.target as Element;
  const cat = t.closest<HTMLElement>(".side-list > .p-cat");
  if (cat) {
    const keys = groupsOf(list).map((g) => g.key), i = keys.indexOf(cat.dataset.cat || ""), to = i + step;
    ev.preventDefault();
    if (i < 0 || to < 0 || to >= keys.length) return true;
    placeBox(keys, keys[i], to); refocus(list, cat.dataset.k);
    return true;
  }
  const row = t.closest<HTMLElement>(".pbox > .proj"), box = row && (row.parentElement as HTMLElement);
  if (!box || !box.dataset.cat || !box.dataset.fold) return false;
  const sibs = boxesOf(list, box.dataset.cat), i = sibs.indexOf(box), to = i + step;
  ev.preventDefault();
  if (to < 0 || to >= sibs.length) return true;
  placeAt(box.dataset.cat, sibs.map(keyOf), keyOf(box), to); refocus(list, row!.dataset.k);
  return true;
}
