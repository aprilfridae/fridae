/* Full-screen image lightbox with arrow-key cycling and focus restoration. */
import { useEffect, useRef, useState } from "preact/hooks";
import { X } from "../ui/icons";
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
  const light = useStore((s) => s.light), last = useRef<Light | null>(null), dismiss = useRef<HTMLButtonElement>(null);
  const [kept, setKept] = useState(false);
  if (light) { last.current = light; if (!kept) setKept(true); }
  useEffect(() => {
    if (light) {
      dismiss.current?.focus({ preventScroll: true });
      return;
    }
    if (!kept) return;
    const t = window.setTimeout(() => { last.current = null; setKept(false); }, 220);
    return () => clearTimeout(t);
  }, [!!light, kept]);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const l = store.get().light;
      if (!l) return;
      if (e.key === "Tab") {
        e.preventDefault(); e.stopPropagation();
        const save = dismiss.current?.parentElement?.querySelector<HTMLAnchorElement>("a[download]");
        (document.activeElement === dismiss.current && save ? save : dismiss.current)?.focus();
        return;
      }
      if (e.key === "ArrowRight" || e.key === "ArrowLeft") {
        e.preventDefault(); e.stopPropagation();
        if (l.list.length > 1) store.set({ light: { ...l, at: (l.at + (e.key === "ArrowRight" ? 1 : l.list.length - 1)) % l.list.length } });
      } else if (e.key === "Escape") { e.preventDefault(); e.stopImmediatePropagation(); close(); }
    };
    document.addEventListener("keydown", onKey, true);
    return () => document.removeEventListener("keydown", onKey, true);
  }, []);
  const l = light || (kept ? last.current : null);
  const src = l?.list[l.at] || "";
  const downloadable = /^(?:https?:\/\/[^/]+)?\/(?:m\/[^/]+\/)?(?:img|att)\//.test(src) && new URL(src, location.href).origin === location.origin;
  return (
    <div class={"light" + (light ? " on" : "")} id="light" aria-hidden={!light} inert={!light} role="dialog" aria-modal="true" aria-label="Picture" onClick={close}>
      {light && downloadable && <a class="icon" style={{right: "52px"}} href={src} download="" aria-label="Download image" title="Download image"
        onClick={e => e.stopPropagation()}><svg width="17" height="17" viewBox="0 0 24 24" fill="currentColor"><path d="M10 2H14V10H19L12 17L5 10H10ZM3 15H6V19H18V15H21V20Q21 22 19 22H5Q3 22 3 20Z"/></svg></a>}
      {light && <button class="icon" type="button" ref={dismiss} aria-label="Close picture" title="Close picture (Esc)">{X}</button>}
      {l && <img alt="" src={l.list[l.at]} />}
      <span aria-live="polite">{l && l.list.length > 1 ? `${l.at + 1} of ${l.list.length}` : null}</span>
    </div>
  );
}
