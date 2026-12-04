/* Reusable right-edge fold-away side drawer matching the Team board (app/board.ts + ui/index.html):
   collapsed it is the curved frosted-glass tab on the right edge (with an optional count bubble);
   pressed, the same outline and glass spring open into the panel with a spliced close tab on its left
   edge, and shrink back into the tab when closed. */
import type { ComponentChildren } from "preact";
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { STIFF, TAB_H, TAB_W } from "../chat/PullBar";
import { sideDrawerPaths } from "../chat/tab";
import "./side-drawer.css";

const FOOT_H = 64;
const FOOT_W = 16;
/* critically damped (matching chat/Sprout.tsx & app/board.ts): just as quick, without overshooting */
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
  /** Tooltip / aria-label for the collapsed tab */
  openTitle?: string;
  /** Tooltip / aria-label for the spliced close tab */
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
  const railRef = useRef<HTMLButtonElement>(null);
  const footRef = useRef<HTMLButtonElement>(null);
  const badgeRef = useRef<HTMLSpanElement>(null);

  const animateNextRef = useRef(false);
  const prevBadgeRef = useRef({ shown: false, text: "" });
  const spring = useRef({
    w: TAB_H,
    h: TAB_W,
    vw: 0,
    vh: 0,
    raf: 0,
    running: false,
    ready: false,
    open: false,
    arrived: false,
    side: 0,
    peak: width,
  });

  const want = () => {
    const aside = asideRef.current;
    const host = aside?.parentElement;
    const H = Math.max(TAB_W, (host && host.clientHeight) || 500);
    const bw = (host && host.clientWidth) || 900;
    const panelW = narrowRef.current
      ? Math.max(240, Math.min(300, Math.round(bw * 0.42)))
      : widthRef.current;
    const u = badgeRef.current;
    const badgeW = u && !u.hidden
      ? Math.max(16, Math.ceil(Math.max(u.offsetWidth, u.scrollWidth) || (u.textContent || "").length * 7 + 6))
      : 0;
    const tabW = badgeW ? Math.max(24, badgeW + 8) : TAB_H;
    const open = openRef.current;
    return { w: open ? panelW : tabW, h: open ? H : Math.min(TAB_W, H), open, panelW, tabW, H };
  };

  const draw = () => {
    const board = asideRef.current;
    if (!board || board.hidden) return;
    const t = want();
    const s = spring.current;
    board.style.setProperty("--bd-w", t.panelW + "px");
    if (t.open) s.peak = t.panelW;
    const dw = Math.max(TAB_H * 0.6, s.w);
    const dh = Math.max(TAB_W * 0.6, Math.min(t.H, s.h));
    if (t.open && !s.arrived) {
      const sd = Math.abs(dw - t.w) < 0.8 ? 0 : Math.sign(dw - t.w);
      if (sd === 0 || (s.side && sd !== s.side)) s.arrived = true;
      else s.side = sd;
    }
    const there = t.open && s.arrived;
    const k = there ? 1 : Math.max(0, Math.min(1, (dw - t.tabW) / Math.max(1, s.peak - t.tabW)));
    const f = Math.max(0, Math.min(1, (k - 0.6) / 0.4));
    const boxW = Math.ceil(dw + FOOT_W + 2);
    const p = sideDrawerPaths(dw, dh, t.H, boxW, { h: FOOT_H, w: FOOT_W, f });

    const colW = !t.open && k < 0.01 ? 0 : Math.round(Math.max(0, dw - t.tabW * (1 - k)));
    board.style.width = colW + "px";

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
      const op = there ? 1 : Math.max(0, Math.min((k - 0.55) / 0.45, t.open ? 1 - Math.max(0, dw - t.w) / 40 : 1));
      panel.style.left = "";
      panel.style.right = "0";
      panel.style.opacity = String(op);
      panel.style.pointerEvents = op > 0.2 ? "auto" : "none";
      panel.toggleAttribute("inert", !t.open);
    }

    const rail = railRef.current;
    if (rail) {
      const y0 = Math.max(0, (t.H - dh) / 2);
      rail.style.top = y0.toFixed(2) + "px";
      rail.style.width = dw.toFixed(2) + "px";
      rail.style.height = dh.toFixed(2) + "px";
      rail.style.opacity = String(Math.max(0, 1 - k * 2.5));
      const railGone = k > 0.05;
      rail.style.pointerEvents = railGone ? "none" : "";
      rail.toggleAttribute("inert", t.open);
    }

    const foot = footRef.current;
    if (foot) {
      foot.style.right = (dw - 0.5).toFixed(2) + "px";
      foot.style.top = ((t.H - FOOT_H) / 2).toFixed(2) + "px";
      foot.style.width = (FOOT_W * f).toFixed(2) + "px";
      foot.style.height = FOOT_H + "px";
      foot.style.opacity = String(Math.max(0, (f - 0.4) / 0.6));
      const hidden = f <= 0.6;
      foot.style.pointerEvents = hidden ? "none" : "auto";
      foot.tabIndex = hidden ? -1 : 0;
      foot.toggleAttribute("inert", hidden);
      foot.setAttribute("aria-hidden", hidden ? "true" : "false");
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
    if (flipped) {
      s.open = t.open;
      s.arrived = false;
      s.side = 0;
    }
    if (!animate && s.running && !flipped) return;
    if (!animate || !s.ready || prefersReducedMotion()) {
      cancelAnimationFrame(s.raf);
      s.running = false;
      s.w = t.w;
      s.h = t.h;
      s.vw = 0;
      s.vh = 0;
      s.ready = true;
      if (t.open) s.arrived = true;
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
        s.vw += (STIFF * (goal.w - s.w) - DAMP * s.vw) * dt;
        s.w += s.vw * dt;
        s.vh += (STIFF * (goal.h - s.h) - DAMP * s.vh) * dt;
        s.h += s.vh * dt;
      }
      const done =
        Math.abs(goal.w - s.w) < 0.3 && Math.abs(goal.h - s.h) < 0.3 &&
        Math.abs(s.vw) < 2 && Math.abs(s.vh) < 2;
      if (done) {
        s.w = goal.w;
        s.h = goal.h;
        s.vw = 0;
        s.vh = 0;
        if (goal.open) s.arrived = true;
      }
      draw();
      if (!done) s.raf = requestAnimationFrame(step);
      else s.running = false;
    };
    s.raf = requestAnimationFrame(step);
  };

  const setOpen = (on: boolean) => {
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
        const first = panel.querySelector<HTMLElement>(
          'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])'
        );
        first?.focus({ preventScroll: true });
      });
    } else {
      requestAnimationFrame(() => {
        const rail = railRef.current;
        if (!rail) return;
        rail.removeAttribute("inert");
        rail.focus({ preventScroll: true });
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
      setOpen(false);
    }
  };

  const railLabel = badge > 0 ? `${openTitle} (${badge})` : openTitle;

  return (
    <aside
      ref={asideRef}
      class={"board" + (narrow ? " narrow" : "") + (!isOpen ? " shut" : "") + (cls ? " " + cls : "")}
      aria-label={label}
      onKeyDown={onKeyDown}
    >
      <div class="bd-glass" ref={glassRef} aria-hidden="true" />
      <svg class="bd-edge" ref={edgeRef} aria-hidden="true">
        <path ref={pathRef} />
      </svg>
      <button
        type="button"
        class="bd-rail"
        ref={railRef}
        aria-expanded={isOpen ? "true" : "false"}
        aria-controls={panelId}
        aria-label={railLabel}
        title={railLabel}
        onClick={() => setOpen(true)}
      >
        <svg width="9" height="9" viewBox="0 0 9 9" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
          <path d="M5.5 2 3 4.5 5.5 7" />
        </svg>
        <span class="bd-unread" ref={badgeRef} hidden={!showBadge}>{badgeText}</span>
      </button>
      <button
        type="button"
        class="bd-foot"
        ref={footRef}
        tabIndex={-1}
        aria-hidden="true"
        aria-label={closeTitle}
        title={closeTitle}
        onClick={() => setOpen(false)}
      >
        <svg width="9" height="9" viewBox="0 0 9 9" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
          <path d="M3.5 2 6 4.5 3.5 7" />
        </svg>
      </button>
      <div class="bd-clip" ref={clipRef}>
        <div class="bd-panel sd-panel" ref={panelRef} id={panelId}>
          {children}
        </div>
      </div>
    </aside>
  );
}
