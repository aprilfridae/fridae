/* Reusable right-edge sliding side drawer: full height at all times, sliding purely horizontally out
   from the right edge (zero vertical morphing) with a curved frosted-glass pull tab riding seamlessly
   along its left edge. */
import type { ComponentChildren } from "preact";
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { STIFF } from "../chat/PullBar";
import { sideSlidePaths } from "../chat/tab";
import "./side-drawer.css";

const TAB_BASE_W = 16;
const TAB_SIDE_H = 84;
/* critically damped (matching chat/Sprout.tsx): quick horizontal slide without overshoot */
const DAMP = 2 * Math.sqrt(STIFF);
const prefersReducedMotion = () =>
  typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;

export type SideDrawerProps = {
  /** localStorage key storing "1" when shut, "0" when open */
  storageKey: string;
  /** Default open state when nothing is in localStorage (default: false) */
  defaultOpen?: boolean;
  /** Expanded width in px on wide viewports (default: 340, matching Team board) */
  width?: number;
  /** Optional count badge shown on the collapsed tab (like .bd-unread) */
  badge?: number;
  /** Accessible landmark label for the aside */
  label: string;
  /** Tooltip / aria-label for the tab when closed */
  openTitle?: string;
  /** Tooltip / aria-label for the tab when open */
  closeTitle?: string;
  /** Optional id for the panel (used by aria-controls) */
  panelId?: string;
  /** Extra class on the aside */
  cls?: string;
  children: ComponentChildren;
};

export function SideDrawer({
  storageKey,
  defaultOpen = false,
  width = 340,
  badge = 0,
  label,
  openTitle = "Show panel",
  closeTitle = "Hide panel",
  panelId,
  cls,
  children,
}: SideDrawerProps) {
  const [shut, setShut] = useState<boolean>(() => {
    try {
      const v = localStorage.getItem(storageKey);
      if (v === "1") return true;
      if (v === "0") return false;
    } catch {}
    return !defaultOpen;
  });
  const [narrow, setNarrow] = useState(false);
  const [narrowOpen, setNarrowOpen] = useState(false);

  const isOpen = narrow ? narrowOpen : !shut;
  const openRef = useRef(isOpen);
  openRef.current = isOpen;
  const narrowRef = useRef(narrow);
  narrowRef.current = narrow;
  const widthRef = useRef(width);
  widthRef.current = width;

  const asideRef = useRef<HTMLElement>(null);
  const glassRef = useRef<HTMLDivElement>(null);
  const edgeRef = useRef<SVGSVGElement>(null);
  const pathRef = useRef<SVGPathElement>(null);
  const clipRef = useRef<HTMLDivElement>(null);
  const panelRef = useRef<HTMLDivElement>(null);
  const tabRef = useRef<HTMLButtonElement>(null);
  const chevRef = useRef<SVGSVGElement>(null);
  const badgeRef = useRef<HTMLSpanElement>(null);

  const animateNextRef = useRef(false);
  const prevBadgeRef = useRef({ shown: false, text: "" });
  /* 1D horizontal spring: `x` is the exposed drawer width (0 = shut, panelW = open); height is always H. */
  const spring = useRef({
    x: 0,
    vx: 0,
    tw: TAB_BASE_W,
    vtw: 0,
    raf: 0,
    running: false,
    ready: false,
    open: false,
  });

  const want = () => {
    const aside = asideRef.current;
    const host = aside?.parentElement;
    const H = Math.max(TAB_SIDE_H, (aside && aside.clientHeight) || (host && host.clientHeight) || 500);
    const bw = (host && host.clientWidth) || 900;
    const panelW = narrowRef.current
      ? Math.max(240, Math.min(300, Math.round(bw * 0.42)))
      : widthRef.current;
    const open = openRef.current;
    const u = badgeRef.current;
    const badgeW = !open && u && !u.hidden
      ? Math.max(16, Math.ceil(Math.max(u.offsetWidth, u.scrollWidth) || (u.textContent || "").length * 7 + 6))
      : 0;
    const tabW = badgeW ? Math.max(24, badgeW + 8) : TAB_BASE_W;
    return { x: open ? panelW : 0, tabW, open, panelW, H };
  };

  const draw = () => {
    const board = asideRef.current;
    if (!board || board.hidden) return;
    const t = want();
    const s = spring.current;
    board.style.setProperty("--bd-w", t.panelW + "px");

    const dw = Math.max(0, Math.min(t.panelW, s.x));
    const tw = Math.max(TAB_BASE_W, s.tw);
    const k = t.panelW > 0 ? Math.max(0, Math.min(1, dw / t.panelW)) : 0;
    const boxW = Math.ceil(dw + tw + 2);
    const p = sideSlidePaths(dw, t.H, boxW, tw, TAB_SIDE_H);

    board.style.width = Math.round(dw) + "px";

    const glass = glassRef.current;
    if (glass) {
      glass.style.width = boxW + "px";
      glass.style.clipPath = `path('${p.fill}')`;
    }

    const edge = edgeRef.current;
    const path = pathRef.current;
    if (edge && path) {
      edge.setAttribute("width", String(boxW));
      edge.setAttribute("height", String(t.H));
      edge.setAttribute("viewBox", `0 0 ${boxW} ${t.H}`);
      path.setAttribute("d", p.line);
    }

    const clip = clipRef.current;
    if (clip) {
      clip.style.width = boxW + "px";
      clip.style.clipPath = `path('${p.fill}')`;
    }

    const panel = panelRef.current;
    if (panel) {
      /* Pure horizontal slide: panel rides directly with the drawer edge from right -> left */
      const shift = Math.max(0, t.panelW - dw);
      panel.style.left = "";
      panel.style.right = "0";
      panel.style.transform = `translate3d(${shift.toFixed(2)}px, 0, 0)`;
      panel.style.opacity = dw > 1 ? "1" : "0";
      panel.style.pointerEvents = t.open && k > 0.25 ? "auto" : "none";
      panel.toggleAttribute("inert", !t.open);
    }

    const tab = tabRef.current;
    if (tab) {
      const th = Math.min(t.H, TAB_SIDE_H);
      tab.style.right = dw.toFixed(2) + "px";
      tab.style.top = ((t.H - th) / 2).toFixed(2) + "px";
      tab.style.width = tw.toFixed(2) + "px";
      tab.style.height = th + "px";
    }

    const chev = chevRef.current;
    if (chev) {
      chev.style.transform = `rotate(${(k * 180).toFixed(1)}deg)`;
    }

    const badgeEl = badgeRef.current;
    if (badgeEl) {
      badgeEl.style.opacity = String(Math.max(0, 1 - k * 3));
    }
  };

  const sync = (animate: boolean) => {
    const board = asideRef.current;
    const s = spring.current;
    if (!board || board.hidden) {
      cancelAnimationFrame(s.raf);
      s.running = false;
      s.ready = false;
      return;
    }
    const t = want();
    board.style.setProperty("--bd-w", t.panelW + "px");
    const flipped = t.open !== s.open;
    if (flipped) s.open = t.open;

    if (!animate && s.running && !flipped) return;
    if (!animate || !s.ready || prefersReducedMotion()) {
      cancelAnimationFrame(s.raf);
      s.running = false;
      s.x = t.x;
      s.vx = 0;
      s.tw = t.tabW;
      s.vtw = 0;
      s.ready = true;
      draw();
      return;
    }
    if (s.running) return;
    s.running = true;
    let then = performance.now();
    const step = (now: number) => {
      let left = Math.min(1 / 30, Math.max(0, (now - then) / 1000));
      then = now;
      const goal = want();
      while (left > 0) {
        const dt = Math.min(0.004, left);
        left -= dt;
        s.vx += (STIFF * (goal.x - s.x) - DAMP * s.vx) * dt;
        s.x += s.vx * dt;
        s.vtw += (STIFF * (goal.tabW - s.tw) - DAMP * s.vtw) * dt;
        s.tw += s.vtw * dt;
      }
      const done =
        Math.abs(goal.x - s.x) < 0.3 &&
        Math.abs(s.vx) < 2 &&
        Math.abs(goal.tabW - s.tw) < 0.3 &&
        Math.abs(s.vtw) < 2;
      if (done) {
        s.x = goal.x;
        s.vx = 0;
        s.tw = goal.tabW;
        s.vtw = 0;
      }
      draw();
      if (!done) s.raf = requestAnimationFrame(step);
      else s.running = false;
    };
    s.raf = requestAnimationFrame(step);
  };

  const setOpen = (on: boolean, byKeyboard = false) => {
    animateNextRef.current = true;
    if (narrowRef.current) {
      setNarrowOpen(on);
    } else {
      setShut(!on);
      try { localStorage.setItem(storageKey, on ? "0" : "1"); } catch {}
    }
    if (on) {
      requestAnimationFrame(() => {
        const panel = panelRef.current;
        if (!panel) return;
        panel.removeAttribute("inert");
        if (byKeyboard) {
          const first = panel.querySelector<HTMLElement>(
            'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])'
          );
          first?.focus({ preventScroll: true });
        }
      });
    } else if (byKeyboard) {
      requestAnimationFrame(() => {
        tabRef.current?.focus({ preventScroll: true });
      });
    }
  };

  const showBadge = badge > 0 && !isOpen;
  const badgeText = badge > 99 ? "99+" : badge > 0 ? String(badge) : "";

  useLayoutEffect(() => {
    const badgeChanged =
      spring.current.ready &&
      !isOpen &&
      (prevBadgeRef.current.shown !== showBadge || (showBadge && prevBadgeRef.current.text !== badgeText));
    prevBadgeRef.current = { shown: showBadge, text: badgeText };
    const animate = animateNextRef.current || badgeChanged;
    animateNextRef.current = false;
    sync(animate);
  }, [isOpen, narrow, width, showBadge, badgeText]);

  useEffect(() => {
    const host = asideRef.current?.parentElement;
    if (!host) return;
    const check = () => {
      const w = host.offsetWidth;
      const n = w > 0 && w < 760;
      if (n !== narrowRef.current) {
        narrowRef.current = n;
        setNarrow(n);
        if (n) setNarrowOpen(false);
      } else if (spring.current.ready) {
        sync(false);
      }
    };
    const ro = new ResizeObserver(check);
    ro.observe(host);
    check();
    return () => {
      ro.disconnect();
      cancelAnimationFrame(spring.current.raf);
      spring.current.running = false;
      spring.current.ready = false;
    };
  }, []);

  const onKeyDown = (e: KeyboardEvent) => {
    if (e.key === "Escape" && openRef.current) {
      e.preventDefault();
      e.stopPropagation();
      setOpen(false, true);
    }
  };

  const tabLabel = isOpen
    ? closeTitle
    : badge > 0 ? `${openTitle} (${badge})` : openTitle;

  return (
    <aside
      ref={asideRef}
      class={"board sd-slide" + (narrow ? " narrow" : "") + (!isOpen ? " shut" : "") + (cls ? " " + cls : "")}
      aria-label={label}
      onKeyDown={onKeyDown}
    >
      <div class="bd-glass" ref={glassRef} aria-hidden="true" />
      <svg class="bd-edge" ref={edgeRef} aria-hidden="true">
        <path ref={pathRef} />
      </svg>
      <button
        type="button"
        class="bd-rail sd-tab"
        ref={tabRef}
        aria-expanded={isOpen ? "true" : "false"}
        aria-controls={panelId}
        aria-label={tabLabel}
        title={tabLabel}
        onClick={(e) => setOpen(!openRef.current, e.detail === 0)}
      >
        <svg ref={chevRef} width="9" height="9" viewBox="0 0 9 9" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
          <path d="M5.5 2 3 4.5 5.5 7" />
        </svg>
        <span class="bd-unread" ref={badgeRef} hidden={!showBadge}>{badgeText}</span>
      </button>
      <div class="bd-clip" ref={clipRef}>
        <div class="bd-panel sd-panel" ref={panelRef} id={panelId}>
          {children}
        </div>
      </div>
    </aside>
  );
}
