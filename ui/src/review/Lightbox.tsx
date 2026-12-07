/* Full-screen image lightbox with arrow-key cycling and focus restoration. */
import { useEffect, useRef } from "preact/hooks";
import { store, useStore, type Light } from "../store";

export function zoom(src: string, list?: string[], from?: HTMLElement | null) {
  const all = list?.length ? list : [src];
  store.set({ light: { list: all, at: Math.max(0, all.indexOf(src)), from: from || null } });
}
function close() {
  const l = store.get().light;
  if (!l) return;
  store.set({ light: null });
  if (l.from?.isConnected) l.from.focus();
}

export function Lightbox() {
  const light = useStore((s) => s.light), last = useRef<Light | null>(null), box = useRef<HTMLDivElement>(null);
  if (light) last.current = light;
  useEffect(() => { if (light) box.current?.focus({ preventScroll: true }); }, [!!light]);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const l = store.get().light;
      if (!l) return;
      if (e.key === "Tab") { e.preventDefault(); e.stopPropagation(); return; }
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
      <span>{l && l.list.length > 1 ? `${l.at + 1} of ${l.list.length}` : null}</span>
    </div>
  );
}
