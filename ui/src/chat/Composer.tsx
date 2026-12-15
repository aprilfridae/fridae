import { AiLogo } from "../ui/AiLogo";
import { CopyBtn } from "../ui/controls";
import { Fragment } from "preact";
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { noticeOf, pressOpenCode, pressSignIn } from "../ai";
import { pressServerAiNotice, serverAiNotice } from "../agents/serverModels";
import { MAC } from "../palette/keys";
import { store, useStore } from "../store";
import { isChat } from "../sidebar/model";
import { H } from "./host";
import { poke, useTick } from "./chatStore";
import { keep } from "./keep";
import {
  C, drafts, EFFORT_NAMES, SLASH, effortChoiceFor, resolveRowPick, clampEffort, effortLevelsFor, type AgentComposer, addClips, addFile, closePops, editNewestQueued, effortChoice, effortOf, fit, fuzzy,
  mentionAt, mentionsFor, modelOf, modelParts, modelRows, pickRow, pickerChat, projectOf, putChatLink, putMention, removeAtt, rowOf,
  note, send, setGeminiMode, setSelfTest, setText, skillsFor, steerOldestQueued, switchAi, tellPick, text, togglePop,
  typed, wayName, type EffortChoice, type ModelRow,
} from "./compose";
import { FileTile } from "./Rows";
import { relayout, scrollFromBar } from "./Timeline";
import { pointerMoved, useSlideOn } from "../ui/slide";
import { MachineChip, MachineMenu } from "../remote/Machines";
import { TreeChip, TreeMenu } from "./Tree";
import {
  canMultiModel, clearMultiTargets, compareMode, multiTargetKey, multiTargets, removeTarget, setCompareMode, syncMultiDraft, toggleTarget,
  type MultiTarget,
} from "./multiModel";
import { AccountSection, accountChoice, TICK } from "./AccountChip";
import { boxMachine, boxStatus, draftCopyLine, isDraftCopying, readStatus } from "../remote/remote";
import { HERE } from "../remote/route";
import { CompactWake, compactSend } from "./Context";
import { Sprout } from "./Sprout";
import { FeedbackText, type Feedback } from "./Feedback";
import { BtwCard, closeBtw, openBtw } from "./Btw";
import { jumpToQuoteSource } from "./SelectionBar";
import { formatQuotesForMessage, quotesOf, removeQuote, setQuoteComment, type ReplyQuote } from "./quotes";
import { codePointCount, isInlinePasteShortcut, isSideChatDraft, pastedTextFile, pastedTextNotice, planTextPaste } from "./largePaste";
import { acceptSuggestion, dismissSuggestion, recallKey, stashDraft, stashed, suggestionOf, takeStashed } from "./assist";
import { shortAgo } from "../sidebar/badge";
import { VoiceBar, VoiceDraft, VoiceWave } from "./VoiceBar";
import { ComposerActions, DraftMic } from "./ComposerActions";
import { V, cancelVoice } from "./voiceNote";
import { ScreenIcon, ScreenMenu } from "./SkydiveOverlay";
import { chatSkydive, loadSkydive, modeLabel, saveChatSkydive, skydive } from "./skydive";
import { openRoutines, openSetup } from "../windows";
import { liveVoiceLevel, speakReplyIfWanted, stopVoice, toggleVoice, toggleVoiceMode, toggleVoiceSpeak, voice } from "./voice";

const byId = (id: string) => document.getElementById(id);
export const effortWord = (id: string) => wayName(id);
const EFFORT_TIPS: Record<string, string> = {
  low: "Quick answers, least thinking", medium: "Some thinking", high: "Thinks things through (the usual choice)",
  xhigh: "Extra-high: more thinking for hard problems", max: "Thinks as long as it needs; slowest and uses the most",
  ultra: "Maximum reasoning with automatic task delegation",
  persistent: "Persistent reasoning for long-horizon autonomous work",
};
export const wayTip = (way: string) => {
  const w = way.split("-"), lv = w.find((x) => EFFORT_TIPS[x]);
  return [lv ? EFFORT_TIPS[lv] : w.includes("thinking") ? "" : "The model as it comes", w.includes("thinking") ? "thinks before it answers" : "", w.includes("fast") ? "runs faster (it may use more of your plan)" : ""]
    .filter(Boolean).join(", ").replace(/^./, (c) => c.toUpperCase());
};

const COMMANDS: [string, string, string?][] = [
  ["/swarm", "Run the AI's own swarm (Antigravity's /swarm); its workers and board show beside the chat"],
  ["/goal", "Work autonomously and verify with real tests/checks until done"],
  ["/remember", "Save a tidbit, fact, preference, or decision to permanent memory"],
  ["/recall", "Search permanent memory, notes, and past chats"],
  ["/plan", "Inspect the codebase and draft a step-by-step plan before editing"],
  ["/review", "Run an adversarial correctness & security critic review"],
  ["/cron", "Schedule work and manage jobs in this chat"],
  ["/skills", "Browse & install Hermes-compatible SKILL.md skills"],
  ["/learn", "Save what this chat taught fridae"],
  ["/learn <folder or link>", "Turn docs or code into one skill", "/learn "],
  ["/compact", "Summarize the conversation and reduce context usage"],
  ["/btw", "Ask a side question without interrupting the current turn"],
  ["/voice", "Toggle Voice Control so you can talk or yell hands-free"],
  ["/screen", "Toggle computer use (Skydive) for this chat"],
];
const GAME_COMMANDS: [string, string, string?][] = [
  ["/texture", "A surface material that tiles: stone, wood, metal"],
  ["/particle", "A white shape on clear, for particle effects"],
  ["/decal", "A coloured picture on clear: a crack, a stain, a sign"],
];
const WHOLE = new Set(["/compact", "/learn", "/cron", "/skills", "/voice", "/screen"]);
const PICTURE = new Set(["/texture", "/particle", "/decal"]);
const slash = { on: false, sel: 0, stash: false }, MOST = 40;
type Hit = { key: string; code: string; what: string; group: string; tip?: string; note?: boolean; pick(): void };

function slashHits(p: any): Hit[] {
  const v = text(), project = projectOf(p);
  if (SLASH.test(v)) {
    const q = v.slice(1).toLowerCase(), ai = H.chatAi(p), game = !!project && H.isGameProj(project);
    const baseCmds = COMMANDS.filter(([cmd]) => cmd !== "/cron" || (p && !C.agent));
    const allCmds = game ? baseCmds.concat(GAME_COMMANDS) : baseCmds;
    const cmds: Hit[] = allCmds
      .filter((c) => c[0].startsWith(v.toLowerCase()) || (!!c[2] && v.length > 1 && c[2].startsWith(v.toLowerCase())))
      .map(([cmd, what, put]) => ({
        key: cmd, code: cmd, group: "Commands",
        what: cmd === "/skills" ? "Browse & manage your skills" : PICTURE.has(cmd) ? what + ". Then say what it shows." : what,
        pick: () => {
          if (cmd === "/cron") { setText("", false); closePops(); openRoutines(); return; }
          if (cmd === "/skills") { setText("", false); openSetup("skills"); return; }
          if (cmd === "/btw") { setText("", false); closePops(); openBtw(p); return; }
          if (cmd === "/voice") { setText("", false); closePops(); toggleVoice(); return; }
          if (cmd === "/screen") { setText("", false); closePops(); if (p?.id) void saveChatSkydive(p.id, { enabled: !chatSkydive(p.id).enabled }); else togglePop("screen"); return; }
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
  const dirOf = (f: string) => { const i = f.lastIndexOf("/"); return i < 0 ? "" : f.slice(0, i + 1); };
  const fileHits = files.map((f) => ({ f, s: fuzzy(q, f) })).filter((x) => x.s >= 0).sort((a, b) => b.s - a.s).slice(0, q ? 24 : 10)
    .map(({ f }): Hit => ({ key: "f:" + f, code: f.slice(f.lastIndexOf("/") + 1), what: dirOf(f) || "In the project's folder", group: "Files", tip: f, pick: () => putMention(at.from, f) }));
  const noteHits = notes.map((n) => ({ n, s: fuzzy(q, n.title) })).filter((x) => x.s >= 0).sort((a, b) => b.s - a.s).slice(0, q ? 12 : 6)
    .map(({ n }): Hit => ({ key: "n:" + n.path, code: n.title, what: n.category ? "Note in " + n.category : "Note", group: "Knowledge notes", note: true, tip: n.path, pick: () => putMention(at.from, n.path) }));
  // Other chats: picking one puts its link in the message, which the AI can open and read (chat_read).
  const st = store.get(), seen = new Set<string>([p?.id || ""]);
  const chats = [...st.chats.filter((c) => isChat(c, st.directorChatIds, st.agentChatIds) && c.started).map((c) => ({ id: c.id, name: c.name, when: c.when || 0, project: c.project })),
    ...((st.saved?.chats || []) as any[]).filter((c) => !c.parent && !c.persistent && !c.agent_owner).map((c) => ({ id: c.id as string, name: c.name as string, when: (c.updated || c.ts || 0) as number, project: (c.project || "") as string }))]
    .filter((c) => c.id && c.name && !seen.has(c.id) && !!seen.add(c.id));
  const chatHits = chats.map((c) => ({ c, s: q ? fuzzy(q, c.name) : (c.project === project ? 1 : 0) })).filter((x) => x.s >= 0).sort((a, b) => b.s - a.s || b.c.when - a.c.when).slice(0, q ? 8 : 4)
    .map(({ c }): Hit => ({ key: "c:" + c.id, code: c.name, what: shortAgo(c.when) ? "Chat · " + shortAgo(c.when) : "Chat", group: "Chats", note: true, tip: "Puts a link to this chat in your message, so the AI can read it", pick: () => putChatLink(at.from, c.id, c.name) }));
  return fileHits.concat( chatHits, noteHits).slice(0, MOST);
}

/** The stash as a list in the same popup as commands and mentions: picking one puts it back in the box. */
function stashHits(): Hit[] {
  return stashed().slice(0, MOST).map((x): Hit => ({
    key: "st:" + x.at, code: shortAgo(x.at / 1000) || "now", what: x.text.trim().replace(/\s+/g, " ").slice(0, 160), group: "Stashed prompts", tip: x.text.slice(0, 600),
    pick: () => setText(takeStashed(x.at), true),
  }));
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
  const code = login?.state === "waiting" && login?.code ? String(login.code) : "";
  const text = s && code ? "On the sign-in page, enter this code:" : s?.text || "";
  return <div class="notice" id="model-notice">{s && <span class="nt" key={presses + s.text}><span>{text}</span>{code && <><span class="wg-code">{code}</span><CopyBtn text={code} label="Copy code" /></>}{s.buttons.map(([label, action]) => <NoticeButton machine={m} cat={cat} ai={ai} label={label} action={action} />)}</span>}</div>;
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

export type ModelPickerMulti = {
  allowed: boolean;
  active: boolean;
  selected: MultiTarget[];
  onToggleCompare: () => void;
  onToggleTarget: (row: ModelRow) => void;
  onClear: () => void;
};

export type ModelPickerProps = {
  ais: [string, string][]; ai: string; have: Record<string, boolean>; list: ModelRow[]; chosen: string;
  eff: EffortChoice | null; aiStatus?: any; notice?: any; effortExtra?: any; disabled?: boolean; aiDisabled?: boolean;
  onSwitchAi: (id: string) => void; onPickRow: (r: ModelRow) => void; onPickEffort?: (id: string) => void;
  aiTitle?: (id: string, name: string, missing: boolean) => string;
  ids?: { aiPick?: string; modelMenu?: string; effortWrap?: string; effort?: string };
  multi?: ModelPickerMulti;
};

export function ModelPickerPanel({
  ais, ai, have, list, chosen, eff, aiStatus, notice, effortExtra, disabled, aiDisabled, onSwitchAi, onPickRow, onPickEffort, aiTitle, ids, multi,
}: ModelPickerProps) {
  const [find, setFind] = useState({ ai: "", q: "" });
  const q = find.ai === ai ? find.q : "", words = q.toLowerCase().split(/\s+/).filter(Boolean);
  const shown = list.filter((r) => words.every((w) => (r.id + " " + r.name).toLowerCase().includes(w)));
  let group = "";
  const rail = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const wrap = rail.current!;
    const active = wrap.querySelector<HTMLElement>('[aria-checked="true"]');
    const pill = wrap.querySelector<HTMLElement>(".pk-slide")!;
    pill.hidden = !active;
    if (!active) return;
    const place = () => {
      pill.style.width = active.offsetWidth + "px";
      pill.style.height = active.offsetHeight + "px";
      pill.style.transform = `translate(${active.offsetLeft}px,${active.offsetTop}px)`;
    };
    place();
    const observer = new ResizeObserver(place);
    observer.observe(wrap);
    observer.observe(active);
    return () => observer.disconnect();
  }, [ai, ais.length]);
  const aiLabel = ais.find(([id]) => id === ai)?.[1] || H.aiName(ai);

  return <>
    <div ref={rail} class="pk-ais" id={ids?.aiPick} role="radiogroup" aria-label="Which AI this chat uses">
      <span class="pk-slide" aria-hidden="true" />
      {ais.map(([id, name]) => {
        const picked = multi?.allowed ? multi.selected.filter((t) => t.ai === id).length : 0;
        return (
          <button type="button" key={id} class={"pk-ai" + (have[id] === false ? " missing" : "")} role="radio" aria-checked={id === ai ? "true" : "false"}
            aria-label={name + (picked ? `, ${picked} selected to compare` : "") + (have[id] === false ? ", not installed" : "")} disabled={!!disabled || (!!aiDisabled && id !== ai)} onClick={() => onSwitchAi(id)}
            title={aiTitle ? aiTitle(id, name, have[id] === false) : (id === ai ? `This chat uses ${name}.` : `Use ${name} for this chat.`)}>
            <AiLogo ai={id} size={20} />
            <span class="pk-provider">{name}</span>
            {picked > 0 && <span class="pk-n" aria-hidden="true">{picked}</span>}
          </button>
        );
      })}
    </div>
    <div class="pk-models">
      {notice}
      {multi?.allowed && (
        <div class="pk-multi-bar" role="group" aria-label="Compare models">
          <button type="button" class={"pk-cmp" + (multi.active ? " on" : "")} aria-pressed={multi.active ? "true" : "false"}
            title="Pick several models to send one prompt to each, side by side in separate worktrees."
            onClick={multi.onToggleCompare}>
            <svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" aria-hidden="true"><rect x="1.5" y="1.5" width="3.5" height="9" rx="1" /><rect x="7" y="1.5" width="3.5" height="9" rx="1" /></svg>
            Compare models
          </button>
          {multi.selected.length >= 2 ? (
            <span class="pk-multi-hint">{multi.selected.length} selected · <button type="button" class="linkish" onClick={multi.onClear}>Clear</button></span>
          ) : (
            <span class="pk-multi-hint">Shift+click models to run side-by-side in separate worktrees</span>
          )}
        </div>
      )}
      <div class="model-menu" id={ids?.modelMenu} role="listbox" aria-label="Model">
        <label class="mfind">
          <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" aria-hidden="true"><circle cx="7" cy="7" r="4.5" /><path d="M10.5 10.5 14 14" /></svg>
          <input type="search" placeholder={"Search " + aiLabel + " models"} aria-label="Search models" value={q} onInput={(e) => setFind({ ai, q: e.currentTarget.value })} />
        </label>
        <div class="mlist" key={ai}>
          {!list.length && <p class="m-empty">Its model list has not arrived yet.</p>}
          {list.length > 0 && !shown.length && <p class="m-empty">No model matches.</p>}
          {shown.map((r) => {
            const { id, name, note } = r, single = r.levels ? Object.values(r.levels).includes(chosen) : id === chosen;
            const [g, rest] = modelParts(ai, name, aiStatus), head = g && g !== group ? ((group = g), <p class="mgroup">{g}</p>) : null;
            const inMulti = !!multi?.allowed && multi.selected.some((t) => t.ai === ai && (t.model === id || (!!r.levels && Object.values(r.levels).includes(t.model))));
            const sel = !!multi?.allowed && multi.active ? inMulti : single || inMulti;
            const comparing = !!multi?.allowed && (multi.active || inMulti);
            return (
              <Fragment key={id}>{head}
                <button type="button" class={"pk-m" + (inMulti ? " multi-on" : "")} role="option" aria-selected={sel ? "true" : "false"} disabled={!!disabled}
                  title={comparing ? `${rest} · Click to ${inMulti ? "remove" : "compare"}` : note && note !== id ? `${rest} · ${note}` : rest}
                  onClick={(e) => {
                    if (multi?.allowed && (e.shiftKey || multi.active)) { e.preventDefault(); multi.onToggleTarget(r); return; }
                    onPickRow(r);
                  }}>
                  <AiLogo ai={ai} size={16} /><span class="pk-m-t"><b>{rest}</b>{TICK}{note && note !== id && <small>{note}</small>}</span>
                </button>
              </Fragment>
            );
          })}
        </div>
      </div>
    </div>
    <div class="pk-effort" id={ids?.effortWrap} hidden={!eff && !effortExtra}>
      {effortExtra}
      {eff && <>
        <div class="pk-eh"><span>Effort</span><em>{effortWord(eff.on)}</em></div>
        <div class="pk-er-list" id={ids?.effort} role="radiogroup" aria-label="Effort">
          {eff.levels.map(([id, name]) => <button type="button" key={id} class="pk-er" role="radio" aria-checked={id === eff.on ? "true" : "false"} disabled={!!disabled} title={wayTip(id)} onClick={() => (onPickEffort ? onPickEffort(id) : eff.pick(id))}><span>{name}</span>{TICK}</button>)}
        </div>
      </>}
    </div>
  </>;
}

function choiceFor(p: any, agent?: AgentComposer) {
  const ai = agent?.ai || H.chatAi(p);
  const chosen = agent ? agent.model : modelOf(p), effort = agent?.effort || effortOf(p);
  const eff = agent ? effortChoiceFor(ai, chosen, effort, undefined, (model, way) => {
    const level = way.split("-").find((x) => x in EFFORT_NAMES);
    agent.onPick({ model, effort: level || null });
  }, (id) => agent.onPick({ effort: id })) : effortChoice(ai, chosen, effort);
  return { ai, chosen, effort, eff };
}

const Picker = keep(function PickerBody({ p, agent }: { p: any; agent?: AgentComposer }) {
  p = pickerChat(p);
  const { ai, chosen, effort, eff } = choiceFor(p, agent);
  const list = modelRows(ai), have = H.status.ai?.installed || {};
  const acct = accountChoice(p, ai, undefined, agent?.machine, agent?.account);
  const multiAllowed = canMultiModel(p, agent);
  const draftAccount = () => (C.draftAccount?.ai === ai ? C.draftAccount.name || undefined : undefined);
  const targetForRow = (row: ModelRow): MultiTarget => {
    const choice = resolveRowPick(row, effort, chosen);
    const level = choice.effort || clampEffort(effort, effortLevelsFor(ai, choice.id));
    const label = modelParts(ai, row.name)[1] || row.name || choice.id;
    return { key: multiTargetKey(ai, choice.id), ai, model: choice.id, effort: level, account: draftAccount(), label };
  };
  const primaryTarget = (): MultiTarget | undefined => {
    if (!chosen) return undefined;
    const row = rowOf(ai, chosen);
    const label = row ? modelParts(ai, row.name)[1] || row.name : modelParts(ai, chosen)[1] || chosen;
    return { key: multiTargetKey(ai, chosen), ai, model: chosen, effort: eff?.on || effort, account: draftAccount(), label };
  };
  const selectRow = (row: ModelRow) => {
    if (multiAllowed && (multiTargets().length || compareMode())) { clearMultiTargets(); setCompareMode(false); }
    if (!agent) { void Promise.resolve(pickRow(ai, row, effort, chosen)).then(() => tellPick(p)); return; }
    const choice = resolveRowPick(row, effort, chosen);
    agent.onPick({ model: choice.id, effort: choice.effort || clampEffort(effort, effortLevelsFor(ai, choice.id)) });
  };
  return (
    <div class={"menu picker" + (!eff && !acct ? " own" : "")} id="settings-panel" role="dialog" aria-label="AI and model">
      <ModelPickerPanel
        ais={H.AIS.map(([id,name]: [string,string]): [string,string] => [id,id==="gemini"?"Antigravity":name])} ai={ai} have={have} list={list} chosen={chosen} eff={eff}
        disabled={agent?.saving} aiDisabled={!!agent && !!p?.busy}
        notice={<Notice ai={ai} />} effortExtra={acct ? <AccountSection p={p} ai={ai} machine={agent?.machine} selectedName={agent?.account}
          onPicked={agent ? (a) => agent.onPick({ account: a.name }) : undefined} /> : null}
        ids={{ aiPick: "ai-pick", modelMenu: "model-menu", effortWrap: "effort-wrap", effort: "effort" }}
        multi={multiAllowed ? {
          allowed: true, active: compareMode(), selected: multiTargets(),
          onToggleCompare: () => setCompareMode(!compareMode()),
          onToggleTarget: (row) => toggleTarget(targetForRow(row), primaryTarget()),
          onClear: () => { clearMultiTargets(); setCompareMode(false); },
        } : undefined}
        onSwitchAi={(id) => {
          if (!agent) return switchAi(id, () => byId("model")?.focus());
          if (ai !== id) agent.onPick({ ai: id, model: null, effort: null, account: null });
        }}
        onPickRow={selectRow}
        onPickEffort={(id) => {
          if (agent) { eff?.pick(id); return; }
          if (eff) void Promise.resolve(eff.pick(id)).then(() => tellPick(p));
        }}
        aiTitle={(id, name, missing) => agent
          ? (id === ai ? `${agent.name} uses ${name}.` : `Use ${name} for ${agent.name}.`) + (missing ? ` Not installed on ${agent.serverName}.` : "")
          : (id === ai ? `This chat uses ${name}.` : p?.started ? `Carry on this chat with ${name}. It is handed the chat so far.` : `Use ${name} for this chat.`) + (missing ? ` ${name} is not set up on this computer yet: Settings, Connections says how.` : "")}
      />
    </div>
  );
}, () => C.pop !== "model");

export function showRow(list: Element | null, row: Element | null) {
  if (!list || !row) return;
  const l = list.getBoundingClientRect(), r = row.getBoundingClientRect();
  if (r.top < l.top) list.scrollTop += r.top - l.top; else if (r.bottom > l.bottom) list.scrollTop += r.bottom - l.bottom;
}

function QuoteChip({ q }: { q: ReplyQuote }) {
  const [editing, setEditing] = useState(false);
  const [val, setVal] = useState(q.comment);
  const inputRef = useRef<HTMLInputElement>(null);
  const closed = useRef(true);
  useEffect(() => {
    if (!editing) return;
    const raf = requestAnimationFrame(() => {
      const el = inputRef.current;
      if (!el) return;
      el.focus();
      el.setSelectionRange(el.value.length, el.value.length);
    });
    return () => cancelAnimationFrame(raf);
  }, [editing]);
  const startEdit = () => {
    closed.current = false;
    setVal(q.comment);
    setEditing(true);
  };
  const save = () => {
    if (closed.current) return;
    closed.current = true;
    const next = inputRef.current ? inputRef.current.value : val;
    setVal(next);
    setQuoteComment(q.id, next);
    setEditing(false);
    poke();
  };
  const cancel = () => {
    if (closed.current) return;
    closed.current = true;
    setEditing(false);
    poke();
  };
  const preview = q.text.replace(/\s+/g, " ").trim();
  return (
    <div class={"c-quote" + (editing ? " editing" : "")}>
      <span class="cq-spine" aria-hidden="true" />
      <div class="cq-body">
        <button type="button" class="cq-text" title={q.rowKey ? "Jump to the reply this came from" : preview} onClick={() => jumpToQuoteSource(q.rowKey)}>
          <span class="cq-clamp">{preview}</span>
        </button>
        {editing ? (
          <input ref={inputRef} class="cq-edit" type="text" value={val} placeholder="Add a note…" aria-label="Comment on this quote"
            onInput={(e) => setVal(e.currentTarget.value)}
            onBlur={save}
            onKeyDown={(e) => {
              if (e.key === "Enter" && !e.isComposing) { e.preventDefault(); save(); }
              else if (e.key === "Escape" && !e.isComposing) { e.preventDefault(); e.stopPropagation(); cancel(); }
            }} />
        ) : q.comment ? (
          <div class="cq-comment">{q.comment}</div>
        ) : null}
      </div>
      <span class="cq-acts">
        <button type="button" class="cq-btn" aria-label={q.comment ? "Edit comment" : "Add comment"} title={q.comment ? "Edit comment" : "Add comment"} aria-pressed={editing ? "true" : "false"}
          onMouseDown={(e) => e.preventDefault()} onClick={() => { if (editing) cancel(); else startEdit(); }}>
          <svg width="12" height="12" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M11.3 2.7a1.5 1.5 0 0 1 2.1 2.1L6 12.2l-2.8.6.6-2.8 7.5-7.3Z" /></svg>
        </button>
        <button type="button" class="cq-btn" aria-label="Remove quote" title="Remove quote" onMouseDown={(e) => e.preventDefault()} onClick={() => { removeQuote(q.id); poke(); }}>
          <svg width="11" height="11" viewBox="0 0 10 10" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" aria-hidden="true"><path d="M2 2l6 6M8 2 2 8" /></svg>
        </button>
      </span>
    </div>
  );
}

function QuotesTray({ quotes }: { quotes: ReplyQuote[] }) {
  const open = quotes.length > 0;
  const wrapRef = useRef<HTMLDivElement>(null);
  const innerRef = useRef<HTMLDivElement>(null);
  const kept = useRef<ReplyQuote[]>([]);
  const mountedOpen = useRef(false);
  if (open) kept.current = quotes;
  const [shown, setShown] = useState(open);
  if (open && !shown) setShown(true);

  useEffect(() => {
    if (open) return;
    mountedOpen.current = false;
    if (!shown) return;
    const t = window.setTimeout(() => { kept.current = []; setShown(false); }, 280);
    return () => clearTimeout(t);
  }, [open, shown]);

  useLayoutEffect(() => {
    const wrap = wrapRef.current, inner = innerRef.current;
    if (!wrap) return;
    let raf = 0;
    const sync = () => {
      if (!open) { wrap.style.height = "0px"; return; }
      if (inner) wrap.style.height = inner.offsetHeight + "px";
    };
    if (open && !mountedOpen.current) {
      mountedOpen.current = true;
      wrap.style.height = "0px";
      void wrap.offsetHeight;
      raf = requestAnimationFrame(sync);
    } else {
      sync();
    }
    if (!inner || !open) return () => cancelAnimationFrame(raf);
    const ro = new ResizeObserver(sync);
    ro.observe(inner);
    return () => { cancelAnimationFrame(raf); ro.disconnect(); };
  }, [open, shown, quotes]);

  if (!open && !shown) return null;
  const list = open ? quotes : kept.current;
  return (
    <div ref={wrapRef} class={"c-quotes-morph" + (open ? " open" : "")} aria-hidden={!open} inert={!open}>
      <div ref={innerRef} class="c-quotes" id="quotes" aria-label="Quoted passages">
        {list.map((q) => <QuoteChip key={q.id} q={q} />)}
      </div>
    </div>
  );
}

export function Dock({ agent, relayoutRef }: { agent?: AgentComposer; relayoutRef?: { current: () => void } }) {
  useTick();
  const followUp = useStore((s) => s.followUp), p = H.agents.get(agent?.chatId ?? H.current), busy = !!p?.busy, helper = H.isHelper(p), st = H.status;
  const v = voice.use();
  skydive.use();
  const skKey = p?.id || "__draft__";
  const skCfg = chatSkydive(skKey);
  useEffect(() => { if (p?.id) void loadSkydive(p.id); else void loadSkydive(); }, [p?.id]);
  const dock = useRef<HTMLDivElement>(null), box = useRef<HTMLTextAreaElement>(null), file = useRef<HTMLInputElement>(null);
  const inlinePaste = useRef(false);
  const wasBusyRef = useRef<{ id: string; busy: boolean }>({ id: "", busy: false });

  useEffect(() => {
    const onGlobalKey = (e: KeyboardEvent) => {
      if (e.altKey && !e.ctrlKey && !e.metaKey && !e.shiftKey && (e.key === "v" || e.key === "V" || e.code === "KeyV")) {
        e.preventDefault();
        if (!V.get().on) toggleVoice();
      } else if (e.key === "Escape" && voice.get().on) {
        e.preventDefault();
        stopVoice();
      }
    };
    window.addEventListener("keydown", onGlobalKey);
    return () => window.removeEventListener("keydown", onGlobalKey);
  }, []);

  // Optional Voice Reply: when a turn finishes and Speak is toggled on, read the latest reply aloud.
  useEffect(() => {
    const id = p?.id || "";
    const prev = wasBusyRef.current;
    wasBusyRef.current = { id, busy };
    if (!v.speak || !id || prev.id !== id || !prev.busy || busy) return;
    const rows: any[] = p?.rows || p?.log || [];
    for (let i = rows.length - 1; i >= 0; i--) {
      const row = rows[i];
      if (row && (row.kind === "assistant" || row.k === "say" || row.role === "assistant")) {
        const txt = String(row.text ?? row.d?.text ?? row.content ?? "");
        if (txt.trim()) { speakReplyIfWanted(id, String(row.id ?? i), txt); break; }
      }
    }
  }, [p?.id, busy, v.speak]);

  useLayoutEffect(() => {
    const field = box.current!, release = drafts.mount(agent?.chatId || "", field);
    C.agent = agent || null;
    slash.on = slash.stash = false;
    closePops();
    const liveKey = field.dataset.draftKey || "fridae_live_draft";
    try {
      const raw = sessionStorage.getItem(liveKey) || localStorage.getItem(liveKey);
      if (raw && box.current && !box.current.value) {
        sessionStorage.removeItem(liveKey);
        localStorage.removeItem(liveKey);
        const d = JSON.parse(raw);
        if (d && typeof d.v === "string" && (!d.at || Date.now() - d.at < 120_000)) {
          box.current.value = d.v;
          if (typeof d.s === "number" && typeof d.e === "number") box.current.setSelectionRange(d.s, d.e);
        }
      }
    } catch {}
    // Rewrap the draft when the mic, other actions or viewport change the available width.
    let lastWidth = 0, fitFrame = 0;
    const d = dock.current!, ro = new ResizeObserver(() => {
      const width = field.clientWidth;
      if (width !== lastWidth) {
        lastWidth = width;
        cancelAnimationFrame(fitFrame);
        if (width && field.value) fitFrame = requestAnimationFrame(() => {
          if (C.box === field && field.clientWidth) fit();
        });
      }
      d.parentElement?.style.setProperty("--dock-h", d.offsetHeight + "px");
      (relayoutRef?.current || relayout)();
    });
    ro.observe(d); ro.observe(field); fit();
    const out = (ev: MouseEvent) => { if (!ev.composedPath().some((n: any) => n.classList?.contains("pick") || n.id === "pop-wrap")) closePops(); };
    document.addEventListener("click", out);
    return () => {
      cancelAnimationFrame(fitFrame); ro.disconnect(); document.removeEventListener("click", out);
      if (C.box === field) { closePops(); C.agent = null; }
      release();
    };
  }, [agent?.chatId]);
  useLayoutEffect(() => { if (box.current === C.box) C.agent = agent || null; }, [agent]);
  useEffect(() => { const m = C.pop === "model" && byId("model-menu"); if (m) showRow(m.querySelector(".mlist"), m.querySelector('.mlist [aria-selected="true"]')); }, [C.pop]);

  const { ai, chosen, eff } = choiceFor(p, agent), cur = rowOf(ai, chosen);
  const multiOk = canMultiModel(p, agent);
  const targets = multiOk ? multiTargets() : [];
  const multiActive = targets.length >= 2;
  useEffect(() => {
    const proj = !agent && !p?.started && H.curProj ? String(H.curProj) : "";
    const home = proj && (typeof H.isHome === "function" ? !!H.isHome(proj) : /~$/.test(proj));
    syncMultiDraft(home ? "" : proj, !!agent || !!p?.started);
  }, [agent?.chatId, p?.id, p?.started, H.current, H.curProj, H.draftOn, H.view]);
  const quotes = quotesOf();
  const something = !!text().trim() || quotes.length > 0 || C.pending.length > 0, stop = busy && !something, vn = V.use();
  const canDictate = !v.on && v.phase !== "transcribing";
  const mic = canDictate && !something && !C.pending.length;
  const draftMic = canDictate && !mic && !vn.on;
  // Measure only after the hidden textarea is back in layout.
  const wasDictating = useRef(false);
  useLayoutEffect(() => {
    if (wasDictating.current && !vn.on && box.current?.value) {
      fit();
      box.current.focus();
    }
    wasDictating.current = vn.on;
  }, [vn.on]);
  // Never let audio or a late partial follow the user into another conversation.
  useLayoutEffect(() => () => {
    cancelVoice();
    if (voice.get().on || voice.get().phase === "transcribing") stopVoice(true);
  }, [agent?.chatId ?? H.current, H.curProj, H.view]);
  useEffect(() => {
    window.addEventListener("pagehide", cancelVoice);
    return () => window.removeEventListener("pagehide", cancelVoice);
  }, []);
  const extras = [C.selfTest ? "Self-test" : "", C.geminiMode ? "Gemini textures" : ""].filter(Boolean);
  const gap = (C.fullAuto && st.ai?.gaps?.[ai]?.full) || "";

  const copying = !p && isDraftCopying();
  const uploading = C.pending.some(a => !a.name && !a.failed);
  let now = null;
  if (busy) now = p.now && p.now === p.startLabel ? <span class="now starting"><AiLogo ai={ai} size={14} /><span class="starting-label">{p.now}</span></span> : <span class="now">{p.now || "Starting"}</span>;
  else if (copying) now = <span class="now">{draftCopyLine()}</span>;
  else if (st.plugin?.connected && st.plugin.selection?.count && H.isGameProj(p ? p.project : H.curProj)) {
    const it = st.plugin.selection.items || [], first = it[0] ? `${it[0].path.split(".").pop()} (${it[0].class})` : "";
    now = <span class="sel" title="The agent is told what you have selected in Studio.">{`Selected in Studio: ${first}${st.plugin.selection.count > 1 ? " +" + (st.plugin.selection.count - 1) : ""}`}</span>;
  }

  const hits = !vn.on && slash.on ? (slash.stash ? stashHits() : slashHits(p)) : [];
  const sug = vn.on || hits.length ? "" : suggestionOf(p);
  if (slash.sel >= hits.length) slash.sel = 0;
  const slashList = useRef<HTMLDivElement>(null), slashPill = useRef<HTMLDivElement>(null);
  useSlideOn(slashList, slashPill, "button.sel", slash.sel, hits.map((h) => h.key).join(" "));
  useEffect(() => { const l = slashList.current; if (l) showRow(l, l.querySelector("button.sel")); }, [slash.sel, hits.length]);

  const cs = compactSend(p), modKey = MAC ? "⌘↵" : "Ctrl+Enter";
  const pickSlash = (h: Hit) => { slash.on = false; slash.stash = false; h.pick(); box.current!.focus(); poke(); };
  // Ctrl/Cmd+S: a draft goes to the stash; from an empty box the stash comes back (one: straight in, more: a list).
  const stashKey = () => {
    if (text().trim() || quotesOf().length) { const n = stashDraft(); H.say(`Stashed. ${MAC ? "⌘S" : "Ctrl+S"} in the empty box brings it back${n > 1 ? ` (${n} stashed)` : ""}.`); poke(); return; }
    const all = stashed();
    if (!all.length) { H.say(`Nothing is stashed. ${MAC ? "⌘S" : "Ctrl+S"} puts what you have typed aside for later.`); return; }
    if (all.length === 1) { setText(takeStashed(all[0].at), true); poke(); return; }
    closePops(); slash.on = true; slash.stash = true; slash.sel = 0; poke();
  };
  const onKey = (e: KeyboardEvent) => {
    inlinePaste.current = isInlinePasteShortcut(e);
    // A held Finish key must not also send when focus returns to the draft.
    if (e.key === "Enter" && e.repeat && !e.shiftKey && !e.isComposing) { e.preventDefault(); return; }
    if (slash.on && hits.length && !e.isComposing) {
      if (e.key === "ArrowDown" || e.key === "ArrowUp") { e.preventDefault(); slash.sel = (slash.sel + (e.key === "ArrowDown" ? 1 : -1) + hits.length) % hits.length; poke(); return; }
      if (e.key === "Enter" || e.key === "Tab") { e.preventDefault(); pickSlash(hits[slash.sel]); return; }
      if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); slash.on = false; slash.stash = false; poke(); return; }
    }
    if (e.key === "Escape" && closeBtw(p)) { e.preventDefault(); e.stopPropagation(); return; }
    const mod = MAC ? e.metaKey : e.ctrlKey;
    if (e.isComposing || e.keyCode === 229) return;
    const bare = !e.metaKey && !e.ctrlKey && !e.altKey && !e.shiftKey;
    if (sug && bare && (e.key === "Tab" || e.key === "ArrowRight")) { e.preventDefault(); acceptSuggestion(p); poke(); return; }
    if (sug && e.key === "Escape") { e.preventDefault(); e.stopPropagation(); dismissSuggestion(p); return; }
    if (bare && (e.key === "ArrowUp" || e.key === "ArrowDown") && recallKey(p, e.key === "ArrowUp")) { e.preventDefault(); poke(); return; }
    if (mod && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "s") { e.preventDefault(); stashKey(); return; }
    if (e.key === "Enter" && mod && e.shiftKey && !e.altKey && p?.q?.items?.length && !p.q.paused) { e.preventDefault(); void steerOldestQueued(p); return; }
    if (e.key === "ArrowUp" && e.altKey && !mod && !e.shiftKey && box.current?.selectionStart === 0 && box.current.selectionEnd === 0 && p?.q?.items?.length) { e.preventDefault(); void editNewestQueued(p); return; }
    if (e.key === "Enter" && mod && !e.shiftKey && !e.altKey && busy && something) { e.preventDefault(); send(followUp !== "steer"); return; }
    if (e.key === "Enter" && !e.shiftKey && !mod) { e.preventDefault(); if (!copying) send(); }
  };

  const onPaste = (e: ClipboardEvent) => {
    const inline = inlinePaste.current;
    inlinePaste.current = false;
    if (inline) return;
    const cd = e.clipboardData;
    if (!cd) return;
    // Existing file/image paste handling owns anything with files (screenshots, copied files).
    if (cd.files?.length) return;
    const items = cd.items ? Array.from(cd.items) : [];
    if (items.some((it) => it.kind === "file")) return;
    const pasted = cd.getData("text/plain");
    if (!pasted) return;
    const field = box.current;
    if (!field || field !== C.box) return;
    const quoted = formatQuotesForMessage(quotesOf(), "");
    const extraChars = quoted ? codePointCount(quoted) + 2 : 0;
    const plan = planTextPaste({
      text: pasted, currentValue: field.value, selectionStart: field.selectionStart, selectionEnd: field.selectionEnd,
      sideChat: isSideChatDraft(field.value, !!p?.btw?.open), extraChars,
    });
    if (!plan.attach) return;
    const pastedFile = pastedTextFile(pasted, C.pending.map((a) => a.label));
    if (!addFile(pastedFile)) return; // Keep the default paste if the attachment could not be accepted.
    e.preventDefault();
    note(pastedTextNotice(pastedFile.name, plan.reason, MAC));
  };

  const pop = (name: string) => (ev: Event) => { ev.stopPropagation(); togglePop(name); };
  const chose = (btn: string) => { closePops(); byId(btn)?.focus(); };
  const popOn = !!C.pop && C.pop !== "account" && !hits.length;
  const btwActive = !!p?.btw?.open && !hits.length && !popOn;
  const btwText = !!text().trim();
  const menu = (which: string) => {
    if (which === "add") return (
      <div class="menu" id="add-menu" role="menu" aria-label="Add files">
        <button class="opt" id="attach" role="menuitem" onClick={() => { chose("add"); file.current!.click(); }}><span class="tick" /><span><b>Attach files</b></span></button>
        <button class="opt" id="add-clips" role="menuitem" disabled={!!boxMachine()} onClick={async () => { chose("add"); const r = await api("/api/pick-files", { kind: "clips" }); if (C.box && box.current === C.box) addClips(r.paths || []); }}><span class="tick" /><span><b>Video clips</b><small>{boxMachine() ? `Only for chats on this ${HERE}.` : "Used where they are, not copied."}</small></span></button>
      </div>
    );
    if (which === "machine") return <MachineMenu p={p} />;
    if (which === "tree") return <TreeMenu p={p} />;
    if (which === "model") return <Picker p={p} agent={agent} />;
    if (which === "screen") return <ScreenMenu chatId={skKey} />;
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
        <div class="c-bar" onWheel={scrollFromBar}>
          <span class="c-picks">
            <span class="pick"><button class="c-add" id="add" aria-haspopup="menu" aria-expanded={C.pop === "add" ? "true" : "false"} aria-controls={C.pop === "add" ? "add-menu" : undefined} aria-label="Add files" title={`Add images, documents or video clips. You can also paste them or drop them on the window. Long text becomes a .txt file; ${MAC ? "⌘⇧V" : "Ctrl+Shift+V"} pastes it inline.`} onClick={pop("add")}><svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" aria-hidden="true"><path d="M8 3.5v9M3.5 8h9" /></svg></button></span>
            <MachineChip p={p} serverName={agent?.serverName} onServer={agent?.onMachine} />
            <TreeChip p={p} />
            <span class="pick">
              <button class="chip" id="model" aria-haspopup="dialog" aria-expanded={C.pop === "model" ? "true" : "false"} aria-controls={C.pop === "model" ? "settings-panel" : undefined} onClick={pop("model")}
                title={multiActive
                  ? `${targets.map((t) => t.label).join(" · ")}. Each runs in its own worktree. Press to change.`
                  : [H.aiName(ai), cur?.name || "", eff?.on ? EFFORT_NAMES[eff.on] || wayName(eff.on) : ""].filter(Boolean).join(" · ") + ". Press to change the AI, its model or the effort, from your next message."}>
                {multiActive ? (
                  <>
                    {targets.slice(0, 3).map((t) => <AiLogo key={t.key} ai={t.ai} size={14} cls="mm-logo" />)}
                    <span id="model-name">{targets.length} models</span>
                  </>
                ) : (
                  <>
                    <AiLogo ai={ai} size={16} /><span id="model-name">{cur ? modelParts(ai, cur.name)[1] : agent?.model || H.aiName(ai)}</span>{eff?.on && <span class="m-eff">{effortWord(eff.on)}</span>}
                  </>
                )}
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
            <div class={"att" + (a.image ? "" : " doc") + (a.name ? "" : " wait")} title={a.name ? a.label : `${a.label} (${a.progress ?? 0}%)`}>
              {a.image ? <img src={a.preview} alt="Attached image" /> : <FileTile label={a.label} bytes={a.file?.size} />}
              {!a.name && typeof a.progress === "number" && (
                <>
                  <span class="att-pct" aria-hidden="true">{a.progress}%</span>
                  <span class="att-prog" aria-hidden="true"><i style={{ width: a.progress + "%" }} /></span>
                </>
              )}
              <button aria-label={"Remove " + a.label} onClick={() => removeAtt(a)}><svg width="14" height="14" viewBox="0 0 24 24" fill="currentColor" fill-rule="evenodd" aria-hidden="true"><path d="M12 1A11 11 0 1 0 12 23A11 11 0 1 0 12 1M7 9L9 7L12 10L15 7L17 9L14 12L17 15L15 17L12 14L9 17L7 15L10 12Z"/></svg></button>
            </div>
          ))}
        </div>
        <input type="file" id="file" ref={file} multiple hidden onChange={(e) => { [...(e.currentTarget.files || [])].forEach(addFile); e.currentTarget.value = ""; }} />
        {multiActive && (
          <div class="c-multi" id="multi-strip" aria-label="Models to compare">
            <div class="c-multi-list">
              {targets.map((t) => (
                <span class="c-multi-chip" key={t.key} title={`${t.label}${t.effort ? " · " + t.effort : ""}`}>
                  <AiLogo ai={t.ai} size={13} />
                  <span>{t.label}</span>
                  <button type="button" aria-label={"Remove " + t.label} title={"Remove " + t.label} onClick={() => removeTarget(t.key)}>
                    <svg width="10" height="10" viewBox="0 0 10 10" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" aria-hidden="true"><path d="M2 2l6 6M8 2 2 8" /></svg>
                  </button>
                </span>
              ))}
            </div>
            <span class="c-multi-tag">Each in its own worktree</span>
            <button type="button" class="linkish c-multi-clear" onClick={() => { clearMultiTargets(); setCompareMode(false); }}>Clear</button>
          </div>
        )}
        <QuotesTray quotes={quotes} />
        <div class={"c-write" + (vn.on ? " voice" : "")}>
          {vn.on && <VoiceDraft v={vn} />}
          <textarea id="box" ref={box} rows={1} autofocus={!agent}
            aria-label={btwActive ? "Ask a side question" : agent ? "Message " + agent.name : undefined}
            data-draft-key={agent ? "fridae_live_draft:" + agent.chatId : undefined}
            placeholder={btwActive ? (p.btw.draftQuote ? "Ask about the highlighted text…" : "Ask a side question…") : sug ? "" : busy ? (followUp === "steer" ? `Steer it while it works (${modKey} to queue).` : `Add to it while it works (${modKey} to steer).`) : agent ? "Message " + agent.name : "Ask anything."}
            aria-description={!btwActive && sug ? `Suggested next message: ${sug}. Press Tab to use it.` : undefined}
            onInput={() => { slash.on = true; slash.stash = false; slash.sel = 0; typed(true); }}
            onKeyUp={(e) => { if (e.key === "v" || e.key === "V") inlinePaste.current = false; if (slash.on && /^(ArrowLeft|ArrowRight|Home|End)$/.test(e.key)) typed(true); }}
            onClick={() => { if (slash.on) typed(true); }}
            onPaste={onPaste}
            onBlur={() => { inlinePaste.current = false; if (slash.on) { slash.on = false; slash.stash = false; poke(); } }}
            onKeyDown={onKey} />
          {!btwActive && sug && (
            <span class="c-ghost" key={sug} aria-hidden="true">
              <span class="c-ghost-t">{sug}</span>
              <button type="button" class="sb-kbd c-ghost-k" tabIndex={-1} title="Use this as your message (Tab). Esc hides it." onMouseDown={(ev) => ev.preventDefault()} onClick={() => { acceptSuggestion(p); poke(); }}>Tab</button>
            </span>
          )}
          {!btwActive && busy && something && !/^\/(compact$|btw\b)/i.test(text().trim()) && (
            <button disabled={uploading} class="c-alt-send" type="button" title={`${followUp === "steer" ? "Queue for next turn" : "Steer right now"} (${modKey})`} onClick={() => send(followUp !== "steer")}>{followUp === "steer" ? "Queue" : "Steer"}</button>
          )}
          {draftMic && <DraftMic />}
          <span class="pick c-screen-pick">
            <button type="button" class={"send c-screen-btn" + (skCfg.enabled ? " sk-on" : "")} id="screen"
              aria-haspopup="dialog" aria-expanded={C.pop === "screen" ? "true" : "false"} aria-controls={C.pop === "screen" ? "screen-menu" : undefined}
              aria-label={skCfg.enabled ? `Computer use on (${modeLabel(skCfg.mode)})` : "Computer use"}
              title={skCfg.enabled ? `Computer use: ${modeLabel(skCfg.mode)}${skCfg.scope === "private" && skCfg.target_app ? " · " + skCfg.target_app : ""}. Esc × 2 stops immediately.` : "Computer use (off). Press to let this chat see and act on your screen."}
              onClick={pop("screen")}>
              <span class="stars" aria-hidden="true" />
              {ScreenIcon}
            </button>
          </span>
          <ComposerActions v={vn} mic={mic} stop={btwActive ? false : stop} steer={!btwActive && busy && followUp === "steer"}
            label={btwActive ? "Ask side question" : busy ? (followUp === "steer" ? "Steer now" : "Send when it finishes") : multiActive ? `Send to ${targets.length} models` : cs ? cs.label : "Send"}
            title={btwActive ? "Ask aside (Enter). Esc closes side questions." : busy ? (followUp === "steer" ? `Steer right now (Enter). ${modKey} queues instead.` : `Queue until it finishes (Enter). ${modKey} steers now.`) : multiActive ? `Send this prompt to ${targets.length} models, each in its own worktree (Enter).` : cs ? cs.tip : ""}
            disabled={btwActive ? !btwText : uploading || copying || (!!agent?.saving && !stop) || (!busy && !something)} onSend={() => send()} />
        </div>
        <VoiceBar v={vn} />
        <BtwCard key={p?.id || ""} p={p} hide={hits.length > 0 || popOn} />
        <Sprout open={(v.on || v.phase === "transcribing") && hits.length === 0 && !popOn} id="voice-wrap" cls="voice-sprout" kind="voice">
          <div class="voice-bar" role="status" aria-live="polite">
            <VoiceWave compact cls="v-wave-canvas" level={liveVoiceLevel} />
            <span class="v-copy">
              {v.status ? v.status
                : v.phase === "transcribing" ? "Transcribing…"
                : v.phase === "speaking" ? "Speaking reply…"
                : v.interim ? v.interim
                : v.mode === "handsfree" ? "Listening — auto-sends on pause"
                : "Listening — say “send it” or press Enter"}
            </span>
            <button type="button" class={"v-pill" + (v.mode === "handsfree" ? " on" : "")} aria-pressed={v.mode === "handsfree" ? "true" : "false"}
              title="Automatically send after a short pause so you can talk hands-free" onClick={() => toggleVoiceMode()}>Auto-send</button>
            <button type="button" class={"v-ico" + (v.speak ? " on" : "")} aria-pressed={v.speak ? "true" : "false"}
              aria-label={v.speak ? "Turn off voice replies" : "Read replies aloud"} title={v.speak ? "Voice replies on" : "Read replies aloud"}
              onClick={() => toggleVoiceSpeak()}>
              <svg width="14" height="14" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
                {v.speak
                  ? <path d="M3 9v6h4l5 4.5V4.5L7 9H3Zm13.5 3a4.5 4.5 0 0 0-2.5-4.03v8.05A4.49 4.49 0 0 0 16.5 12ZM14 3.23v2.06a7 7 0 0 1 0 13.42v2.06c4.01-.91 7-4.49 7-8.77s-2.99-7.86-7-8.77Z" />
                  : <path d="M3 9v6h4l5 4.5V4.5L7 9H3Zm13.59 3 2.7 2.7-1.41 1.41L15.17 13.4l-2.7 2.7-1.42-1.41 2.71-2.7-2.71-2.7 1.42-1.41 2.7 2.7 2.71-2.7 1.41 1.41L16.59 12Z" />}
              </svg>
            </button>
            <button type="button" class="v-stop" onClick={() => stopVoice()}>Done</button>
          </div>
        </Sprout>
        <Sprout open={hits.length > 0} id="slash-wrap" kind={SLASH.test(text()) ? "slash" : "at"}>
          <div class="slash on" role="listbox" aria-label={slash.stash ? "Stashed prompts" : SLASH.test(text()) ? "Commands and skills" : "Files and notes"} onMouseDown={(ev) => ev.preventDefault()}>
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
        <ComposerPopup key={p?.id || ""} blocked={hits.length > 0} kind={popOn ? C.pop : ""}>
          {popOn && <div class="pop-in" key={C.pop}>{menu(C.pop)}</div>}
        </ComposerPopup>
      </div>
      <p class="aigap" id="ai-gap" hidden={!gap}>{gap}</p>
    </div>
  );
}

// Keep a single Sprout mounted so a rejected switch retargets the picker in place.
function ComposerPopup({ blocked, kind, children }: { blocked: boolean; kind: string; children: any }) {
  const target = useRef<HTMLSpanElement>(null);
  const [message, setMessage] = useState<Feedback | null>(null);
  useLayoutEffect(() => {
    const node = target.current!;
    const show = (e: Event) => setMessage((e as CustomEvent<Feedback>).detail);
    node.addEventListener("feedback", show);
    return () => node.removeEventListener("feedback", show);
  }, []);
  useEffect(() => {
    if (!message || blocked || kind) return;
    const timer = setTimeout(() => setMessage(null), message.more ? 8000 : 6000);
    return () => clearTimeout(timer);
  }, [message, blocked, kind]);
  // A reopened menu replaces the previous notice. Don't replay it on dismissal.
  useLayoutEffect(() => { if (kind) setMessage(null); }, [kind]);
  const feedback = !kind && !!message && !blocked;
  return <>
    <span hidden data-composer-feedback ref={target} />
    <Sprout open={!!kind || feedback} id="pop-wrap" cls={feedback ? "pop feedback" : "pop"} kind={kind || "feedback"}>
      {kind ? children : message && <FeedbackText text={message.text} more={message.more} />}
    </Sprout>
  </>;
}
