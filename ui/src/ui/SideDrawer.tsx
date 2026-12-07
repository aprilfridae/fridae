/* Reusable right-edge sliding side drawer: full height at all times, sliding purely horizontally out
   from the right edge (zero vertical morphing) with a curved frosted-glass pull tab riding seamlessly
   along its left edge. */
import type { ComponentChildren } from "preact";
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { sideSlidePaths } from "../chat/tab";
import "./side-drawer.css";

const TAB_BASE_W = 16;
const TAB_SIDE_H = 84;
/* Smooth 120Hz exponential-free horizontal slide with zero trailing-frame hang */
const SLIDE_OPEN_MS = 260, SLIDE_CLOSE_MS = 220;
const easeSlide = (u: number) => (u >= 1 ? 1 : u <= 0 ? 0 : 1 - Math.pow(1 - u, 2.1));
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
  const metricsRef = useRef({ x: 0, tabW: TAB_BASE_W, open: false, panelW: width, H: 500, boxW: width + 52 });
  const boxDimRef = useRef({ w: 0, h: 0 });
  /* 1D horizontal ease: `x` is the exposed drawer width (0 = shut, panelW = open); height is always H. */
  const spring = useRef({
    x: 0,
    tw: TAB_BASE_W,
    fromX: 0,
    fromTw: TAB_BASE_W,
    toX: 0,
    toTw: TAB_BASE_W,
    t0: 0,
    dur: SLIDE_OPEN_MS,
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
    const boxW = Math.ceil(panelW + Math.max(tabW, TAB_BASE_W, 48) + 4);
    const m = { x: open ? panelW : 0, tabW, open, panelW, H, boxW };
    metricsRef.current = m;
    return m;
  };

  const draw = (t = metricsRef.current) => {
    const board = asideRef.current;
    if (!board || board.hidden) return;
    const s = spring.current;
    board.style.setProperty("--bd-w", t.panelW + "px");

    const dw = Math.max(0, Math.min(t.panelW, s.x));
    const tw = Math.max(TAB_BASE_W, s.tw);
    const k = t.panelW > 0 ? Math.max(0, Math.min(1, dw / t.panelW)) : 0;
    const boxW = Math.max(t.boxW, Math.ceil(dw + tw + 4));
    const p = sideSlidePaths(dw, t.H, boxW, tw, TAB_SIDE_H);

    board.style.width = dw.toFixed(2) + "px";

    const dimsChanged = boxDimRef.current.w !== boxW || boxDimRef.current.h !== t.H;
    const glass = glassRef.current;
    if (glass) {
      if (dimsChanged) glass.style.width = boxW + "px";
      const cut = `path('${p.fill}')`;
      glass.style.clipPath = cut;
      (glass.style as any).webkitClipPath = cut;
    }

    const edge = edgeRef.current;
    const path = pathRef.current;
    if (edge && path) {
      if (dimsChanged) {
        edge.setAttribute("width", String(boxW));
        edge.setAttribute("height", String(t.H));
        edge.setAttribute("viewBox", `0 0 ${boxW} ${t.H}`);
      }
      path.setAttribute("d", p.line);
    }

    const clip = clipRef.current;
    if (clip) {
      if (dimsChanged) clip.style.width = boxW + "px";
      const cut = `path('${p.fill}')`;
      clip.style.clipPath = cut;
      (clip.style as any).webkitClipPath = cut;
    }
    if (dimsChanged) boxDimRef.current = { w: boxW, h: t.H };

    const panel = panelRef.current;
    if (panel) {
      /* Pure horizontal slide: panel rides directly with the drawer edge from right -> left */
      const shift = Math.max(0, t.panelW - dw);
      panel.style.left = "";
      panel.style.right = "0";
      panel.style.transform = `translate3d(${shift.toFixed(2)}px, 0, 0)`;
      panel.style.opacity = dw <= 0.25 ? "0" : dw >= 12 ? "1" : (dw / 12).toFixed(3);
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

    if (!animate && s.running && !flipped) {
      s.toX = t.x;
      s.toTw = t.tabW;
      return;
    }
    if (!animate || !s.ready || prefersReducedMotion()) {
      cancelAnimationFrame(s.raf);
      s.running = false;
      s.x = t.x;
      s.tw = t.tabW;
      s.fromX = t.x;
      s.fromTw = t.tabW;
      s.toX = t.x;
      s.toTw = t.tabW;
      s.ready = true;
      draw(t);
      return;
    }
    s.fromX = s.x;
    s.fromTw = s.tw;
    s.toX = t.x;
    s.toTw = t.tabW;
    s.t0 = performance.now();
    const frac = t.panelW > 0 ? Math.abs(t.x - s.x) / t.panelW : 1;
    s.dur = Math.max(110, Math.round((t.open ? SLIDE_OPEN_MS : SLIDE_CLOSE_MS) * Math.max(0.4, frac)));
    if (s.running) return;
    s.running = true;
    const step = (now: number) => {
      s.raf = 0;
      const goal = metricsRef.current;
      const u = Math.max(0, Math.min(1, (now - s.t0) / Math.max(1, s.dur)));
      const e = easeSlide(u);
      s.x = s.fromX + (s.toX - s.fromX) * e;
      s.tw = s.fromTw + (s.toTw - s.fromTw) * e;
      const done = u >= 1;
      if (done) {
        s.x = s.toX;
        s.tw = s.toTw;
      }
      draw(goal);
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
