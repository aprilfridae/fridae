import { useLayoutEffect, useRef, useState } from "preact/hooks";
import "./compact.css";
import { cell } from "../store";
import { halt, listen } from "../util";

/** The window has room for the desktop layout (layout.css): wider than 640 px, and not a phone's. On its side a phone is
 * wider than that, so there the screen's short side decides. index.html asks the same before the first paint. */
const roomy = () => document.body.offsetWidth > 640
  && !(matchMedia("(pointer: coarse)").matches && Math.min(screen.width, screen.height) <= 500);
export const desk = cell(typeof document !== "undefined" && document.documentElement.classList.contains("desk"));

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
      const wide = roomy(), stage = document.querySelector<HTMLElement>(".stage");
      root.classList.toggle("desk", wide);
      root.classList.toggle("short", wide && document.body.offsetHeight <= 480);
      if (desk.get() !== wide) desk.set(wide);
      // how far the 3D map reaches under the sidebar
      document.getElementById("allproj")?.style.setProperty("--lead", (wide && stage?.offsetLeft || 0) + "px");
      root.style.setProperty("--window-h", document.body.offsetHeight + "px");
      if (!compact) setOpen(false);
    };
    measure();
    const observer = new ResizeObserver(measure);
    for (const el of [document.body, document.getElementById("side")]) if (el) observer.observe(el);
    return () => { observer.disconnect(); root.classList.remove("desk", "short"); };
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
      halt(event);
      close();
    };
    const choose = (event: MouseEvent) => {
      const el = event.target;
      if (!(el instanceof Element) || !el.closest("#side, .modal > .st-nav")) return;
      if (el.closest(".s-more, .t3-xp-btn")) return;
      if (el.closest(destinations) || (event.shiftKey && el.closest("#t3-new-chat"))) close();
    };
    const offs = [listen(document, "keydown", key, true), listen(document, "click", choose, true)];
    return () => {
      panes.forEach(pane => pane.inert = false);
      document.body.classList.remove("nav-open");
      offs.forEach((off) => off());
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
