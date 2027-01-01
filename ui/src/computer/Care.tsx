/* What the user puts right on a Bot's computer: which sites it is signed in to, a browser that hangs, or a fresh start. */
import { useEffect, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { Dots } from "../ui/icons";
import { halt, listen, quiet } from "../util";
import { VIEWER, take, type Look } from "./state";

type Sites = { off: boolean; list: string[] } | null;

export function Care({ chat, l, say }: { chat: string; l: Look; say: (why: string) => void }) {
  const [open, setOpen] = useState(false), [sites, setSites] = useState<Sites>(null), [busy, setBusy] = useState(""), [sure, setSure] = useState(false), [out, setOut] = useState<string[]>([]);
  const root = useRef<HTMLDivElement>(null), button = useRef<HTMLButtonElement>(null);
  const load = async () => {
    const r = await api("/api/computer/sites?chat=" + encodeURIComponent(chat)).catch(() => null);
    setSites({ off: !!r?.off, list: Array.isArray(r?.sites) ? r.sites : [] });
  };
  useEffect(() => {
    if (!open) return;
    setSure(false); setOut([]); setSites(null); void load();
    return listen(document, "pointerdown", (e: PointerEvent) => { if (!root.current?.contains(e.target as Node)) setOpen(false); }, true);
  }, [open]);
  useEffect(() => { if (open) root.current?.querySelector<HTMLElement>(".menu button:not(:disabled)")?.focus({ preventScroll: true }); }, [open, !!sites]);
  const run = async (action: "sign_out" | "restart" | "erase", site = "") => {
    if (busy) return;
    setBusy(site || action);
    const r = await quiet("/api/computer", { chat, viewer: VIEWER, action, site });
    setBusy("");
    if (!r?.ok) { setOpen(false); say(r?.error || "The server didn't answer. Try again."); return; }
    take(chat, r);
    if (site) setOut((o) => [...o, site]); else { setOpen(false); button.current?.focus(); }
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
      <button type="button" ref={button} class={"icon" + (open ? " on" : "")} aria-label="Sign-ins and restart" title="Sign-ins and restart" aria-haspopup="true" aria-expanded={open} onClick={() => setOpen(!open)}>{Dots}</button>
      <div class={"menu down cp-menu" + (open ? " on" : "")} role="group" aria-label={`${l.bot}'s computer`} inert={!open}>
        <h5>Signed in to</h5>
        {!sites ? <p class="cp-none">Looking…</p>
          : sites.off ? <p class="cp-none">It has to be on to tell.</p>
          : !sites.list.length ? <p class="cp-none">No site yet.</p>
          : <ul class="cp-sites">{sites.list.map((s) => (
              <li key={s}><span title={s}>{s}</span>{out.includes(s) ? <i role="status">Signed out</i> : <button type="button" class="linkish" disabled={!!busy} onClick={() => void run("sign_out", s)}>{busy === s ? "Signing out…" : "Sign out"}</button>}</li>
            ))}</ul>}
        <h5 class="rule">When something hangs</h5>
        <button type="button" class="opt" disabled={!!busy || !l.on} onClick={() => void run("restart")}><span class="tick" /><span><b>{busy === "restart" ? "Restarting…" : "Restart it"}</b><small>Its pages and sign-ins stay.</small></span></button>
        {sure
          ? <div class="cp-sure" role="alertdialog" aria-label="Erase its computer?"><p>All its sign-ins and downloads go. This can't be undone.</p><button type="button" class="pill cp-erase" disabled={!!busy} ref={(el) => el?.focus()} onClick={() => void run("erase")}>{busy === "erase" ? "Erasing…" : "Erase it"}</button><button type="button" class="pill" disabled={!!busy} onClick={() => setSure(false)}>Keep it</button></div>
          : <button type="button" class="opt" disabled={!!busy} onClick={() => setSure(true)}><span class="tick" /><span><b>Erase it…</b><small>It starts over like a new one.</small></span></button>}
      </div>
    </div>
  );
}
