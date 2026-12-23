import { useLayoutEffect, useRef, useState } from "preact/hooks";
import "./compact.css";

// The dock stays in #side while Settings, Usage and Agents supply their own nav.
const destinations = [
  ".foot-seg button", "#b-conn", ".st-menu button", ".s-row", ".t3-empty button",
  ".pm-row", "#t3-all-projs", "#t3-add-proj", ".nc-proj-pill", "[data-open-main]", ".agp-agent-btn",
  ".agp-chat-btn", ".agp-dir-pin", ".agp-chat-add", ".agp-chat-empty", "#agp-add-agent",
].join(",");

export function CompactNav() {
  const [open, setOpen] = useState(false);
  const toggle = useRef<HTMLButtonElement>(null);
  useLayoutEffect(() => {
    // In the web app, text scaling uses CSS zoom. Media queries miss that change.
    const root = document.documentElement;
    const measure = () => {
      const compact = document.body.offsetWidth <= 640;
      root.classList.toggle("compact-nav", compact);
      // the two size classes layout.css lays every screen out by
      root.dataset.w = compact ? "compact" : "regular";
      root.dataset.h = document.body.offsetHeight <= 480 ? "compact" : "regular";
      // how far the 3D map reaches under the sidebar
      document.getElementById("allproj")?.style.setProperty("--lead", (compact ? 0 : document.querySelector<HTMLElement>(".stage")?.offsetLeft ?? 0) + "px");
      root.style.setProperty("--window-h", document.body.offsetHeight + "px");
      if (!compact) setOpen(false);
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(document.body);
    const side = document.getElementById("side");
    if (side) observer.observe(side);
    return () => observer.disconnect();
  }, []);
  useLayoutEffect(() => {
    if (!open) return;
    document.body.classList.add("nav-open");
    const panes = [...document.querySelectorAll<HTMLElement>(".stage:not([inert]), .modal > .st-main:not([inert])")];
    panes.forEach(pane => pane.inert = true);
    const selected = Array.from(document.querySelectorAll<HTMLElement>(
      ".modal > .st-nav button.on, #side .st-menu button.on, #side .t3-card.on, #b-chat"
    )).find(el => !el.closest("[inert]") && getComputedStyle(el).visibility === "visible");
    selected?.focus({ preventScroll: true });
    const close = () => {
      setOpen(false);
      toggle.current?.focus({ preventScroll: true });
    };
    const key = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      if (document.querySelector(".menu.on, .sb-morph.open")) return;
      if (event.target instanceof Element && event.target.closest(".sf-nav")?.querySelector<HTMLInputElement>(".sb-search input")?.value) return;
      event.preventDefault();
      event.stopPropagation();
      close();
    };
    const choose = (event: MouseEvent) => {
      const el = event.target;
      if (!(el instanceof Element) || !el.closest("#side, .modal > .st-nav")) return;
      if (el.closest(".s-more, .t3-xp-btn")) return;
      if (el.closest(destinations) || (event.shiftKey && el.closest("#t3-new-chat"))) close();
    };
    document.addEventListener("keydown", key, true);
    document.addEventListener("click", choose, true);
    return () => {
      panes.forEach(pane => pane.inert = false);
      document.body.classList.remove("nav-open");
      document.removeEventListener("keydown", key, true);
      document.removeEventListener("click", choose, true);
    };
  }, [open]);
  return <>
    <button type="button" ref={toggle} id="nav-toggle" class="icon" aria-label={open ? "Close navigation" : "Open navigation"}
      aria-expanded={open} onClick={() => setOpen(!open)}>
      <svg width="18" height="18" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.4" aria-hidden="true">
        <rect x="1.5" y="3" width="17" height="14" rx="3"/><path d="M7 3v14"/>
      </svg>
    </button>
    {open && <div class="nav-shade" onClick={() => { setOpen(false); toggle.current?.focus(); }} />}
  </>;
}
