/* The two picks a Shorts project adds to the composer bar: the voice that narrates its shorts, and the style guide
   they follow. Each is a chip beside the model, with a menu that rises from the bar like the model picker does. */
import { useEffect, useRef, useState } from "preact/hooks";
import { useStore } from "../store";
import { openSetup } from "../windows";
import { Grow } from "../ui/MorphPane";
import { guides } from "../promos/data";
import { NO_VOICE, type Guide } from "../promos/model";
import { playback, speak, stopVoice, tts } from "../promos/voice";
import { ago } from "../util";
import { TICK } from "./AccountChip";
import { C, closePops, togglePop } from "./compose";
import {
  ENGINE_NAME, VOICE_ENGINES, engineOf, engineReady, guideFor, lastSpeaker, pickGuide, pickVoice, shortsPicks, speakersOf, voiceFor, voiceWord,
  type VoiceEngine,
} from "./shortsPicks";
import "./shortsMenus.css";

const WAVE = <svg width="15" height="15" viewBox="0 0 16 16" fill="currentColor" aria-hidden="true"><rect x="1.4" y="6" width="2" height="4" rx="1" /><rect x="4.9" y="3.5" width="2" height="9" rx="1" /><rect x="8.4" y="1.5" width="2" height="13" rx="1" /><rect x="11.9" y="5" width="2" height="6" rx="1" /></svg>;
/* The style guide mark: the Style chip in the bar, and the receipt a chat shows when it saves one. */
export const GuideIcon = ({ size = 15 }: { size?: number }) => <svg width={size} height={size} viewBox="0 0 16 16" fill="currentColor" aria-hidden="true"><path d="M4.6 1.5h6.8c.9 0 1.6.7 1.6 1.6v10.6c0 .65-.72 1.03-1.25.66L8 11.7l-3.75 2.66c-.53.37-1.25 0-1.25-.66V3.1c0-.9.7-1.6 1.6-1.6Z" /></svg>;
const PLAY = <svg width="9" height="9" viewBox="0 0 16 16" fill="currentColor" aria-hidden="true"><path d="M4 2.6Q4 1.4 5.1 2L14 7.3Q15 8 14 8.7L5.1 14Q4 14.6 4 13.4Z" /></svg>;
const STOP = <svg width="9" height="9" viewBox="0 0 16 16" fill="currentColor" aria-hidden="true"><rect x="3" y="3" width="10" height="10" rx="2.5" /></svg>;
const DOTS = <svg width="14" height="14" viewBox="0 0 16 16" fill="currentColor" aria-hidden="true"><circle cx="3.5" cy="8" r="1.25" /><circle cx="8" cy="8" r="1.25" /><circle cx="12.5" cy="8" r="1.25" /></svg>;
const SAMPLE = "The tide turns here twice a day, and nobody stays to watch.";

/* Up and Down walk a column of rows; Home and End jump to its ends. */
function walk(e: KeyboardEvent, rows: string) {
  if (!/^(ArrowDown|ArrowUp|Home|End)$/.test(e.key)) return;
  const list = [...(e.currentTarget as HTMLElement).querySelectorAll<HTMLElement>(rows)].filter((x) => !(x as HTMLButtonElement).disabled);
  if (!list.length) return;
  const at = list.indexOf(document.activeElement as HTMLElement);
  e.preventDefault();
  list[e.key === "Home" ? 0 : e.key === "End" ? list.length - 1 : (at + (e.key === "ArrowDown" ? 1 : -1) + list.length) % list.length].focus();
}

/* Escape shuts a menu and hands focus back to its chip, so the keyboard keeps its place. */
const shut = (chip: string) => (e: KeyboardEvent) => {
  if (e.key !== "Escape" || e.defaultPrevented) return;
  e.preventDefault(); e.stopPropagation(); closePops(); document.getElementById(chip)?.focus();
};

export function ShortsChips({ project }: { project: string }) {
  const isShorts = useStore((s) => !!s.projects.find((x) => x.path === project)?.shorts);
  return isShorts ? <Chips project={project} /> : null;
}
/* Only a Shorts project's box asks for the guides, and it keeps them fresh while it is on screen. */
function Chips({ project }: { project: string }) {
  const engine = tts.use(); shortsPicks.use();
  const list = guides.use().items;
  const voice = voiceFor(project, engine), word = voiceWord(voice, engine);
  const guide = list.find((g) => g.id === guideFor(project)), style = guide?.name || "Freeform";
  const pop = (name: string) => (ev: Event) => { ev.stopPropagation(); togglePop(name); };
  return (
    <>
      <span class="pick">
        <button class="chip sv" id="sh-voice" aria-haspopup="dialog" aria-expanded={C.pop === "sh-voice" ? "true" : "false"} aria-controls={C.pop === "sh-voice" ? "sh-voice-menu" : undefined}
          aria-label={"Voice: " + word} title={(voice === NO_VOICE ? "Shorts from this project have no narration." : `Shorts from this project are narrated by ${ENGINE_NAME[engineOf(voice) as VoiceEngine]}, ${word}.`) + " Press to change."} onClick={pop("sh-voice")}>
          {WAVE}<span>{word}</span>
        </button>
      </span>
      <span class="pick">
        <button class="chip sv" id="sh-style" aria-haspopup="menu" aria-expanded={C.pop === "sh-style" ? "true" : "false"} aria-controls={C.pop === "sh-style" ? "sh-style-menu" : undefined}
          aria-label={"Style guide: " + style} title={(guide ? `Shorts from this project follow ${guide.name}.` : "Shorts from this project follow no guide.") + " Press to change."} onClick={pop("sh-style")}>
          <GuideIcon /><span>{style}</span>
        </button>
      </span>
    </>
  );
}

/* Voice model on the left, its speakers on the right. Picking a model takes the speaker it last used. */
export function VoiceMenu({ project }: { project: string }) {
  const engine = tts.use(), now = playback.use(); shortsPicks.use();
  const chosen = voiceFor(project, engine), on = engineOf(chosen);
  const [tab, setTab] = useState<VoiceEngine | "none">(on);
  const owners = useRef(new Map<string, object>()).current, root = useRef<HTMLDivElement>(null);
  const ownerOf = (id: string) => owners.get(id) || (owners.set(id, {}), owners.get(id)!);
  useEffect(() => { requestAnimationFrame(() => root.current?.querySelector<HTMLElement>('.sv-engines [aria-checked="true"]')?.focus()); return () => stopVoice(); }, []);

  const ready = tab !== "none" && engineReady(tab, engine), speakers = tab !== "none" && ready ? speakersOf(tab, engine) : [];
  const choose = (voice: string) => { stopVoice(); pickVoice(project, voice); };
  const mute = () => { setTab("none"); choose(NO_VOICE); };
  const openEngine = (e: VoiceEngine) => {
    setTab(e);
    if (!engineReady(e, engine) || engineOf(chosen) === e) return;
    const list = speakersOf(e, engine), back = lastSpeaker(project, e);
    const next = list.find((s) => s.id === back) || list[0];
    if (next) choose(next.id);
  };
  const toSettings = (page: string) => { closePops(); openSetup(page); };
  const fault = now && now.error && [...owners.values()].includes(now.owner) ? now.error : "";

  return (
    <div class="menu picker own sv-picker" id="sh-voice-menu" role="dialog" aria-label="Voice for this project's shorts" ref={root} onKeyDown={shut("sh-voice")}>
      <div class="pk-effort sv-engines">
        <div class="pk-eh"><span>Voice model</span></div>
        <div class="pk-er-list" role="radiogroup" aria-label="Voice model" onKeyDown={(e) => walk(e, ".pk-er")}>
          {VOICE_ENGINES.map((e) => (
            <button type="button" key={e} class={"pk-er" + (tab === e && on !== e ? " at" : "")} role="radio" aria-checked={on === e ? "true" : "false"} data-engine={e} onClick={() => openEngine(e)}>
              <span>{ENGINE_NAME[e]}</span>{TICK}
            </button>
          ))}
          <span class="sv-rule" role="separator" />
          <button type="button" class="pk-er" role="radio" aria-checked={on === "none" ? "true" : "false"} data-engine="none" onClick={mute}>
            <span>No voice</span>{TICK}
          </button>
        </div>
      </div>
      <div class="pk-models">
        <div class="mlist sv-list" key={tab} role={speakers.length ? "listbox" : undefined} aria-label={speakers.length && tab !== "none" ? ENGINE_NAME[tab] + " voices" : undefined} onKeyDown={(e) => walk(e, ".pk-m")}>
          {speakers.map((s) => {
            const mine = now?.owner === ownerOf(s.id) && !now.error, picked = s.id === chosen;
            return (
              <div class="sv-row" key={s.id}>
                <button type="button" class={"sv-play" + (mine ? " on" : "")} aria-label={(mine ? "Stop " : "Hear ") + s.name} aria-pressed={mine ? "true" : "false"} title={mine ? "Stop" : "Hear it"}
                  onClick={() => speak(ownerOf(s.id), SAMPLE, { voice: s.id, tone: "normal", best_of: 1 })}>
                  {mine && now.loading ? <span class="pr-spin" aria-hidden="true" /> : mine ? STOP : PLAY}
                </button>
                <button type="button" class="pk-m" role="option" aria-selected={picked ? "true" : "false"} data-voice={s.id} onClick={() => choose(s.id)}>
                  <span class="pk-m-t"><b>{s.name}</b>{TICK}{s.note && <small>{s.note}</small>}</span>
                </button>
              </div>
            );
          })}
          {tab === "elevenlabs" && !ready && <div class="sv-none">
            <p>ElevenLabs is not connected. Add its API key once and its voices appear here.</p>
            <button type="button" class="pill sm" onClick={() => toSettings("connections")}>Connect ElevenLabs</button>
          </div>}
          {tab === "elevenlabs" && ready && !speakers.length && <div class="sv-none">
            <p>No ElevenLabs voices have arrived yet.</p>
            <button type="button" class="pill sm" onClick={() => toSettings("connections")}>Open Connections</button>
          </div>}
          {tab !== "elevenlabs" && tab !== "none" && !ready && <div class="sv-none">
            <p>{ENGINE_NAME[tab]} is not installed on this computer yet.</p>
            <button type="button" class="pill sm" onClick={() => toSettings("voice")}>Open Voice settings</button>
          </div>}
          {tab === "none" && <div class="sv-none"><p>No narration. Shorts from this project keep their music, captions and the clips’ own sound.</p></div>}
          {fault && <p class="sv-fault" role="alert">{fault}</p>}
        </div>
      </div>
    </div>
  );
}

/* One saved guide: pick it, or open its row to read what it holds, rename it or delete it. */
function GuideRow({ g, on, open, pick, toggle, removed }: { g: Guide; on: boolean; open: boolean; pick(): void; toggle(): void; removed(g: Guide): void }) {
  const busy = guides.watch().busy;
  const [mode, setMode] = useState<"" | "rename" | "delete">(""), [name, setName] = useState(g.name), [err, setErr] = useState("");
  const field = useRef<HTMLInputElement>(null), row = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) { setMode(""); setErr(""); return; }
    const t = setTimeout(() => row.current?.scrollIntoView({ block: "nearest", behavior: "smooth" }), 260);
    return () => clearTimeout(t);
  }, [open]);
  useEffect(() => { if (mode === "rename") { setName(g.name); requestAnimationFrame(() => { field.current?.focus(); field.current?.select(); }); } }, [mode]);
  const rename = async () => {
    const next = name.trim();
    if (!next || next === g.name) { setMode(""); return; }
    const r = await guides.request({ action: "update", id: g.id, name: next });
    if (r?.ok) setMode(""); else setErr(r?.error || "Could not rename the guide.");
  };
  const remove = async () => {
    const r = await guides.request({ action: "delete", id: g.id });
    if (r?.ok) removed(g); else setErr(r?.error || "Could not delete the guide.");
  };
  const rules = Object.entries(g.rules || {}).filter(([, v]) => v);
  const from = [g.saved_at ? "Saved " + ago(g.saved_at) : "", g.saved_from ? "from “" + g.saved_from + "”" : ""].filter(Boolean).join(" ");
  return (
    <div class={"gm-guide" + (open ? " open" : "")} ref={row}>
      <div class="gm-line">
        <button type="button" class="opt" role="menuitemradio" aria-checked={on ? "true" : "false"} data-guide={g.id} onClick={pick}>{TICK}<span><b>{g.name}</b><small>{g.description}</small></span></button>
        <button type="button" class={"icon gm-more" + (open ? " on" : "")} aria-label={(open ? "Hide what " : "Show what ") + g.name + " holds"} aria-expanded={open ? "true" : "false"} title={open ? "Hide details" : "Details, rename, delete"} onClick={toggle}>{DOTS}</button>
      </div>
      <Grow open={open} cls="gm-grow">
        <div class="gm-info">
          {rules.length > 0 && <dl class="gm-rules">{rules.map(([k, v]) => <div key={k}><dt>{k}</dt><dd>{v}</dd></div>)}</dl>}
          {from && <p class="gm-from">{from}</p>}
          {mode === "rename" ? (
            <form class="gm-act" onSubmit={(e) => { e.preventDefault(); void rename(); }}>
              <input class="field" ref={field} type="text" maxLength={48} aria-label="Guide name" value={name} onInput={(e) => setName(e.currentTarget.value)} onKeyDown={(e) => { if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); setMode(""); } }} />
              <button type="submit" class="pill sm main" disabled={busy || !name.trim()}>Save</button>
              <button type="button" class="pill sm" onClick={() => setMode("")}>Cancel</button>
            </form>
          ) : mode === "delete" ? (
            <div class="gm-act"><span class="gm-ask">Delete this guide?</span><button type="button" class="pill sm danger" disabled={busy} onClick={() => void remove()}>Delete</button><button type="button" class="pill sm" onClick={() => setMode("")}>Keep</button></div>
          ) : (
            <div class="gm-act"><button type="button" class="pill sm" onClick={() => setMode("rename")}>Rename</button><button type="button" class="pill sm" onClick={() => setMode("delete")}>Delete</button></div>
          )}
          {err && <p class="gm-err" role="alert">{err}</p>}
        </div>
      </Grow>
    </div>
  );
}

/* Freeform, then every guide that has been saved. Nothing here is learned on its own: a guide exists only because a
   chat was asked to save one. */
export function StyleMenu({ project }: { project: string }) {
  const { items, loading, error } = guides.use(); shortsPicks.use();
  const chosen = items.some((g) => g.id === guideFor(project)) ? guideFor(project) : "";
  const [open, setOpen] = useState(""), [gone, setGone] = useState<{ g: Guide; was: boolean } | null>(null);
  const root = useRef<HTMLDivElement>(null), timer = useRef(0);
  useEffect(() => { requestAnimationFrame(() => root.current?.querySelector<HTMLElement>('.opt[aria-checked="true"]')?.focus()); return () => clearTimeout(timer.current); }, []);
  const removed = (g: Guide) => {
    const was = guideFor(project) === g.id;
    if (was) pickGuide(project, "");
    setOpen(""); setGone({ g, was });
    clearTimeout(timer.current); timer.current = setTimeout(() => setGone(null), 8000) as unknown as number;
  };
  const undo = async () => {
    const was = gone; if (!was) return;
    clearTimeout(timer.current);
    const r = await guides.request({ action: "restore", id: was.g.id });
    if (r?.ok) { if (was.was) pickGuide(project, was.g.id); setGone(null); }
  };
  return (
    <div class="menu gm-menu" id="sh-style-menu" role="menu" aria-label="Style guide for this project's shorts" ref={root} onKeyDown={(e) => { shut("sh-style")(e); if (!(e.target as HTMLElement).closest("input")) walk(e, ".opt, .gm-more"); }}>
      <h5>Style guide</h5>
      <div class="gm-list">
        <button type="button" class="opt" role="menuitemradio" aria-checked={!chosen ? "true" : "false"} data-guide="" onClick={() => pickGuide(project, "")}>{TICK}<span><b>Freeform</b><small>No guide. Say the look you want in your message.</small></span></button>
        {items.map((g) => <GuideRow key={g.id} g={g} on={g.id === chosen} open={open === g.id} pick={() => pickGuide(project, g.id)} toggle={() => setOpen(open === g.id ? "" : g.id)} removed={removed} />)}
        <Grow open={!!gone} cls="gm-grow">
          <p class="gm-gone" role="status">Deleted “{gone?.g.name}”<button type="button" class="linkish" onClick={() => void undo()}>Undo</button></p>
        </Grow>
        {error && !items.length && <p class="gm-none warn" role="alert">{error}</p>}
        {!error && !items.length && !gone && <p class="gm-none">{loading ? "Loading guides…" : "No guides saved yet."}</p>}
      </div>
      <p class="gm-how">A guide is saved only when you ask. Refine a short until you like it, then tell the chat to save its style.</p>
    </div>
  );
}
