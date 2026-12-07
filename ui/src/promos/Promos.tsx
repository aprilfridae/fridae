/* Promos tab: finished promo view, in-progress chat view, and New promo form (`promos` for fridae.promos). */
import { useRef, useState } from "preact/hooks";
import { api, withToken } from "../api";
import { host } from "../host";
import { store, useStore } from "../store";
import { isGame, baseName } from "../project/kind";
import { engineInstall, engineReady, engineKnown, loadEngine } from "./engine";
import { addPaths, chatKnown, chatState, form, lib, loadPromos, pickNow, prChats, prNote, promoLen, promoName, promoPick, promoProj, promoSrc, promoWhen, setChats, setForm, styleName, upsert, type Card } from "./lib";
import "./promos.css";

const X = <svg width="8" height="8" viewBox="0 0 9 9" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"><path d="M1.5 1.5l6 6M7.5 1.5l-6 6" /></svg>;
const CLIP = <svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M13.5 7.5l-5.3 5.3a3.2 3.2 0 0 1-4.5-4.5l5.6-5.6a2.1 2.1 0 0 1 3 3l-5.6 5.6a1 1 0 0 1-1.5-1.5l5-5" /></svg>;
const FILM = <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round" aria-hidden="true"><rect x="2.5" y="2.5" width="11" height="11" rx="2" /><path d="M5.5 2.5v11M10.5 2.5v11M2.5 6h3M2.5 10h3M10.5 6h3M10.5 10h3" /></svg>;
const onWindows = /Windows/.test(navigator.userAgent);
const Chip = ({ path, remove }: { path: string; remove(): void }) => <span class="pr-file" title={path}><span>{baseName(path)}</span><button aria-label={"Remove " + baseName(path)} onClick={remove}>{X}</button></span>;

function EngineRow() {
  const e = useStore((s) => s.engine);
  return (
    <div class={"eng-row compact" + (e?.ready ? " ready" : "")} id="pr-engine">
      <p class="sub eng-state" title={e?.title}>{e ? e.short : "Checking the promo engine..."}</p>
      <div class="act"><button class="pill sm eng-install" hidden={!e?.button} disabled={!!e?.running} onClick={() => engineInstall()}>{e?.button || "Install"}</button></div>
      <div class="eng-bar" hidden={!e || e.bar < 0}><i style={e && e.bar >= 0 ? `width: ${e.bar}%` : undefined} /></div>
      <pre class="eng-error">{e ? e.error : ""}</pre>
    </div>
  );
}

let styles: { name: string; about: string; url: string }[] | null = null, stylesBusy = false, stylesNote = "";
async function loadStyles() {
  if (styles || stylesBusy || !engineReady()) return;
  stylesBusy = true; stylesNote = "Making the style previews. The first time takes a minute or two."; form.poke();
  try {
    const r = await api("/api/promo-styles", {});
    if (r.ok) { styles = r.styles || []; stylesNote = ""; }
    else stylesNote = `Could not make the style previews: ${r.error || "unknown error"} You can still let the agent choose.`;
  } catch { stylesNote = "Could not make the style previews."; }
  stylesBusy = false; form.poke();
}

function Styles({ style }: { style: string }) {
  const tiles: [string, string, string, string][] = [["", "Let the agent choose", "It picks the style that suits your clips.", ""], ...(styles || []).map((x): [string, string, string, string] => [x.name, x.name, x.about, x.url])];
  return (
    <div class="pr-styles" id="pr-styles">
      {tiles.map(([name, label, about, url]) => (
        <button class="pr-style" data-style={name} aria-pressed={name === style ? "true" : "false"} onClick={() => setForm({ style: name })}>
          {url ? <img class="still" loading="lazy" alt="" src={withToken(url)} /> : <span class="still">Agent's choice</span>}
          <b>{name ? styleName(label) : label}</b><small>{about}</small>
        </button>
      ))}
    </div>
  );
}

function NewPromo() {
  const f = form.use(), cur = useStore((s) => s.nav.proj), projects = useStore((s) => s.projects); useStore((s) => s.engine);
  const [busy, setBusy] = useState(false);
  if (f.project === null || f.forProj !== cur) { f.project = cur || ""; f.forProj = cur; }
  if (f.project && !projects.some((x) => x.path === f.project)) f.project = "";
  if (cur) f.project = cur;
  const ready = engineReady(), brief = f.brief.trim(), n = f.clips.length;
  const why = !ready ? (engineKnown() ? "Install the promo engine first." : "Checking the promo engine...") : !n ? "Attach at least one clip." : !brief ? "Say what it should show." : "";
  const set = [f.music ? "music" : "", f.mute ? "game sound muted" : "", f.reference ? "a TikTok's style" : "", f.voice.trim() ? "voiceover" : ""].filter(Boolean);
  const pick = async (kind: string) => ((await api("/api/pick-files", { kind })).paths || []) as string[];
  const make = async () => {
    setBusy(true);
    let r: any; try { r = await api("/api/promo-start", { clips: f.clips, music: f.music || null, reference: f.reference || null, style: f.style, length: f.length, voice_text: f.voice.trim(), brief, project: f.project || null, mute_game_sound: f.mute }); } catch { r = { ok: false, error: "Could not reach the app." }; }
    setBusy(false);
    if (!r.ok) { prNote(r.error || "Could not start the promo."); return; }
    setChats([...prChats.get(), { agent: r.agent, title: "Promo: " + brief.split(/\s+/).slice(0, 5).join(" "), at: Date.now() }]);
    setForm({ clips: [], music: "", reference: "", brief: "", voice: "", mute: false });
    promoPick.set("chat:" + r.agent);
  };
  const said = n ? `${n} ${n === 1 ? "clip" : "clips"} attached` : "Attach the gameplay videos to make it from" + (onWindows ? "." : ", or drop them here.");
  return (
    <div class="pr-new">
      <h2>New promo</h2>
      <EngineRow />
      <div class={"pr-form" + (ready ? "" : " off")}>
        <div class="pr-field"><label class="pr-label" for="pr-brief">What should it show?</label>
          <div class="pr-compose" id="pr-form">
            <div class="pr-atts" id="pr-clips">{f.clips.map((c) => <span class="pr-chip" title={c}>{FILM}<span>{baseName(c)}</span><button aria-label={"Remove " + baseName(c)} onClick={() => setForm({ clips: form.get().clips.filter((x) => x !== c) })}>{X}</button></span>)}</div>
            <textarea class="pr-brief" id="pr-brief" rows={3} placeholder="e.g. the new boss fight and the shop" value={f.brief} onInput={(e) => setForm({ brief: (e.target as HTMLTextAreaElement).value })} />
            <div class="pr-cbar"><button class="pr-attach" id="pr-add-clips" onClick={async () => addPaths(await pick("clips"))}>{CLIP}Attach clips</button><span class="pr-clips-n" id="pr-clips-n" aria-live="polite">{said}</span></div>
            <div class="pr-dropover" aria-hidden="true"><span>{CLIP}Drop to attach these clips</span></div>
          </div></div>
        <div class="pr-field"><span class="pr-label">Style</span><Styles style={f.style} /><p class="sub" id="pr-styles-note">{stylesNote}</p></div>
        <div class="pr-field"><span class="pr-label">Length</span><div class="seg" id="pr-length">{[15, 30, 60].map((s) => <button class={s === f.length ? "on" : undefined} onClick={() => setForm({ length: s })}>{s + " s"}</button>)}</div></div>
        <details class="pr-more" id="pr-more">
          <summary><svg width="9" height="9" viewBox="0 0 9 9" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M3 1.5l3 3-3 3" /></svg>More options<span id="pr-more-n">{set.length ? " · " + set.join(", ") : ""}</span></summary>
          <div>
            <div class="pr-field"><span class="pr-label">Music</span>
              <div class="pr-files" id="pr-music">{f.music && <Chip path={f.music} remove={() => setForm({ music: "" })} />}</div>
              <div class="act"><button class="pill" id="pr-pick-music" onClick={async () => { const p = await pick("music"); if (p[0]) setForm({ music: p[0] }); }}>{f.music ? "Change music" : "Pick music"}</button><span class="sub" id="pr-no-music" hidden={!!f.music}>None. The game sound stays.</span></div>
              <label class="sub check-row"><input type="checkbox" id="pr-mute" checked={f.mute} onChange={(e) => setForm({ mute: (e.target as HTMLInputElement).checked })} /> Mute game sound (I'll add a TikTok sound)</label></div>
            <div class="pr-field"><span class="pr-label">In the style of a TikTok</span>
              <div class="pr-files" id="pr-ref">{f.reference && <Chip path={f.reference} remove={() => setForm({ reference: "" })} />}</div>
              <div class="act"><button class="pill" id="pr-pick-ref" title="TikTok links can't be used: save the video file first, then pick it here." onClick={async () => { const p = await pick("reference"); if (p[0]) setForm({ reference: p[0] }); }}>{f.reference ? "Change video" : "Pick saved video"}</button><span class="sub">Its pacing is copied, not its footage.</span></div></div>
            <div class="pr-field"><label class="pr-label" for="pr-voice">Voiceover script</label><textarea class="pr-text" id="pr-voice" rows={3} placeholder="Leave empty for no voice" title="The agent asks before making claims about your game." value={f.voice} onInput={(e) => setForm({ voice: (e.target as HTMLTextAreaElement).value })} /></div>
          </div>
        </details>
        <div class="pr-field" id="pr-proj-field" hidden={!!cur}><label class="pr-label" for="pr-proj">Project</label>
          <select class="r-sel" id="pr-proj" value={f.project || ""} onChange={(e) => { form.get().project = (e.target as HTMLSelectElement).value; }}>
            <option value="">No project</option>{projects.filter(isGame).map((x) => <option value={x.path}>{x.name}</option>)}
          </select></div>
        <div class="pr-go"><button class="pill main" id="pr-make" disabled={!!why || busy} onClick={make}>Make promo</button><span class="r-note" id="pr-why">{Date.now() < f.msgUntil ? f.msg : why}</span></div>
      </div>
    </div>
  );
}

const WORKING_NOTE = "It keeps working in a chat of its own while you do other things, and moves into the list's days when it is done.";
const about: Record<string, string> = {
  Working: WORKING_NOTE, Starting: WORKING_NOTE, "Needs you": "Its chat is waiting for an answer from you.",
  "Needs attention": "It stopped before a promo was made. Open its chat to see why.", Stopped: "It was stopped before a promo was made.",
  "Finished without a promo": "Its chat finished without making a promo. Open it to see why.", Closed: "Its chat is closed, so nothing is working on it now.",
};

function Making({ agent }: { agent: string }) {
  const chats = useStore((s) => s.chats); prChats.use();
  const x = prChats.get().find((y) => y.agent === agent), p = chats.find((c) => c.id === agent);
  if (!x) return null;
  const parts = chatState(p).split(" · "), word = parts[0], line = parts.slice(1).join(" · ");
  return (
    <div class="pr-making">
      <h2>{p?.name || x.title}</h2>
      <p class="pr-meta">{"Started " + new Date(x.at).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" })}</p>
      <p class="pr-state">{p?.busy ? <span class="pr-spin" aria-hidden="true" /> : <span class="pr-idle" aria-hidden="true" />}<b>{word}</b></p>
      {line && <p class="pr-line">{line}</p>}
      <p class="sub">{about[word] || WORKING_NOTE}</p>
      <div class="act"><button class="pill" hidden={!chatKnown(agent)} onClick={() => host.openChatById(agent)}>Open chat</button><button class="pill" onClick={() => { setChats(prChats.get().filter((y) => y !== x)); promoPick.set(""); }}>Remove from this list</button></div>
    </div>
  );
}

function PromoPage({ c }: { c: Card }) {
  const [saved, setSaved] = useState(""), [saving, setSaving] = useState(false), [extras, setExtras] = useState(false), [timer] = useState({ t: 0 }), textNow = useRef("");
  const when = promoWhen(c), ck = c.check || {}, notes: string[] = (ck.notes || []).filter(Boolean), problems: string[] = (ck.problems || []).filter(Boolean);
  const check = ck.passed ? "Checked: it fits the phone screen, it grabs attention early, and the sound is at the right level." : "Needs a look: " + (problems.join(" ") || "the check did not run.");
  const caption = (text: string) => {
    textNow.current = text; setSaved(""); clearTimeout(timer.t);
    timer.t = setTimeout(async () => {
      let r: any = null; try { r = await api("/api/promo", { action: "caption", id: c.id, text }); } catch {}
      if (!r?.ok) { setSaved("Could not save the caption."); return; }
      c.caption_text = text; if (textNow.current === text) setSaved("Caption saved");
    }, 600) as unknown as number;
  };
  const download = async () => {
    if (saving) return; setSaving(true);
    let r: any = null; try { r = await api("/api/promo", { action: "save", id: c.id, extras }); } catch {} finally { setSaving(false); }
    setSaved(r?.ok ? "Saved to " + r.path : r?.cancelled ? "" : r?.error || "Could not save the promo.");
  };
  const reveal = async () => { const r = await api("/api/promo", { action: "reveal", id: c.id }); if (!r.ok) setSaved(r.error || "The video is no longer there."); };
  const day = when ? `${new Date(when).toLocaleDateString([], { weekday: "short", day: "numeric", month: "short" })}, ${new Date(when).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" })}` : "";
  return (
    <div class="pr-one" data-id={c.id || ""}>
      <div class="pr-player"><video controls playsInline preload="metadata" src={promoSrc(c, "video")} poster={promoSrc(c, "cover")} /></div>
      <div class="pr-info">
        <h2>{promoName(c)}</h2>
        <p class="pr-meta">{[styleName(c.style), promoLen(c.duration), day].filter(Boolean).join(" · ")}</p>
        <div class="pr-field"><label class="pr-label" for={"pr-cap-" + c.id}>Caption</label>
          <textarea class="pr-text" id={"pr-cap-" + c.id} rows={4} spellcheck={true} defaultValue={c.caption_text || ""} onInput={(e) => caption((e.target as HTMLTextAreaElement).value)} />
          <p class="pr-saved" aria-live="polite">{saved}</p></div>
        <div class={"pr-check" + (ck.passed ? "" : " bad")}>
          {ck.passed ? <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3 8.5l3 3 7-7" /></svg>
            : <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" aria-hidden="true"><circle cx="8" cy="8" r="6" /><path d="M8 5v3.5M8 11v.1" /></svg>}
          <span>{check}{notes.map((x) => <span class="pr-note">{x}</span>)}</span>
        </div>
        <div class="act"><button class="pill main" disabled={saving} onClick={download}>Download</button><button class="pill" onClick={reveal}>Show in folder</button><button class="pill" hidden={!chatKnown(c.agent)} onClick={() => c.agent && host.openChatById(c.agent)}>Open chat</button></div>
        <label class="sub check-row"><input type="checkbox" checked={extras} onChange={(e) => setExtras((e.target as HTMLInputElement).checked)} /> Include the cover and caption</label>
      </div>
    </div>
  );
}

export function Promos() {
  const cards = lib.use(); promoPick.use(); prChats.use();
  useStore((s) => s.nav.proj); useStore((s) => s.chats); useStore((s) => s.saved);
  const k = pickNow(), c = k !== "new" && !k.startsWith("chat:") ? cards.get(k) : undefined;
  return <div class="r-col pr-page" key={k}>{k === "new" ? <NewPromo /> : k.startsWith("chat:") ? <Making agent={k.slice(5)} /> : c ? <PromoPage key={`${c.id}@${c.mtime || 0}`} c={c} /> : <NewPromo />}</div>;
}

let keepPick = false;
export const promos = {
  async open() { if (keepPick) keepPick = false; else promoPick.set(""); form.poke(); await Promise.all([loadEngine(), host.loadProjects()]); form.poke(); loadStyles(); },
  load: async () => { await loadPromos(); },
  add: upsert, addPaths,
  note: (text: string) => { promoPick.set("new"); prNote(text); },
  dragIn: () => { if (promoPick.get() !== "new") promoPick.set("new"); },
  show(id: string, agent?: string) {
    const k = promoProj(agent || lib.get().get(id)?.agent), cur = store.get().nav.proj;
    promoPick.set(id); keepPick = true;
    if (k && k !== cur) host.showProject(k, "promos"); else host.setView("promos");
  },
};
