/* Custom window title-bar drag handling (macOS & Windows) and Windows caption controls. */
import { useEffect, useState } from "preact/hooks";

const w = window as any;
export const framed = () => !!(w.__fridaeFrame && w.ipc?.postMessage);
const mac = () => w.__fridaeFrame === "mac";
/** The Mac app: the system's own window buttons sit in the page's top bar, at its left. */
export const macFrame = () => framed() && mac();
const send = (what: string) => { if (framed()) w.ipc.postMessage("win:" + what); };
const ACTIVE = "button, input, textarea, select, a, label, summary, [role=button], [role=tab], [contenteditable], .chip, .menu, .grip, .side-grip";

let maxed = !!w.__fridaeMax;
const subs = new Set<(m: boolean) => void>();
w.fridaeFull = (f: boolean) => { document.body.classList.toggle("win-full", f); };
w.fridaeMax = (m: boolean) => { maxed = m; document.body.classList.toggle("win-max", m); subs.forEach((f) => f(m)); };

export function setUpFrame() {
  if (!framed()) return;
  document.body.classList.add(mac() ? "mac-frame" : "framed");
  document.body.classList.toggle("win-max", maxed);
  document.addEventListener("mousedown", (e) => {
    if (e.button !== 0) return;
    const t = e.target as Element;
    if (!t.closest?.("[data-drag]") || t.closest(ACTIVE)) return;
    e.preventDefault();
    send(e.detail === 2 ? "max" : "drag");
  });
}

export function WindowBar() {
  const [max, setMax] = useState(maxed);
  useEffect(() => { subs.add(setMax); return () => { subs.delete(setMax); }; }, []);
  if (!framed() || mac()) return null;
  return (
    <>
      <div class="win-edge" aria-hidden="true" onMouseDown={(e) => { if (e.button === 0 && !max) { e.preventDefault(); send("resize-top"); } }} />
      <div class="win-ctl" role="group" aria-label="Window">
        <button class="win-b" aria-label="Minimise" title="Minimise" onClick={() => send("min")}>
          <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true"><path d="M0 5.5h10" stroke="currentColor" stroke-width="1" /></svg>
        </button>
        <button class="win-b" aria-label={max ? "Restore" : "Maximise"} title={max ? "Restore" : "Maximise"} onClick={() => send("max")}>
          {max
            ? <svg width="10" height="10" viewBox="0 0 10 10" fill="none" stroke="currentColor" stroke-width="1" aria-hidden="true"><path d="M2.5 2.5V.5h7v7h-2" /><rect x=".5" y="2.5" width="7" height="7" /></svg>
            : <svg width="10" height="10" viewBox="0 0 10 10" fill="none" stroke="currentColor" stroke-width="1" aria-hidden="true"><rect x=".5" y=".5" width="9" height="9" /></svg>}
        </button>
        <button class="win-b close" aria-label="Close" title="Close" onClick={() => send("close")}>
          <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true"><path d="M.5.5l9 9M9.5.5l-9 9" stroke="currentColor" stroke-width="1" /></svg>
        </button>
      </div>
    </>
  );
}
