/* Settings, Knowledge, Knowledge vault: "Which vault", Fridae's or the user's own (docs/superpowers/specs/
   2026-12-02-learning-loop-design.md, "Start my own vault"). Picking My own vault asks first in a dialog that counts
   what goes to the Trash (GET /api/vault/own-preview); Move them to the Trash starts the switch (POST /api/vault/mode),
   whose progress shows under the row while it runs (GET /api/vault/mode). A file that could not move is listed with a
   Reveal button; when the Trash could not take them, the row says where they are kept. Picking Fridae's vault switches
   back at once: its copy never writes over a file that is there. The Download / Pull newest row beside it shows only on
   Fridae's vault (`useVaultOwn`). */
import { useLayoutEffect, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { SettingsRow } from "../ui/SettingsRow";
import { Segmented } from "../ui/Segmented";
import { chooseVault, loadVault, useVault } from "../chat/VaultStep";
import "../chat/onboard.css";

/* Whether this computer keeps its own vault (the Download row hides then). A hook: call it while rendering. */
export function useVaultOwn(): boolean {
  const v = useVault("");
  return !!v && v.mode === "own";
}

const n = (x: unknown) => (Number(x) || 0).toLocaleString();

function Confirm({ on, close }: { on: boolean; close: () => void }) {
  const wrap = useRef<HTMLDivElement>(null);
  const [pv, setPv] = useState<any>(null), [busy, setBusy] = useState(false), [err, setErr] = useState("");
  useLayoutEffect(() => {
    if (!on) return;
    setPv(null); setErr(""); setBusy(false);
    api("/api/vault/own-preview").then((r) => setPv(r || {})).catch(() => setPv({}));
    const keep = document.getElementById("vm-keep"); if (keep) keep.focus();
  }, [on]);
  const shut = () => { if (!busy) close(); };
  const keys = (ev: KeyboardEvent) => {
    ev.stopPropagation();
    if (ev.key === "Escape") { ev.preventDefault(); shut(); return; }
    if (ev.key !== "Tab") return;
    const stops = [document.getElementById("vm-keep"), document.getElementById("vm-go")], i = stops.indexOf(document.activeElement as HTMLElement);
    ev.preventDefault(); stops[(i + 1) % stops.length]!.focus();
  };
  const go = async () => {
    setBusy(true); setErr("");
    const e = await chooseVault("", "own");
    setBusy(false);
    if (e) { setErr(e); return; }
    close();
  };
  const notes = Number(pv && pv.notes) || 0, skills = Number(pv && pv.skills) || 0, changed = Number(pv && pv.changed) || 0;
  /* the counts are in the tally below; the line says what happens to each kind */
  const say = !pv ? "Counting Fridae's notes and skills…"
    : "Fridae's notes and skills you haven't changed go to the Trash, where you can get them back. "
      + (changed ? (changed === 1 ? "The one you changed stays, now as yours. " : "The ones you changed stay, now as yours. ") : "")
      + "Your own notes stay, and Fridae's own team and instructions stay inside the app.";
  return (
    <div class="dlg-wrap" id="vm-dlg" ref={wrap} hidden={!on} onKeyDown={keys} onMouseDown={(ev) => { if (ev.target === wrap.current) shut(); }}>
      <div class="dlg" role="dialog" aria-modal="true" aria-labelledby="vm-dlg-h" aria-describedby="vm-dlg-say">
        <h2 id="vm-dlg-h">Start your own vault?</h2>
        <p class="sub" id="vm-dlg-say">{say}</p>
        {pv && <dl class="vm-tally">
          <div><dt>Fridae's notes going to the Trash</dt><dd>{n(notes)}</dd></div>
          <div><dt>Fridae's skills going to the Trash</dt><dd>{n(skills)}</dd></div>
          <div><dt>Ones you changed, staying as yours</dt><dd>{n(changed)}</dd></div>
        </dl>}
        <p class="rv-err" role="status">{err}</p>
        <div class="act"><button class="pill" id="vm-keep" disabled={busy} onClick={shut}>Keep Fridae's vault</button><button class="pill main" id="vm-go" disabled={busy || !pv} onClick={go}>{busy ? "Starting…" : "Move them to the Trash"}</button></div>
      </div>
    </div>
  );
}

export function VaultChoice() {
  const v = useVault(""), [asking, setAsking] = useState(false), [err, setErr] = useState("");
  const job = v && v.job, running = !!job && job.state === "running";
  const pick = async (mode: "fridae" | "own") => {
    if (!v || running || mode === v.mode) return;
    if (mode === "own") { setAsking(true); return; }
    setErr(await chooseVault("", "fridae"));
  };
  const desc = !v ? "" : v.mode === "own"
    ? "Your own vault: only what you and your AIs save. Fridae's own team and instructions still come with the app."
    : "Fridae's vault: about 1,400 Roblox guides plus UI and coding notes, checked by Fridae's maintainer. They come with the app; Pull newest gets the latest.";
  const toOwn = !!job && job.to === "own", failed = (job && job.failed) || [];
  const progress = running ? (toOwn ? "Moving Fridae's notes to the Trash… " + n(job!.done) + " of " + n(job!.total) : "Copying Fridae's notes and skills in…") : "";
  const pct = running && job!.total ? Math.min(100, Math.round((job!.done / job!.total) * 100)) : 0;
  const reveal = async (path: string, staged: boolean) => {
    let r: any = null;
    try { r = staged ? await api("/api/reveal", { path }) : await api("/api/vault/reveal", { path, which: "mine" }); } catch (e) { r = null; }
    if (!r || !r.ok) setErr((r && r.error) || "It could not be shown.");
  };
  return (
    <>
      <SettingsRow id="set-vault-which" find="vault own which fridae's my own" title="Which vault" desc={desc} descId="vm-desc"
        ctl={<Segmented label="Which vault" options={[{ value: "fridae", label: "Fridae's vault" }, { value: "own", label: "My own vault" }]} value={v ? v.mode : null} disabled={!v || running} busy={running} onPick={(m) => pick(m as "fridae" | "own")} />}
        after={<p class="sub sk-err" role="status">{err || (job && job.state !== "running" && !job.staged && job.error) || ""}</p>}>
        {!!v && !v.mode && <p class="sr-status">Not chosen yet: Fridae reads its guides from inside the app until you pick.</p>}
        {running && <p class="sr-status vm-moving" role="status"><span>{progress}</span>{toOwn && <span class="vm-bar" aria-hidden="true"><i style={{ width: pct + "%" }} /></span>}</p>}
        {job && job.staged && <p class="sr-status vm-kept">
          <span>The Trash could not take them, so they are kept in a hidden folder in Knowledge.</span>
          <button class="pill sm" onClick={() => reveal(job.staged!, true)}>Reveal</button>
        </p>}
        {failed.length > 0 && !running && <div class="vm-failed">
          <p class="sr-status">{failed.length === 1 ? "1 file could not move and stays where it was:" : n(failed.length) + " files could not move and stay where they were:"}</p>
          {failed.slice(0, 20).map((f) => <p class="sub vm-file"><span title={f}>{f}</span><button class="pill sm" onClick={() => reveal(f, false)}>Reveal</button></p>)}
          {failed.length > 20 && <p class="sub">and {n(failed.length - 20)} more.</p>}
        </div>}
      </SettingsRow>
      <Confirm on={asking} close={() => { setAsking(false); loadVault(""); }} />
    </>
  );
}
