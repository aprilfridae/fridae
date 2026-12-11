import { AiLogo } from "../ui/AiLogo";
import { CopyBtn } from "../ui/controls";
import { Fragment } from "preact";
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { noticeOf, pressOpenCode, pressSignIn } from "../ai";
import { pressServerAiNotice, serverAiNotice } from "../agents/serverModels";
import { MAC } from "../palette/keys";
import { useStore } from "../store";
import { H } from "./host";
import { poke, useTick } from "./chatStore";
import { keep } from "./keep";
import {
  C, EFFORT_NAMES, SLASH, addClips, addFile, closePops, editNewestQueued, effortChoice, effortOf, fit, fuzzy,
  mentionAt, mentionsFor, modelOf, modelParts, modelRows, pickRow, projectOf, putMention, removeAtt, rowOf,
  send, setGeminiMode, setSelfTest, setText, skillsFor, steerOldestQueued, switchAi, tellPick, text, togglePop,
  typed, wayName, type EffortChoice, type ModelRow,
} from "./compose";
import { FileTile } from "./Rows";
import { relayout } from "./Timeline";
import { pointerMoved, useSlideOn } from "../ui/slide";
import { MachineChip, MachineMenu } from "../remote/Machines";
import { AccountSection, accountChoice, TICK } from "./AccountChip";
import { boxMachine, boxStatus, draftCopyLine, isDraftCopying, readStatus } from "../remote/remote";
import { HERE } from "../remote/route";
import { CompactWake, compactSend } from "./Context";
import { Sprout } from "./Sprout";
import { BtwCard, closeBtw, openBtw } from "./Btw";
import { openRoutines, openSetup } from "../windows";
import { isAutonomousAgentsEnabled } from "../agents/servers";

const byId = (id: string) => document.getElementById(id);
export const effortWord = (id: string) => wayName(id);
const EFFORT_TIPS: Record<string, string> = {
  low: "Quick answers, least thinking", medium: "Some thinking", high: "Thinks things through (the usual choice)",
  xhigh: "Extra-high: more thinking for hard problems", max: "Thinks as long as it needs; slowest and uses the most",
};
export const wayTip = (way: string) => {
  const w = way.split("-"), lv = w.find((x) => EFFORT_TIPS[x]);
  return [lv ? EFFORT_TIPS[lv] : w.includes("thinking") ? "" : "The model as it comes", w.includes("thinking") ? "thinks before it answers" : "", w.includes("fast") ? "runs faster (it may use more of your plan)" : ""]
    .filter(Boolean).join(", ").replace(/^./, (c) => c.toUpperCase());
};

const COMMANDS: [string, string, string?][] = [
  ["/swarm", "Spawn parallel specialist workers on the team board (or just ask in plain English)"],
  ["/goal", "Work autonomously and verify with real tests/checks until done"],
  ["/remember", "Save a tidbit, fact, preference, or decision to permanent memory"],
  ["/recall", "Search permanent memory, notes, and past chats"],
  ["/plan", "Inspect the codebase and draft a step-by-step plan before editing"],
  ["/review", "Run an adversarial correctness & security critic review"],
  ["/director", "Open the Director hub (autonomous bots, jobs, plans, connections & skills)"],
  ["/agents", "Open always-on server agents, task queue & integrations"],
  ["/skills", "Browse & install Hermes-compatible SKILL.md skills"],
  ["/learn", "Save what this chat taught Fridae"],
  ["/learn <folder or link>", "Turn docs or code into one skill", "/learn "],
  ["/compact", "Summarize the conversation and reduce context usage"],
  ["/btw", "Ask a side question without interrupting the current turn"],
];
const GAME_COMMANDS: [string, string, string?][] = [
  ["/texture", "A surface material that tiles: stone, wood, metal"],
  ["/particle", "A white shape on clear, for particle effects"],
  ["/decal", "A coloured picture on clear: a crack, a stain, a sign"],
];
const WHOLE = new Set(["/compact", "/learn", "/director", "/agents", "/skills"]);
const PICTURE = new Set(["/texture", "/particle", "/decal"]);
const slash = { on: false, sel: 0 }, MOST = 40;
type Hit = { key: string; code: string; what: string; group: string; tip?: string; note?: boolean; pick(): void };

function slashHits(p: any): Hit[] {
  const v = text(), project = projectOf(p), autoOn = isAutonomousAgentsEnabled();
  if (SLASH.test(v)) {
    const q = v.slice(1).toLowerCase(), ai = H.chatAi(p), game = !!project && H.isGameProj(project);
    const baseCmds = autoOn ? COMMANDS : COMMANDS.filter((c) => c[0] !== "/director" && c[0] !== "/agents");
    const allCmds = game ? baseCmds.concat(GAME_COMMANDS) : baseCmds;
    const cmds: Hit[] = allCmds
      .filter((c) => c[0].startsWith(v.toLowerCase()) || (!!c[2] && v.length > 1 && c[2].startsWith(v.toLowerCase())))
      .map(([cmd, what, put]) => ({
        key: cmd, code: cmd, group: "Commands",
        what: cmd === "/skills" && !autoOn ? "Browse & manage your skills" : PICTURE.has(cmd) ? what + ". Then say what it shows." : what,
        pick: () => {
          if (cmd === "/director" || cmd === "/agents") { if (autoOn) { setText("", false); openRoutines(cmd === "/director" ? "overview" : undefined); } return; }
          if (cmd === "/skills") { setText("", false); if (autoOn) openRoutines("skills"); else openSetup("skills"); return; }
          if (cmd === "/btw") { setText("/btw ", true); closePops(); openBtw(p); return; }
          setText(put || (WHOLE.has(cmd) ? cmd : cmd + " "), true);
        },
      }));
    const skills = skillsFor(project)
      .filter((k) => !allCmds.some((c) => c[0] === "/" + k.id.toLowerCase()) && !(k.applies === "game" && !game) && !(k.applies === "plain" && game))
      .map((k) => ({ k, s: q ? fuzzy(q, k.id) : 0 })).filter((x) => x.s >= 0).sort((a, b) => b.s - a.s || a.k.id.localeCompare(b.k.id))
      .map(({ k }): Hit => {
        const said = ai === "claude" && k.native ? `/${k.id} ` : `Use my ${k.id} skill. `;
        return { key: "skill:" + k.id, code: "/" + k.id, what: k.description || "One of your skills", group: "Your skills", tip: `Puts “${said.trim()}” in the message`, pick: () => setText(said, true) };
      });
    return cmds.concat(skills).slice(0, MOST);
  }
  const at = mentionAt();
  if (!at) return [];
  const { files, notes } = mentionsFor(project), q = at.q;
  const dirHit: Hit[] = autoOn && (!q || fuzzy(q, "director") >= 0) ? [{ key: "ag:director", code: "@director", what: "Have Director read this chat and handle your request", group: "Agents", tip: "Pings your always-on Director with this chat's context", pick: () => putMention(at.from, "director") }] : [];
  const dirOf = (f: string) => { const i = f.lastIndexOf("/"); return i < 0 ? "" : f.slice(0, i + 1); };
  const fileHits = files.map((f) => ({ f, s: fuzzy(q, f) })).filter((x) => x.s >= 0).sort((a, b) => b.s - a.s).slice(0, q ? 24 : 10)
    .map(({ f }): Hit => ({ key: "f:" + f, code: f.slice(f.lastIndexOf("/") + 1), what: dirOf(f) || "In the project's folder", group: "Files", tip: f, pick: () => putMention(at.from, f) }));
  const noteHits = notes.map((n) => ({ n, s: fuzzy(q, n.title) })).filter((x) => x.s >= 0).sort((a, b) => b.s - a.s).slice(0, q ? 12 : 6)
    .map(({ n }): Hit => ({ key: "n:" + n.path, code: n.title, what: n.category ? "Note in " + n.category : "Note", group: "Knowledge notes", note: true, tip: n.path, pick: () => putMention(at.from, n.path) }));
  return dirHit.concat(fileHits, noteHits).slice(0, MOST);
}

function ExpertBar({ h }: { h: any }) {
  if (!H.isHelper(h)) return <div class="xp-bar" id="xp-bar" hidden />;
  const of = H.agents.get(h.parent), [who] = H.splitExpert(h.name, h.expert), m = H.memberOf(h.id);
  return (
    <div class="xp-bar" id="xp-bar">
      <span id="xp-bar-text">{`${who}'s own chat, read only. ${m && of ? `To tell it something, write @${H.bdName(m.name)} on the team board beside “${of.name}”.` : of ? `“${of.name}” started it and talks to it.` : "The chat that started it is closed."}`}</span>
      <button class="pill sm" id="xp-stop" hidden={!h.busy || h.role === "gemini-helper"} onClick={() => api("/api/stop", { agent: h.id })}>Stop</button>
      <button class="pill sm" id="xp-lead" hidden={!(of || H.chatKnown(h.parent))} onClick={() => H.openChatById(h.parent)}>{of && H.leadsRun(of) ? "Open the Lead's chat" : "Open the chat that started it"}</button>
      <button class="linkish" id="xp-close" hidden={!!h.busy} title="Close this expert. Its chat stays saved, and it stays in the list to open again." onClick={() => api("/api/remove", { agent: h.id })}>Close</button>
    </div>
  );
}

let presses = 0;
function Notice({ ai }: { ai: string }) {
  const m = boxMachine(), bs = m ? boxStatus() : null;
  const rawAi = m ? bs?.ai : H.status?.ai;
  const cat = m && bs?.ai ? { defaultAi: bs.ai.default || "claude", offered: bs.ai.offered || [], installed: bs.ai.installed || {}, defaultModels: bs.ai.default_models || {}, models: bs.ai.models || {}, effortSupported: {}, rawAi: bs.ai } : null;
  const s = m ? serverAiNotice(ai, cat) : noticeOf(ai);
  const login = ai === "opencode" ? rawAi?.opencode?.login : rawAi?.sign_in?.[ai]?.login;
  const code = login?.state === "waiting" && login?.url && login?.code ? String(login.code) : "";
  return <div class="notice" id="model-notice">{s && <span class="nt" key={presses + s.text}><span>{s.text}</span>{code && <CopyBtn text={code} label="Copy code" />}{s.buttons.map(([label, action]) => <NoticeButton machine={m} cat={cat} ai={ai} label={label} action={action} />)}</span>}</div>;
}
function NoticeButton({ machine, cat, ai, label, action }: { machine: string; cat: any; ai: string; label: string; action: string }) {
  const [off, setOff] = useState(false);
  const press = async () => {
    setOff(true); presses++;
    try { if (machine) { await pressServerAiNotice(machine, ai, action, cat); await readStatus(machine, true); } else if (ai === "opencode") await pressOpenCode(action); else await pressSignIn(ai, action); }
    finally { setOff(false); }
  };
  return <button class="pill sm" disabled={off} onClick={press}>{label}</button>;
}

export type ModelPickerProps = {
  ais: [string, string][]; ai: string; have: Record<string, boolean>; list: ModelRow[]; chosen: string;
  eff: EffortChoice | null; aiStatus?: any; notice?: any; effortExtra?: any; disabled?: boolean; aiDisabled?: boolean;
  onSwitchAi: (id: string) => void; onPickRow: (r: ModelRow) => void; onPickEffort?: (id: string) => void;
  aiTitle?: (id: string, name: string, missing: boolean) => string;
  ids?: { aiPick?: string; modelMenu?: string; effortWrap?: string; effort?: string };
};

export function ModelPickerPanel({
  ais, ai, have, list, chosen, eff, aiStatus, notice, effortExtra, disabled, aiDisabled, onSwitchAi, onPickRow, onPickEffort, aiTitle, ids,
}: ModelPickerProps) {
  const [find, setFind] = useState({ ai: "", q: "" });
  const q = find.ai === ai ? find.q : "", words = q.toLowerCase().split(/\s+/).filter(Boolean);
  const shown = list.filter((r) => words.every((w) => (r.id + " " + r.name).toLowerCase().includes(w)));
  let group = "";
  const aiLabel = ais.find(([id]) => id === ai)?.[1] || H.aiName(ai);

  return <>
    <div class="pk-ais" id={ids?.aiPick} role="radiogroup" aria-label="Which AI this chat uses">
      {ais.map(([id, name]) => (
        <button type="button" key={id} class={"pk-ai" + (have[id] === false ? " missing" : "")} role="radio" aria-checked={id === ai ? "true" : "false"}
          aria-label={name + (have[id] === false ? ", not installed" : "")} disabled={!!disabled || (!!aiDisabled && id !== ai)} onClick={() => onSwitchAi(id)}
          title={aiTitle ? aiTitle(id, name, have[id] === false) : (id === ai ? `This chat uses ${name}.` : `Use ${name} for this chat.`)}>
          <AiLogo ai={id} size={20} />
        </button>
      ))}
    </div>
    <div class="pk-models">
      {notice}
      <div class="model-menu" id={ids?.modelMenu} role="listbox" aria-label="Model">
        <label class="mfind">
          <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" aria-hidden="true"><circle cx="7" cy="7" r="4.5" /><path d="M10.5 10.5 14 14" /></svg>
          <input type="search" placeholder={"Search " + aiLabel + " models"} aria-label="Search models" value={q} onInput={(e) => setFind({ ai, q: e.currentTarget.value })} />
        </label>
        <div class="mlist">
          {!list.length && <p class="m-empty">Its model list has not arrived yet.</p>}
          {list.length > 0 && !shown.length && <p class="m-empty">No model matches.</p>}
          {shown.map((r) => {
            const { id, name, note } = r, on = r.levels ? Object.values(r.levels).includes(chosen) : id === chosen;
            const [g, rest] = modelParts(ai, name, aiStatus), head = g && g !== group ? ((group = g), <p class="mgroup">{g}</p>) : null;
            return <Fragment key={id}>{head}<button type="button" class="pk-m" role="option" aria-selected={on ? "true" : "false"} disabled={!!disabled} title={note && note !== id ? `${rest} · ${note}` : rest} onClick={() => onPickRow(r)}><AiLogo ai={ai} size={16} /><span class="pk-m-t"><b>{rest}</b>{TICK}{note && note !== id && <small>{note}</small>}</span></button></Fragment>;
          })}
        </div>
      </div>
    </div>
    <div class="pk-effort" id={ids?.effortWrap} hidden={!eff && !effortExtra}>
      {eff && <>
        <div class="pk-eh"><span>Effort</span><em>{effortWord(eff.on)}</em></div>
        <div class="pk-er-list" id={ids?.effort} role="radiogroup" aria-label="Effort">
          {eff.levels.map(([id, name]) => <button type="button" key={id} class="pk-er" role="radio" aria-checked={id === eff.on ? "true" : "false"} disabled={!!disabled} title={wayTip(id)} onClick={() => (onPickEffort ? onPickEffort(id) : eff.pick(id))}><span>{name}</span>{TICK}</button>)}
        </div>
      </>}
      {effortExtra}
    </div>
  </>;
}

const Picker = keep(function PickerBody({ p }: { p: any }) {
  const ai = H.chatAi(p), list = modelRows(ai), chosen = modelOf(p), effort = effortOf(p), have = H.status.ai?.installed || {};
  const eff = effortChoice(ai, chosen, effort), acct = accountChoice(p, ai);
  return (
    <ModelPickerPanel
      ais={H.AIS} ai={ai} have={have} list={list} chosen={chosen} eff={eff}
      notice={<Notice ai={ai} />} effortExtra={acct ? <AccountSection p={p} ai={ai} /> : null}
      ids={{ aiPick: "ai-pick", modelMenu: "model-menu", effortWrap: "effort-wrap", effort: "effort" }}
      onSwitchAi={(id) => switchAi(id, () => byId("model")!.focus())}
      onPickRow={(r) => { void Promise.resolve(pickRow(ai, r, effort, chosen)).then(() => tellPick(p)); }}
      onPickEffort={(id) => { if (eff) void Promise.resolve(eff.pick(id)).then(() => tellPick(p)); }}
      aiTitle={(id, name, missing) => (id === ai ? `This chat uses ${name}.` : p?.started ? `Carry on this chat with ${name}. It is handed the chat so far.` : `Use ${name} for this chat.`) + (missing ? ` ${name} is not set up on this computer yet: Settings, Connections says how.` : "")}
    />
  );
}, () => C.pop !== "model");

export function showRow(list: Element | null, row: Element | null) {
  if (!list || !row) return;
  const l = list.getBoundingClientRect(), r = row.getBoundingClientRect();
  if (r.top < l.top) list.scrollTop += r.top - l.top; else if (r.bottom > l.bottom) list.scrollTop += r.bottom - l.bottom;
}

export function Dock() {
  useTick();
  const followUp = useStore((s) => s.followUp), p = H.agents.get(H.current), busy = !!p?.busy, helper = H.isHelper(p), st = H.status;
  const dock = useRef<HTMLDivElement>(null), box = useRef<HTMLTextAreaElement>(null), file = useRef<HTMLInputElement>(null);

  useLayoutEffect(() => {
    C.box = box.current;
    try {
      const raw = sessionStorage.getItem("fridae_live_draft") || localStorage.getItem("fridae_live_draft");
      if (raw && box.current && !box.current.value) {
        sessionStorage.removeItem("fridae_live_draft");
        localStorage.removeItem("fridae_live_draft");
        const d = JSON.parse(raw);
        if (d && typeof d.v === "string" && (!d.at || Date.now() - d.at < 120_000)) {
          box.current.value = d.v;
          if (typeof d.s === "number" && typeof d.e === "number") box.current.setSelectionRange(d.s, d.e);
        }
      }
    } catch {}
    const d = dock.current!, ro = new ResizeObserver(() => { (d.parentNode as HTMLElement).style.setProperty("--dock-h", d.offsetHeight + "px"); relayout(); });
    ro.observe(d); fit();
    const out = (ev: MouseEvent) => { if (!ev.composedPath().some((n: any) => n.classList?.contains("pick") || n.id === "pop-wrap")) closePops(); };
    document.addEventListener("click", out);
    return () => { ro.disconnect(); document.removeEventListener("click", out); };
  }, []);
  useEffect(() => { const m = C.pop === "model" && byId("model-menu"); if (m) showRow(m.querySelector(".mlist"), m.querySelector('.mlist [aria-selected="true"]')); }, [C.pop]);

  const ai = H.chatAi(p), chosen = modelOf(p), effort = effortOf(p), cur = rowOf(ai, chosen), eff = effortChoice(ai, chosen, effort);
  const something = !!text().trim() || C.pending.some((a) => a.name), stop = busy && !something;
  const extras = [C.selfTest ? "Self-test" : "", C.geminiMode ? "Gemini textures" : ""].filter(Boolean);
  const gap = (C.fullAuto && st.ai?.gaps?.[ai]?.full) || "";

  const copying = !p && isDraftCopying();
  let now = null;
  if (busy) now = p.now && p.now === p.startLabel ? <span class="now starting"><AiLogo ai={ai} size={14} />{p.now}</span> : <span class="now">{p.now || "Starting"}</span>;
  else if (copying) now = <span class="now">{draftCopyLine()}</span>;
  else if (C.startingRun && p && C.startingRun === p.id) now = <span class="now">Starting the studio run…</span>;
  else if (st.plugin?.connected && st.plugin.selection?.count && H.isGameProj(p ? p.project : H.curProj)) {
    const it = st.plugin.selection.items || [], first = it[0] ? `${it[0].path.split(".").pop()} (${it[0].class})` : "";
    now = <span class="sel" title="The agent is told what you have selected in Studio.">{`Selected in Studio: ${first}${st.plugin.selection.count > 1 ? " +" + (st.plugin.selection.count - 1) : ""}`}</span>;
  }

  const hits = slash.on ? slashHits(p) : [];
  if (slash.sel >= hits.length) slash.sel = 0;
  const slashList = useRef<HTMLDivElement>(null), slashPill = useRef<HTMLDivElement>(null);
  useSlideOn(slashList, slashPill, "button.sel", slash.sel, hits.map((h) => h.key).join(" "));
  useEffect(() => { const l = slashList.current; if (l) showRow(l, l.querySelector("button.sel")); }, [slash.sel, hits.length]);

  const cs = compactSend(p), modKey = MAC ? "⌘↵" : "Ctrl+Enter";
  const pickSlash = (h: Hit) => { slash.on = false; h.pick(); box.current!.focus(); poke(); };
  const onKey = (e: KeyboardEvent) => {
    if (slash.on && hits.length && !e.isComposing) {
      if (e.key === "ArrowDown" || e.key === "ArrowUp") { e.preventDefault(); slash.sel = (slash.sel + (e.key === "ArrowDown" ? 1 : -1) + hits.length) % hits.length; poke(); return; }
      if (e.key === "Enter" || e.key === "Tab") { e.preventDefault(); pickSlash(hits[slash.sel]); return; }
      if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); slash.on = false; poke(); return; }
    }
    if (e.key === "Escape" && closeBtw(p)) { e.preventDefault(); e.stopPropagation(); return; }
    const mod = MAC ? e.metaKey : e.ctrlKey;
    if (e.isComposing) return;
    if (e.key === "Enter" && mod && e.shiftKey && !e.altKey && p?.q?.items?.length && !p.q.paused) { e.preventDefault(); void steerOldestQueued(p); return; }
    if (e.key === "ArrowUp" && e.altKey && !mod && !e.shiftKey && box.current?.selectionStart === 0 && box.current.selectionEnd === 0 && p?.q?.items?.length) { e.preventDefault(); void editNewestQueued(p); return; }
    if (e.key === "Enter" && mod && !e.shiftKey && !e.altKey && busy && something) { e.preventDefault(); send(followUp !== "steer"); return; }
    if (e.key === "Enter" && !e.shiftKey && !mod) { e.preventDefault(); if (!copying) send(); }
  };

  const pop = (name: string) => (ev: Event) => { ev.stopPropagation(); togglePop(name); };
  const chose = (btn: string) => { closePops(); byId(btn)?.focus(); };
  const popOn = !!C.pop && C.pop !== "account" && !hits.length;
  const menu = (which: string) => {
    if (which === "add") return (
      <div class="menu" id="add-menu" role="menu" aria-label="Add files">
        <button class="opt" id="attach" role="menuitem" onClick={() => { chose("add"); file.current!.click(); }}><span class="tick" /><span><b>Images or documents</b></span></button>
        <button class="opt" id="add-clips" role="menuitem" disabled={!!boxMachine()} onClick={async () => { chose("add"); const r = await api("/api/pick-files", { kind: "clips" }); addClips(r.paths || []); }}><span class="tick" /><span><b>Video clips</b><small>{boxMachine() ? `Only for chats on this ${HERE}.` : "Used where they are, not copied."}</small></span></button>
      </div>
    );
    if (which === "machine") return <MachineMenu p={p} />;
    if (which === "model") return <div class={"menu picker" + (!eff && !accountChoice(p, ai) ? " own" : "")} id="settings-panel" role="dialog" aria-label="AI and model"><Picker p={p} /></div>;
    if (which === "mode") return (
      <div class="menu" id="mode-menu" role="menu" aria-label="Turn options">
        <button class="switch" id="selftest" role="switch" aria-checked={C.selfTest ? "true" : "false"} title="It checks its work with screenshots and playtests and fixes what it finds, up to five rounds." onClick={() => setSelfTest(!C.selfTest)}><span class="track"><span class="knob" /></span><span><span class="swl">Self-test</span><small>Checks its own work and fixes it.</small></span></button>
        <button class="switch" id="gemini" role="switch" aria-checked={C.geminiMode ? "true" : "false"} title="For each texture it shows you a prompt to run in Gemini and waits for the image, instead of drawing its own." onClick={() => setGeminiMode(!C.geminiMode)}><span class="track"><span class="knob" /></span><span><span class="swl">Gemini textures</span><small>Asks you for each texture through Gemini.</small></span></button>
      </div>
    );
    return null;
  };

  return (
    <div class="dock" ref={dock}>
      <ExpertBar h={p} />
      <div class="composer" hidden={helper}>
        <div class="cm-glass" aria-hidden="true" />
        <div class="c-bar">
          <span class="c-picks">
            <span class="pick"><button class="c-add" id="add" aria-haspopup="menu" aria-expanded={C.pop === "add" ? "true" : "false"} aria-controls={C.pop === "add" ? "add-menu" : undefined} aria-label="Add files" title="Add images, documents or video clips. You can also paste them or drop them on the window." onClick={pop("add")}><svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" aria-hidden="true"><path d="M8 3.5v9M3.5 8h9" /></svg></button></span>
            <MachineChip p={p} />
            <span class="pick">
              <button class="chip" id="model" aria-haspopup="dialog" aria-expanded={C.pop === "model" ? "true" : "false"} aria-controls={C.pop === "model" ? "settings-panel" : undefined} onClick={pop("model")}
                title={[H.aiName(ai), cur?.name || "", eff?.on ? EFFORT_NAMES[eff.on] || wayName(eff.on) : ""].filter(Boolean).join(" · ") + ". Press to change the AI, its model or the effort, from your next message."}>
                <AiLogo ai={ai} size={16} /><span id="model-name">{cur ? modelParts(ai, cur.name)[1] : H.aiName(ai)}</span>{eff?.on && <span class="m-eff">{effortWord(eff.on)}</span>}
              </button>
            </span>
            <span class="pick">
              <button class="chip" id="mode" aria-haspopup="menu" aria-expanded={C.pop === "mode" ? "true" : "false"} aria-controls={C.pop === "mode" ? "mode-menu" : undefined} onClick={pop("mode")}
                title={`Full auto: Never asks, and keeps going until done.${extras.length ? ` Also on: ${extras.join(", ")}.` : ""} Press for turn options.`}>
                <span id="mode-name">Full auto</span>{extras.length > 0 && <span class="extra">{"+" + extras.length}</span>}
              </button>
            </span>
          </span>
          <span id="now" title={busy ? p.now || "" : ""}>{now}</span>
          <CompactWake p={p} />
        </div>
        <div class={"atts" + (C.pending.length ? " has" : "")} id="atts">
          {C.pending.map((a) => (
            <div class={"att" + (a.image ? "" : " doc") + (a.name ? "" : " wait")} title={a.label}>
              {a.image ? <img src={a.preview} alt="Attached image" /> : <FileTile label={a.label} />}
              <button aria-label={"Remove " + a.label} onClick={() => removeAtt(a)}><svg width="8" height="8" viewBox="0 0 9 9" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"><path d="M1.5 1.5l6 6M7.5 1.5l-6 6" /></svg></button>
            </div>
          ))}
        </div>
        <input type="file" id="file" ref={file} multiple hidden onChange={(e) => { [...(e.currentTarget.files || [])].forEach(addFile); e.currentTarget.value = ""; }} />
        <div class="c-write">
          <textarea id="box" ref={box} rows={1} autofocus
            placeholder={busy ? (followUp === "steer" ? `Steer it while it works (${modKey} to queue).` : `Add to it while it works (${modKey} to steer).`) : "Ask anything."}
            onInput={() => { slash.on = true; slash.sel = 0; typed(true); }}
            onKeyUp={(e) => { if (slash.on && /^(ArrowLeft|ArrowRight|Home|End)$/.test(e.key)) typed(true); }}
            onClick={() => { if (slash.on) typed(true); }}
            onBlur={() => { if (slash.on) { slash.on = false; poke(); } }}
            onKeyDown={onKey} />
          {busy && something && !/^\/(compact$|btw\b)/i.test(text().trim()) && (
            <button class="c-alt-send" type="button" title={`${followUp === "steer" ? "Queue for next turn" : "Steer right now"} (${modKey})`} onClick={() => send(followUp !== "steer")}>{followUp === "steer" ? "Queue" : "Steer"}</button>
          )}
          <button class={"send" + (stop ? " stop" : busy && followUp === "steer" ? " steer" : "")} id="send"
            aria-label={stop ? "Stop" : busy ? (followUp === "steer" ? "Steer now" : "Send when it finishes") : cs ? cs.label : "Send"}
            title={stop ? "Stop" : busy ? (followUp === "steer" ? `Steer right now (Enter). ${modKey} queues instead.` : `Queue until it finishes (Enter). ${modKey} steers now.`) : cs ? cs.tip : ""}
            disabled={copying || (!busy && !something)} onClick={() => send()}>
            <span class="stars" aria-hidden="true" />
            <svg class="i-send" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M8 13V3M3.5 7.5 8 3l4.5 4.5" /></svg>
            <svg class="i-stop" width="12" height="12" viewBox="0 0 12 12"><rect width="12" height="12" rx="2.5" fill="currentColor" /></svg>
          </button>
        </div>
        <BtwCard key={p?.id || ""} p={p} hide={hits.length > 0 || popOn} />
        <Sprout open={hits.length > 0} id="slash-wrap" kind={SLASH.test(text()) ? "slash" : "at"}>
          <div class="slash on" role="listbox" aria-label={SLASH.test(text()) ? "Commands and skills" : "Files and notes"} onMouseDown={(ev) => ev.preventDefault()}>
            <div class="sl-list" ref={slashList}>
              <div class="slide-hi" ref={slashPill} aria-hidden="true" />
              {hits.map((h, i) => (
                <Fragment key={h.key}>
                  {(i === 0 ? hits.some((x) => x.group !== h.group) : hits[i - 1].group !== h.group) && <p class="sl-h" aria-hidden="true">{h.group}</p>}
                  <button class={i === slash.sel ? "sel" : ""} role="option" aria-selected={i === slash.sel ? "true" : "false"} tabIndex={-1} title={h.tip}
                    onMouseDown={(ev) => ev.preventDefault()} onClick={() => pickSlash(h)}
                    onMouseMove={(ev) => { if (pointerMoved(ev) && slash.sel !== i) { slash.sel = i; poke(); } }}>
                    <code class={h.note ? "nt" : undefined}>{h.code}</code><span>{h.what}</span>
                  </button>
                </Fragment>
              ))}
            </div>
            <div class="how">Up and Down to choose · Enter to pick · Esc to close</div>
          </div>
        </Sprout>
        <Sprout open={popOn} id="pop-wrap" cls="pop" kind={C.pop}>{popOn && <div class="pop-in" key={C.pop}>{menu(C.pop)}</div>}</Sprout>
      </div>
      <p class="aigap" id="ai-gap" hidden={!gap}>{gap}</p>
    </div>
  );
}
