/* The existing promos route owns Shorts, preserving dock and native drop integration. */
import { useLayoutEffect, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { host } from "../host";
import { store, useStore } from "../store";
import { guides } from "./data";
import { loadEngine } from "./engine";
import { loadVoice } from "./voice";
import { voices } from "./model";
import { Guides } from "./Guides";
import { NewShort } from "./NewShort";
import { Publish, askInChat, scheduleShort } from "./Publish";
import { chatKnown, chatState, form, lib, loadPromos, pickNow, prChats, promoLen, promoName, promoPick, promoProj, promoSrc, promoWhen, qualityPassed, scope, setChats, setForm, styleName, type Card } from "./lib";
import "./promos.css";

const WORKING_NOTE = "Your chat is working on this short. It will appear in the library when it’s ready.";
const about: Record<string, string> = {
  Working: WORKING_NOTE, Starting: WORKING_NOTE, "Needs you": "Its chat is waiting for an answer from you.",
  "Needs attention": "It stopped before a short was made. Open its chat to see why.", Stopped: "It was stopped before a short was made.",
  Waiting: "No finished short yet. Open the chat to check its progress.", Closed: "Its chat is closed, so nothing is working on it now.",
};

function Making({ agent }: { agent: string }) {
  const chats = useStore((s) => s.chats); prChats.use();
  const x = prChats.get().find((y) => y.agent === agent), p = chats.find((c) => c.id === agent);
  if (!x) return null;
  const parts = chatState(p, x.at).split(" · "), word = parts[0], line = parts.slice(1).join(" · ");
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
  const [saved, setSaved] = useState(""), [saving, setSaving] = useState(false), [extras, setExtras] = useState(false);
  const timer = useRef<number | undefined>(undefined), pending = useRef<Promise<boolean>>(Promise.resolve(true));
  const guide = guides.use().items.find(g => g.id === c.guide_id);
  const recent = guide?.recent_lessons?.[0];
  const lesson = c.learned_note || (recent ? "Latest guide lesson · " + recent : "");
  const when = promoWhen(c), ck = c.check || c.checks || {}, notes: string[] = (ck.notes || []).filter(Boolean), problems: string[] = (ck.problems || []).filter(Boolean);
  const passed = qualityPassed(c);
  const check = passed ? "Quality checks passed" : "Needs a look: " + (problems.join(" ") || "the check did not run.");
  const flush = () => {
    if (timer.current == null) return pending.current;
    window.clearTimeout(timer.current);
    timer.current = undefined;
    const text = c.caption_text;
    // Serialize writes so an earlier request cannot overwrite a later edit.
    pending.current = pending.current.then(async () => {
      const r = await api("/api/promo", { action: "caption", id: c.id, text }).catch(() => null);
      if (c.caption_text === text) setSaved(r?.ok ? "Caption saved" : "Could not save the caption.");
      return !!r?.ok;
    });
    return pending.current;
  };
  useLayoutEffect(() => () => { void flush(); }, []);
  const caption = (text: string) => {
    c.caption_text = text; setSaved("");
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(flush, 600);
  };
  const download = async () => {
    if (saving) return;
    setSaving(true);
    if (extras && !(await flush())) { setSaving(false); return; }
    let r: any = null; try { r = await api("/api/promo", { action: "save", id: c.id, extras }); } catch {} finally { setSaving(false); }
    setSaved(r?.ok ? (r.path ? "Saved to " + r.path : "Saved") : r?.cancelled ? "" : r?.error || "Could not save the short.");
  };
  const reveal = async () => {
    const r = await api("/api/promo", { action: "reveal", id: c.id }).catch(() => null);
    if (!r?.ok) setSaved(r?.error || "The video is no longer there.");
  };
  const day = when ? `${new Date(when).toLocaleDateString([], { weekday: "short", day: "numeric", month: "short" })}, ${new Date(when).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" })}` : "";
  return (
    <div class="pr-one" data-id={c.id || ""}>
      <div class="pr-player"><video controls playsInline preload="none" src={promoSrc(c, "video")} poster={promoSrc(c, "cover")} /></div>
      <div class="pr-info">
        <h2>{promoName(c)}</h2>
        <div class="pr-meta">
          <div>{[promoLen(c.duration), day].filter(Boolean).join(" · ")}</div>
          <div>{[guide?.name || c.guide_name || styleName(c.style), voices[c.voice_model] || c.voice_model, styleName(c.voice_tone)].filter(Boolean).join(" · ")}</div>
        </div>
        <div class="pr-field"><label class="pr-label" for={"pr-cap-" + c.id}>Caption</label>
          <textarea class="pr-text" onBlur={() => void flush()} id={"pr-cap-" + c.id} rows={4} spellcheck={true} defaultValue={c.caption_text ?? c.caption ?? ""} onInput={(e) => caption((e.target as HTMLTextAreaElement).value)} />
          <p class="pr-saved" aria-live="polite">{saved}</p></div>
        <div class={"pr-check" + (passed ? "" : " bad")}>
          {passed ? <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3 8.5l3 3 7-7" /></svg>
            : <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" aria-hidden="true"><circle cx="8" cy="8" r="6" /><path d="M8 5v3.5M8 11v.1" /></svg>}
          <span>{check}{notes.map((x) => <span class="pr-note">{x}</span>)}</span>
        </div>
        {lesson && <p class="pr-lesson">{lesson}</p>}
        <div class="act"><button class="pill main" onClick={() => scheduleShort(c)}>Schedule / Publish</button><button class="pill" disabled={saving} onClick={download}>Download</button><button class="pill" onClick={reveal}>Show in folder</button></div>
        <label class="sub check-row"><input type="checkbox" checked={extras} onChange={(e) => setExtras((e.target as HTMLInputElement).checked)} /> Include the cover and caption with download</label>
        <div class="act"><button class="pill" hidden={!chatKnown(c.agent)} onClick={() => c.agent && host.openChatById(c.agent)}>Open chat</button>
          <button class="pill" onClick={() => askInChat(`Re-cut “${promoName(c)}” (short ${c.id}). `, chatKnown(c.agent) ? c.agent : undefined)}>Re-cut in chat</button></div>
      </div>
    </div>
  );
}

export function Promos() {
  const cards = lib.use(); promoPick.use(); prChats.use(); scope.use();
  useStore(s => s.nav); useStore(s => s.chats); useStore(s => s.saved);
  const k = pickNow(), c = cards.get(k);
  useLayoutEffect(() => { document.getElementById("promos")?.scrollTo(0, 0); }, [k]);
  return <div class="r-col pr-page" key={k}>
    {k === "guides" ? <Guides /> : k === "publish" ? <Publish /> : k.startsWith("chat:") ?
      <Making agent={k.slice(5)} /> : c ? <PromoPage c={c} /> : <NewShort />}
  </div>;
}

let keepPick = false;
export const promos = {
  async open() {
    if (!keepPick) { promoPick.set("new"); setForm({ target: null }); }
    const { chat, proj } = store.get().nav;
    if ((!chat && scope.get() === "chat") || (!proj && scope.get() === "project")) scope.set("all");
    keepPick = false;
    await Promise.all([loadEngine(), loadVoice(), host.loadProjects(), loadPromos()]);
    form.poke();
  },
  show(id: string, agent?: string) {
    const k = promoProj(agent || lib.get().get(id)?.agent), cur = store.get().nav.proj;
    scope.set("all"); promoPick.set(id); keepPick = true;
    if (k && k !== cur) host.showProject(k, "promos"); else host.setView("promos");
  },
};
