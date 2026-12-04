/* Settings › Knowledge › Learning: whether Fridae learns from your chats, whether it saves right away or asks first,
   which model reviews for each installed AI (its smaller one unless chosen), what waits for your OK, and how it
   decides. Saved through /api/learning/settings; the waiting list is /api/learning/pending and /api/learning/decide
   (app-rs/src/server.rs, learning loop routes). */
import { useEffect } from "preact/hooks";
import { api } from "../api";
import { cell } from "../store";
import { post } from "../util";
import { Group } from "../ui/Group";
import { SettingsRow } from "../ui/SettingsRow";
import { Segmented } from "../ui/Segmented";
import { Switch } from "../ui/Switch";
import { More } from "../ui/More";
import { resolvePage, whenOpened } from "./state";
import "./learning.css";

type Ai = { id: string; name: string; installed?: boolean; models?: [string, string][] };
type Pending = { id: string; kind: string; title?: string; summary?: string; because?: string; flag?: string; chat?: string; review?: string; at?: number };
type State = { set: any; ais: Ai[]; pending: Pending[]; busy: string; err: string; synthBusy?: boolean; synthMsg?: string; synthPatterns?: { target: string; text: string; confidence?: string }[] };

const KIND: Record<string, string> = { note: "Note", rule: "Rule", profile: "About you", skill_patch: "Skill fix", skill_new: "New skill" };
/* the reviewer's flag as the chip says it: 'May contradict “Keep the test server warm”' */
const flagWords = (f: string) => f.startsWith("may contradict ") ? "May contradict “" + f.slice(15) + "”" : f;
const ln = cell<State>({ set: null, ais: [], pending: [], busy: "", err: "" });
const put = (p: Partial<State>) => ln.set({ ...ln.get(), ...p });

async function load() {
  const [s, x, p] = await Promise.all([
    api("/api/learning/settings").catch(() => null),
    api("/api/experts", {}).catch(() => null),
    api("/api/learning/pending").catch(() => null),
  ]);
  put({ set: s || ln.get().set, ais: (x && x.list && x.list.ais) || ln.get().ais, pending: (p && p.items) || [] });
}
whenOpened((page) => { if (resolvePage(page) === "memory") load(); });

async function save(body: Record<string, unknown>) {
  put({ err: "" });
  const r = await post("/api/learning/settings", body);
  if (!r || r.ok === false) { put({ err: (r && (r.error || r.why)) || "That could not be saved." }); return; }
  put({ set: { ...(ln.get().set || {}), ...r } });
}
/* one waiting item, or every one of them: saved or skipped, then the list read again */
async function decide(items: Pending[], action: "save" | "skip") {
  const st = ln.get();
  if (st.busy || !items.length) return;
  put({ busy: items.length > 1 ? "all" : items[0].id, err: "" });
  let failed = "";
  for (const it of items) {
    const r = await api("/api/learning/decide", { id: it.id, action, chat: it.chat, review: it.review, item: it.id }).catch(() => null);
    if (!r || !r.ok) failed = (r && (r.why || r.error)) || "That didn't work. Try again.";
  }
  const p = await api("/api/learning/pending").catch(() => null);
  put({ busy: "", err: failed, pending: (p && p.items) || ln.get().pending.filter((x) => !items.includes(x)) });
}

/* one picker per installed AI: "Its smaller model (Sonnet)" first, then each model the AI offers */
function ModelRow({ ai, chosen, dflt }: { ai: Ai; chosen: string; dflt: string }) {
  const models = ai.models || [], dn = (models.find((m) => m[0] === dflt) || [])[1] || dflt;
  const all: [string, string][] = [["", dn ? "Its smaller model (" + dn + ")" : "Its smaller model"] as [string, string]].concat(models)
    .concat(chosen && !models.some((m) => m[0] === chosen) ? [[chosen, chosen + " (not offered now)"]] : []);
  const pick = (v: string) => {
    const now = { ...((ln.get().set || {}).learning_models || {}) };
    if (v) now[ai.id] = v; else delete now[ai.id];
    save({ learning_models: now });
  };
  return (
    <div class="ln-model">
      <label for={"ln-m-" + ai.id}>{ai.name}</label>
      <select class="r-sel" id={"ln-m-" + ai.id} value={chosen} onChange={(e) => pick((e.target as HTMLSelectElement).value)}>
        {all.map(([id, name]) => <option value={id}>{name}</option>)}
      </select>
    </div>
  );
}

async function runSynthesis() {
  if (ln.get().synthBusy) return;
  put({ synthBusy: true, synthMsg: "", err: "" });
  try {
    const r = await post("/api/learning/synthesize", {});
    if (!r || !r.ok) {
      put({ synthBusy: false, err: (r && r.error) || "Pattern synthesis did not finish." });
      return;
    }
    const patterns = Array.isArray(r.patterns) ? r.patterns : [];
    put({
      synthBusy: false,
      synthPatterns: patterns,
      synthMsg: patterns.length ? `Found ${patterns.length} recurring pattern${patterns.length === 1 ? "" : "s"}.` : "No new cross-session patterns found yet.",
    });
  } catch {
    put({ synthBusy: false, err: "Could not reach the app." });
  }
}

export function Learning() {
  const st = ln.use();
  useEffect(() => { if (!st.set) load(); }, []);
  const s = st.set || {}, on = s.learning !== "off", ask = s.learning_save === "ask";
  const ais = st.ais.filter((a) => a.installed && a.id !== "chatgpt"), chosen = s.learning_models || {}, defaults = s.defaults || {};
  const waiting = on && ask && st.pending.length > 0;
  return (
    <Group id="set-learning" find="learn reviewer memory" title="Learning">
      <SettingsRow id="ln-on" title="Learn from my chats"
        desc="Now and then a smaller model reads what you said in a chat and keeps the corrections worth remembering as notes, rules or skill fixes. You can undo each one under the reply it came from."
        ctl={<Switch id="ln-switch" label="Learn from my chats" on={on} onChange={(v) => save({ learning: v ? "on" : "off" })} />}
        more={<>
          <p>Fridae looks back after every 10 of your messages or 25 steps, right before a chat compacts, after verified autonomous task runs (distilling reusable skills from complex trajectories), or when you type <code>/learn</code>.</p>
          <p>Every item is scanned for secrets, prompt injection, and unsafe commands before saving, tracks skill success/failure outcomes for self-refinement, and can be undone anytime.</p>
        </>} />
      <SettingsRow id="ln-save" hidden={!on} title="When something is learned" desc="Save it straight away with an Undo, or wait for your OK under the reply and here."
        ctl={<Segmented label="When something is learned" options={[{ value: "now", label: "Save right away" }, { value: "ask", label: "Ask me first" }]}
          value={st.set ? (ask ? "ask" : "now") : null} onPick={(v) => save({ learning_save: v })} />} />
      <SettingsRow id="ln-models" cls="ln-models-row" hidden={!on || !ais.length} title="Reviewer model"
        desc="The model that reviews a chat, for each AI you have. A ChatGPT chat is reviewed by your default AI."
        after={<div class="ln-models">{ais.map((a) => <ModelRow key={a.id} ai={a} chosen={String(chosen[a.id] || "")} dflt={String(defaults[a.id] || "")} />)}</div>} />
      <SettingsRow id="ln-synth" hidden={!on} find="pattern synthesis dialectic honcho user model trajectory" title="Cross-session pattern synthesis"
        desc="Review recent corrections and change history to surface recurring working-style patterns for About you and your always-on agents."
        ctl={<button type="button" class="pill sm" id="b-ln-synth" disabled={!!st.synthBusy} onClick={runSynthesis}>{st.synthBusy ? "Synthesizing…" : "Synthesize now"}</button>}
        after={(st.synthMsg || (st.synthPatterns && st.synthPatterns.length > 0)) ? (
          <div class="ln-synth-out">
            {st.synthMsg && <p class="sub">{st.synthMsg}</p>}
            {st.synthPatterns && st.synthPatterns.length > 0 && (
              <ul class="ln-list">
                {st.synthPatterns.map((p, i) => (
                  <li class="ln-item" key={i}>
                    <div class="ln-text"><b><span class="k">{p.target === "about_you" ? "About you" : p.target}</span>{p.text}</b></div>
                  </li>
                ))}
              </ul>
            )}
          </div>
        ) : undefined} />
      {waiting && (
        <div class="sr ln-wait" id="ln-wait">
          <div class="ln-wait-head">
            <h3>Waiting for your OK <span class="ln-n">{st.pending.length}</span></h3>
            <div class="ln-acts">
              <button class="pill sm" disabled={!!st.busy} onClick={() => decide(st.pending, "skip")}>Skip all</button>
              <button class="pill sm main" disabled={!!st.busy} onClick={() => decide(st.pending, "save")}>Save all</button>
            </div>
          </div>
          <ul class="ln-list">
            {st.pending.map((it) => (
              <li class="ln-item" key={it.id}>
                <div class="ln-text">
                  <b><span class="k">{KIND[it.kind] || "Learned"}</span>{it.title || it.summary}</b>
                  {it.because && <q>{it.because}</q>}
                  {it.flag && <span class="ln-flag">{flagWords(it.flag)}</span>}
                </div>
                <div class="ln-acts">
                  <button class="pill sm" disabled={!!st.busy} onClick={() => decide([it], "skip")}>Skip</button>
                  <button class="pill sm" disabled={!!st.busy} onClick={() => decide([it], "save")}>Save</button>
                </div>
              </li>
            ))}
          </ul>
          <p class="ln-note">Anything left here for 30 days is dropped.</p>
        </div>
      )}
      <div class="sr" hidden={!st.err}><p class="sub sk-err" role="status">{st.err}</p></div>
    </Group>
  );
}
