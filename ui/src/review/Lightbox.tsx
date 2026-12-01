/* A picture, large, over the page: from what waits for the user and from the chat's pictures. With several, the arrow keys go
   through them; Escape or a press anywhere closes it and the keyboard goes back to where it was. */
import { useEffect, useRef } from "preact/hooks";
import { store, useStore, type Light } from "../store";

export function zoom(src: string, list?: string[], from?: HTMLElement | null) {
  const all = list && list.length ? list : [src];
  store.set({ light: { list: all, at: Math.max(0, all.indexOf(src)), from: from || null } });
}
function close() {
  const l = store.get().light;
  if (!l) return;
  store.set({ light: null });
  if (l.from && l.from.isConnected) l.from.focus();
}

export function Lightbox() {
  const light = useStore((s) => s.light), last = useRef<Light | null>(null);
  const box = useRef<HTMLDivElement>(null);
  if (light) last.current = light;   /* the picture stays while the box fades out */
  /* it takes the keyboard when it opens (Tab stays on it, below), and gives it back on closing (close) */
  useEffect(() => { if (light && box.current) box.current.focus({ preventScroll: true }); }, [!!light]);
  useEffect(() => {
    /* in the capture phase, so these keys reach nothing under the picture */
    const onKey = (e: KeyboardEvent) => {
      const l = store.get().light;
      if (!l) return;
      if (e.key === "Tab") { e.preventDefault(); e.stopPropagation(); return; }   /* nothing under the picture can be reached */
      if (e.key === "ArrowRight" || e.key === "ArrowLeft") {
        e.preventDefault(); e.stopPropagation();
        if (l.list.length > 1) store.set({ light: { ...l, at: (l.at + (e.key === "ArrowRight" ? 1 : l.list.length - 1)) % l.list.length } });
      } else if (e.key === "Escape") { e.preventDefault(); e.stopImmediatePropagation(); close(); }
    };
    document.addEventListener("keydown", onKey, true);
    return () => document.removeEventListener("keydown", onKey, true);
  }, []);
  const l = last.current;
  return (
    <div class={"light" + (light ? " on" : "")} id="light" ref={box} tabIndex={-1} role="dialog" aria-modal="true" aria-label="Picture" onClick={close}>
      <img alt="" src={l ? l.list[l.at] : undefined} />
      <span>{l && l.list.length > 1 ? l.at + 1 + " of " + l.list.length : null}</span>
    </div>
  );
}
