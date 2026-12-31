/* What the user puts right on a Bot's computer: which sites it is signed in to, a browser that hangs, or a fresh start. */
import { useEffect, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { Dots } from "../ui/icons";
import { halt, listen, quiet } from "../util";
import { VIEWER, take, type Look } from "./state";

type Sites = { off: boolean; list: string[] } | null;

/** Where it is signed in, each with a way out. */
export function SignedIn({ chat, l }: { chat: string; l: Look }) {
  const [sites, setSites] = useState<Sites>(null), [busy, setBusy] = useState(""), [out, setOut] = useState<string[]>([]), [err, setErr] = useState("");
  const working = l.by === "bot" || l.by === "you";
  useEffect(() => {
    if (!l.on) { setSites(null); return; }
    let on = true;
    void api("/api/computer/sites?chat=" + encodeURIComponent(chat)).catch(() => null).then((r) => { if (on && r?.ok) { setOut([]); setSites({ off: !!r.off, list: Array.isArray(r.sites) ? r.sites : [] }); } });
    return () => { on = false; };
  }, [chat, l.on, working]);
  if (!sites?.list.length) return null;
  const leave = async (site: string) => {
    if (busy) return;
    setBusy(site); setErr("");
    const r = await quiet("/api/computer", { chat, viewer: VIEWER, action: "sign_out", site });
    setBusy("");
    if (r?.ok) { take(chat, r); setOut((o) => [...o, site]); } else setErr(r?.error || "The server didn't answer. Try again.");
  };
  return (
    <section aria-label="Signed in to">
      <h3>Signed in to</h3>
      <ul class="cp-list">{sites.list.map((s) => <li key={s}><b title={s}>{s}</b>{out.includes(s) ? <small role="status">Signed out</small> : <button type="button" class="linkish" disabled={!!busy} aria-label={`Sign out of ${s}`} onClick={() => void leave(s)}>{busy === s ? "Signing out…" : "Sign out"}</button>}</li>)}</ul>
      {err && <p class="cp-err" role="alert">{err}</p>}
    </section>
  );
}

export function Care({ chat, l, say }: { chat: string; l: Look; say: (why: string) => void }) {
  const [open, setOpen] = useState(false), [busy, setBusy] = useState(""), [sure, setSure] = useState(false);
  const root = useRef<HTMLDivElement>(null), button = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (!open) return;
    setSure(false);
    return listen(document, "pointerdown", (e: PointerEvent) => { if (!root.current?.contains(e.target as Node)) setOpen(false); }, true);
  }, [open]);
  useEffect(() => { if (open) root.current?.querySelector<HTMLElement>(".menu button:not(:disabled)")?.focus({ preventScroll: true }); }, [open]);
  const run = async (action: "restart" | "erase") => {
    if (busy) return;
    setBusy(action);
    const r = await quiet("/api/computer", { chat, viewer: VIEWER, action });
    setBusy("");
    if (!r?.ok) { setOpen(false); say(r?.error || "The server didn't answer. Try again."); return; }
    take(chat, r);
    setOpen(false); button.current?.focus();
  };
  const keys = (e: KeyboardEvent) => {
    if (e.key === "Escape") { halt(e); setOpen(false); button.current?.focus(); return; }
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
    halt(e);
    const all = [...root.current!.querySelectorAll<HTMLElement>(".menu button:not(:disabled)")], i = all.indexOf(document.activeElement as HTMLElement);
    all[(i + (e.key === "ArrowDown" ? 1 : all.length - 1)) % all.length]?.focus();
  };
  return (
    <div class="cp-care" ref={root} onKeyDown={open ? keys : undefined}>
      <button type="button" ref={button} class={"icon" + (open ? " on" : "")} aria-label="Restart or erase" title="Restart or erase" aria-haspopup="true" aria-expanded={open} onClick={() => setOpen(!open)}>{Dots}</button>
      <div class={"menu down cp-menu" + (open ? " on" : "")} role="group" aria-label={`${l.bot}'s computer`} inert={!open}>
        <button type="button" class="opt" disabled={!!busy || !l.on} onClick={() => void run("restart")}><span class="tick" /><span><b>{busy === "restart" ? "Restarting…" : "Restart it"}</b><small>Its pages and sign-ins stay.</small></span></button>
        {sure
          ? <div class="cp-sure" role="alertdialog" aria-label="Erase its computer?"><p>All its sign-ins and downloads go. This can't be undone.</p><button type="button" class="pill cp-erase" disabled={!!busy} ref={(el) => el?.focus()} onClick={() => void run("erase")}>{busy === "erase" ? "Erasing…" : "Erase it"}</button><button type="button" class="pill" disabled={!!busy} onClick={() => setSure(false)}>Keep it</button></div>
          : <button type="button" class="opt" disabled={!!busy} onClick={() => setSure(true)}><span class="tick" /><span><b>Erase it…</b><small>It starts over like a new one.</small></span></button>}
      </div>
    </div>
  );
}
