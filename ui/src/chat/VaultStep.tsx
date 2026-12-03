/* Choose your knowledge vault: Fridae's (its ~1,400 Roblox guides plus UI and coding notes) or the user's own (an empty
   Knowledge folder that fills with what they and their AIs save). Asked as the welcome card's first step, and above a
   new chat's start card on every new chat until it is chosen; Settings, Knowledge has the same switch (VaultChoice).
   The mode and the switch running come from GET /api/vault/mode, of this computer or of the computer the chat is on
   (ui/src/remote); a pick is POST /api/vault/mode {mode}. It is never decided for the user: until they pick, Fridae
   holds its copy and reads its guides from inside the app. */
import { useState } from "preact/hooks";
import { api } from "../api";
import { cell } from "../store";
import { at } from "../remote/route";

export type VaultMode = "fridae" | "own" | null;
export type VaultJob = { state: "idle" | "running" | "done" | "failed"; to?: VaultMode; done: number; total: number; failed: string[]; staged?: string; error?: string };
export type VaultState = { mode: VaultMode; job: VaultJob; err?: string };

/* by computer ("" for this one): undefined until read once, then the last answer */
const vaults = cell<Record<string, VaultState | undefined>>({});
const asked = new Set<string>(), timers: Record<string, any> = {};

export async function loadVault(m = ""): Promise<VaultState | undefined> {
  asked.add(m);
  let r: any = null;
  try { r = await api(at(m, "/api/vault/mode")); } catch (e) { r = null; }
  if (!r || !r.job || !("mode" in r)) return vaults.get()[m];
  const now: VaultState = { mode: r.mode === "fridae" || r.mode === "own" ? r.mode : null, job: r.job };
  vaults.set({ ...vaults.get(), [m]: now });
  /* a switch running: its progress is read again until it ends */
  clearTimeout(timers[m]);
  if (now.job.state === "running") timers[m] = setTimeout(() => loadVault(m), 700);
  return now;
}

/* The vault of a computer, read the first time it is asked for. */
export function useVault(m = ""): VaultState | undefined {
  const all = vaults.use();
  if (!asked.has(m)) loadVault(m);
  return all[m];
}

/* Start a switch on that computer. "" when it started, else what to say. */
export async function chooseVault(m: string, mode: "fridae" | "own"): Promise<string> {
  let r: any = null;
  try { r = await api(at(m, "/api/vault/mode"), { mode }); } catch (e) { r = null; }
  if (!r || !r.ok) return (r && r.error) || "Could not reach the app.";
  const cur = vaults.get()[m];
  /* the pick shows at once; the job's progress follows */
  vaults.set({ ...vaults.get(), [m]: { mode, job: r.job || (cur ? cur.job : { state: "running", done: 0, total: 0, failed: [] }) } });
  await loadVault(m);
  return "";
}

/* The line under the step's name once chosen. */
export function vaultLine(v: VaultState | undefined): string {
  if (!v || !v.mode) return "Where Fridae's AIs look things up, and where what they learn from you is kept.";
  const running = v.job.state === "running";
  if (v.mode === "own") return running ? "Starting your own vault…" : "Your own vault. It starts empty and fills with what you teach. You can switch in Settings, Knowledge.";
  return running ? "Fridae's vault. Its guides are being copied in." : "Fridae's vault. You can switch in Settings, Knowledge.";
}

const Book = () => <svg class="vo-i" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M4 5a2 2 0 012-2h13v16H6a2 2 0 00-2 2z" /><path d="M4 19V5" /></svg>;
const Seed = () => <svg class="vo-i" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 21v-8" /><path d="M12 13c0-4 3-7 8-7 0 4-3 7-8 7zM12 13C12 9.5 9.5 7 5 7c0 3.5 2.5 6 7 6" /></svg>;

/* The two choices. Both look alike: neither is picked for the user. */
export function VaultOptions({ m = "", busy, onPicked }: { m?: string; busy?: boolean; onPicked?: (err: string) => void }) {
  const pick = async (mode: "fridae" | "own") => { const err = await chooseVault(m, mode); if (onPicked) onPicked(err); };
  return (
    <div class="vchoice" role="group" aria-label="Choose your knowledge vault">
      <button class="vopt" disabled={busy} onClick={() => pick("fridae")}>
        <span class="vh"><Book />Use Fridae's vault</span>
        <small>About 1,400 Roblox guides plus UI and coding notes, checked by Fridae's maintainer. Grows with what you teach it.</small>
      </button>
      <button class="vopt" disabled={busy} onClick={() => pick("own")}>
        <span class="vh"><Seed />Start my own vault</span>
        <small>An empty Knowledge folder that fills only with what you and your AIs save. You can switch later in Settings.</small>
      </button>
    </div>
  );
}

/* Above a new chat's start card while the vault is not chosen (the welcome card asks it as its own first step). */
export function VaultStep({ m = "" }: { m?: string }) {
  const v = useVault(m), [msg, setMsg] = useState("");
  if (!v || v.mode) return null;
  return (
    <div class="ask start vstep" role="group" aria-labelledby={"vstep-h" + m}>
      <h4 id={"vstep-h" + m}>Choose your knowledge vault</h4>
      <p>Where Fridae's AIs look things up, and where what they learn from you is kept.</p>
      <VaultOptions m={m} onPicked={setMsg} />
      {msg && <p class="sub warn">{msg}</p>}
    </div>
  );
}
