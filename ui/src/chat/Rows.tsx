import { useStore } from "../store";
import { shortsEnabled } from "../promos/model";
import { Listen } from "../promos/VoiceControls";
import { replyText } from "../promos/voice";
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { api, reqId, withToken } from "../api";
import { zoom } from "../review/zoom";
import { Waiting } from "../review/Waiting";
import { pressAt, signInView } from "../ai";
import { host } from "../host";
import { SignInSteps } from "../ui/SignInSteps";
import { H } from "./host";
import { BotHello, ChiefHello, ProjectBotFace } from "../manager/ProjectBotFace";
import { engines, isChief } from "../bots/page";
import { byBot, managerByChat, managers } from "../manager/model";
import { canSteer } from "./busySend";
import { revealRow } from "./Timeline";
import { askNight, loadOlder, drop, fresh, frontCard, nightOpen, paintNightTag, partChanged, tlOf, toLatest, touch, useChatStatusTick, useTick, type Part, type Row } from "./chatStore";
import { Coffee, errorCopy } from "../ui/Coffee";
import { sendOpts, togglePop } from "./compose";
import { fileCard, md, voiceCard } from "./md";
import { patchStreamingProse, resetStreamingProse } from "./streamMd";
import { wireHtmlPreviews } from "./htmlPreview";
import { wireDiagrams } from "./diagram";
import { canRewind, forkFrom, goOn, resendFrom } from "./convo";
import { canGoOn } from "./cutOff";
import { keep } from "./keep";
import { StartCard } from "./StartCard";
import { AppCard } from "./AppCard";
import { Question } from "./Question";
import { SecretCard } from "./SecretCard";
import { legacyGrok } from "./grok";
import { BotWidget } from "./BotWidget";
import { GrokCard, Pages, RecentCards } from "./GrokCard";
import { counted, known, openLink, openPage, wireChips, type Link } from "./appTools";
import { compactWords } from "./compact";
import { SHRINK } from "./Context";
import { BUSY_MS, Pace } from "../motion";
import { NowLine, Shine } from "./Twinkle";
import { doingOf, sinceOf, sumOf, turnRows } from "./doing";
import { Settled, blocksOf } from "./Settled";
import { PastChats, isPastChats } from "./PastChats";
import { LearnedChip } from "./Learned";
import { boxStatus, draftTargetFor, readStatus } from "../remote/remote";
import { machineOf, nameOf } from "../remote/route";
import { stroke } from "../ui/icons";
import { clamp, halt, quiet, still } from "../util";

function queueCall(ev: Event, path: string, agent: string, qid: string, what: string, more: { interrupt?: true } = {}) {
  const b = ev.currentTarget as HTMLButtonElement;
  if (b.disabled) return;
  b.disabled = true;
  if (path === "/api/send-now") { const p = H.agents.get(agent); if (p) toLatest(tlOf(p)); }
  const failed = (why?: string) => H.say(`${what} didn't work${why ? ": " + why : "."} Try again.`);
  api(path, { agent, qid, ...more }).then((r: any) => { if (r?.ok === false) failed(typeof r.error === "string" ? r.error : ""); }, () => failed()).then(() => { b.disabled = false; });
}

const en = (x: { born: number; wasStreaming?: boolean }) => (fresh(x.born) && !x.wasStreaming ? " enter" : "");
export const FOLD = stroke(9, 9, 1.5, "M3 1.5l3 3-3 3");
export const FileTile = ({ label, href, bytes }: { label: string; href?: string; bytes?: number }) =>
  <span class="fc-wrap" dangerouslySetInnerHTML={{ __html: fileCard(label, href, bytes) }} />;
const isProseVisible = (el: HTMLElement) =>
  el.isConnected && (typeof document === "undefined" || !document.hidden) && !["setup", "usage"].some((c) => document.body.classList.contains(c))
    && !el.closest("[hidden]");

// Remember geometry only, never the image bytes. History rows are detached
// and remounted as the scroll window moves. Size them before the first layout.
const imageSizes = new Map<string, [number, number]>();
function preparePreview(img: HTMLImageElement | null) {
  if (!img) return;
  const key = img.src.split("?")[0];
  const remember = () => {
    img.onload = img.onerror = null;
    img.style.width = img.style.aspectRatio = "";
    if (!img.naturalWidth || !img.naturalHeight) return;
    if (imageSizes.size >= 512) imageSizes.delete(imageSizes.keys().next().value!);
    imageSizes.set(key, [img.naturalWidth, img.naturalHeight]);
  };
  if (img.complete && img.naturalWidth) { remember(); return; }
  const thumb = img.parentElement?.classList.contains("pics");
  const shot = img.parentElement?.classList.contains("shot");
  const size = imageSizes.get(key);
  const cap = thumb ? 92 : shot ? 196 : 420;
  const height = size && !thumb ? Math.min(cap, size[1]) : thumb || shot ? cap : 270;
  const width = size ? height * size[0] / size[1] : thumb ? 120 : shot ? 300 : 480;
  img.style.width = width + "px";
  if (!thumb) img.style.aspectRatio = width + " / " + height;
  img.onload = img.onerror = remember;
}

function Prose({ pt, from, v, streaming }: { pt: Part; from: string; v: number; streaming: boolean }) {
  const ref = useRef<HTMLDivElement>(null), pace = useRef(new Pace(BUSY_MS)).current, ptRef = useRef<Part | null>(null);
  const targetRef = useRef(""), shownLenRef = useRef(0), lastStepRef = useRef(0), streamingRef = useRef(streaming);

  useEffect(() => () => {
    pace.stop(); lastStepRef.current = 0;
    if (ptRef.current?.streaming) ptRef.current.shownLen = (ptRef.current.text || "").length;
    if (ref.current) resetStreamingProse(ref.current);
  }, []);

  useLayoutEffect(() => {
    const b = ref.current;
    if (!b) return;
    streamingRef.current = streaming;
    const full = pt.text || "", switched = ptRef.current !== pt;
    if (switched) {
      pace.stop(); lastStepRef.current = 0; resetStreamingProse(b); ptRef.current = pt;
      shownLenRef.current = streaming ? Math.min(full.length, typeof pt.shownLen === "number" ? pt.shownLen : 0) : full.length;
    }
    if (!streaming) {
      pace.stop(); resetStreamingProse(b); targetRef.current = full; shownLenRef.current = pt.shownLen = full.length;
      b.innerHTML = pt.html || (pt.html = md(full, 0, pt.pics || null));
      wireChips(b, from);
      wireDiagrams(b);
      b.querySelectorAll<HTMLButtonElement>(".md-pic").forEach((x) => { preparePreview(x.querySelector("img")); x.onclick = () => { const i = x.querySelector("img"); if (i) zoom(i.src, undefined, x); }; });
      return wireHtmlPreviews(b, full);
    }
    targetRef.current = full;
    if (shownLenRef.current > full.length) shownLenRef.current = full.length;
    if (still() || !isProseVisible(b)) { pace.stop(); shownLenRef.current = pt.shownLen = full.length; patchStreamingProse(b, full, null, false); return; }
    if (switched && shownLenRef.current > 0) patchStreamingProse(b, full.slice(0, shownLenRef.current), null, false);

    const step = (now?: number) => {
      const el = ref.current;
      if (!el || !streamingRef.current) return;
      const target = targetRef.current;
      if (!isProseVisible(el)) { lastStepRef.current = 0; shownLenRef.current = pt.shownLen = target.length; patchStreamingProse(el, target, null, false); return; }
      const t = typeof now === "number" ? now : performance.now(), dt = lastStepRef.current ? clamp(t - lastStepRef.current, 1, 50) : 16.667;
      lastStepRef.current = t;
      const lag = target.length - shownLenRef.current;
      if (lag <= 0) { lastStepRef.current = 0; return; }
      const adv = lag <= 3 ? lag : Math.max(1, Math.ceil(lag * (1 - Math.pow(1 - 0.28, dt / 16.667))));
      let nextLen = Math.min(target.length, shownLenRef.current + adv);
      if (nextLen < target.length && target.charCodeAt(nextLen - 1) >= 0xd800 && target.charCodeAt(nextLen - 1) <= 0xdbff) nextLen++;
      shownLenRef.current = pt.shownLen = nextLen;
      patchStreamingProse(el, target.slice(0, nextLen), null, true);
      if (shownLenRef.current < targetRef.current.length && streamingRef.current) pace.ask(step);
      else lastStepRef.current = 0;
    };
    if (shownLenRef.current === 0 && full.length > 0) step();
    else if (shownLenRef.current < full.length) pace.ask(step);
    else if (!full.length) patchStreamingProse(b, "", null, false);
  }, [pt, v, streaming]);

  return <div class={"prose" + (streaming ? " streaming" : "") + (streaming || pt.wasStreaming ? "" : en(pt))} ref={ref} />;
}

function AppChip({ l, from }: { l: Link; from: string }) {
  if (!known(l.kind, l.id, from)) return <span class="app-link plain">{l.title}</span>;
  const data = l.kind === "chat" ? { "data-chat": l.id } : { "data-project": l.id };
  return <a class="chip app-link" href={`fridae://${l.kind}/${l.id}`} {...data} onClick={(ev) => { ev.preventDefault(); openLink(l.kind, l.id, from); }}>{l.title}</a>;
}
function AppTool({ pt, from }: { pt: Part; from: string }) {
  if (pt.status === "failed") return <Coffee icon="action" title="That action didn’t finish" body={pt.repeat > 1 ? pt.label + " · " + pt.repeat.toLocaleString() + " times" : pt.label} extra={en(pt)}>
    {(pt.links || []).map((l: Link) => <AppChip l={l} from={from} />)}
  </Coffee>;
  if (pt.status === "done" && isPastChats(pt)) return <PastChats pt={pt} from={from} />;
  return <div class={"app-tool " + pt.status + en(pt)}><img class="at-mark" src="/logo.png" alt="" width={12} height={12} /><span class="at-label">{pt.label}</span>{(pt.links || []).map((l: Link) => <AppChip l={l} from={from} />)}</div>;
}
function AppGroup({ pt, row, from }: { pt: Part; row: Row; from: string }) {
  return (
    <div class={"app-tool group" + (pt.open ? " open" : "") + en(pt)}>
      <button class="at-fold" aria-expanded={pt.open ? "true" : "false"} onClick={() => { pt.open = !pt.open; partChanged(row, pt); }}>
        <img class="at-mark" src="/logo.png" alt="" width={12} height={12} /><span class="at-label">{counted(pt)}</span>{FOLD}
      </button>
      {pt.open && <div class="at-items">{pt.items.map((x: Part) => <AppTool pt={x} from={from} />)}</div>}
    </div>
  );
}
function XpLink({ x }: { x: any }) {
  const [who, job] = H.splitExpert(x.name, x.expert), h = H.agents.get(x.id);
  if (!h && !H.chatKnown(x.id)) return <div class="xp-link gone" title={[who, job, "Finished"].filter(Boolean).join(" · ")}><span class="dot ok" /><b>{who}</b><span class="xp-job">{job}</span><span class="xp-go">Done</span></div>;
  return (
    <button class="xp-link" title={[who, job, x.runsOn ? "on " + x.runsOn : ""].filter(Boolean).join(" · ") + ". Opens its own chat."} onClick={() => H.openChatById(x.id)}>
      <span class={"dot" + (h ? H.xpState(h)[1] : "")} /><b>{who}</b><span class="xp-job">{job}</span><span class="xp-go">Open its chat</span>
    </button>
  );
}
/* The turn ended because Fridae was closed. The last one of a chat has a button that goes on with it. */
function CutOff({ pt, row }: { pt: Part; row: Row }) {
  const p = row.p;
  useChatStatusTick(p);
  return <div class={"sys-line" + en(pt)} role="note">
    <span>{String(pt.text || "").replace(/\.$/, "")}</span>
    {canGoOn(p, row, pt, H.isHelper(p)) && <button type="button" class="pill sm" title="Tell the AI to go on where it was" onClick={() => void goOn(p)}>Continue</button>}
  </div>;
}
function ChatError({ pt, row }: { pt: Part; row: Row }) {
  const p = row.p;
  useChatStatusTick(p);
  const raw = String(pt.text || "");
  const info = errorCopy(raw, H.aiName(pt.ai || H.chatAi(p)), !!pt.signIn);
  const retry = canRewind(p) && retryable(row) && row.parts.filter((x: Part) => x.k === "err").at(-1) === pt;
  const { v, off, press, m, done } = useSignIn(p, pt.signIn || "");
  if (done && (retry || p.last === "Needs attention")) { info.title = "You’re signed in"; info.body = retry ? "Try again to go on with this chat." : "Send your message again to go on."; }
  const said = v && !done && !v.waiting && v.text !== "Not signed in." ? v.text : "";
  const steps = v?.waiting ? <SignInSteps m={m} id={pt.signIn} login={v.login} cancel={() => press("cancel")} /> : said ? <span role="status">{said}</span> : null;
  return <Coffee {...info} raw={raw} extra={en(pt)} steps={steps}>
    {v && !done ? !v.waiting && <button type="button" disabled={off} onClick={() => press(v.buttons[0]?.[1] === "sure" ? "sure" : "login")}>{off ? "Starting…" : v.buttons[0]?.[0] || "Sign in"}</button> : info.switchable ?
      <button type="button" onClick={e => { e.stopPropagation(); togglePop("model"); }}>Switch model <span aria-hidden="true">→</span></button>
      : retry && <button class="coffee-retry" type="button" title="Resend your last message from this point in the chat" onClick={() => {
        const y = retryable(row);
        if (y) void resendFrom(p, y.n, y.text, y.text);
      }}>Try again <span aria-hidden="true">→</span></button>}
    {info.credits && <a ref={a => { if (a) wireChips(a.parentElement!, p.id); }} class="ext-link" href="https://claude.ai/settings/usage">Manage credits <span aria-hidden="true">↗</span></a>}
  </Coffee>;
}

/* The whole sign-in, where the chat stopped for it: on the computer the chat runs on, and with a way on once it is done. */
function useSignIn(p: any, ai: string) {
  const m = machineOf(p.id), [looked, setLooked] = useState(false), [off, setOff] = useState(false);
  useTick();
  const look = () => (m ? readStatus(m, true) : host.refresh());
  useEffect(() => { if (ai) void look().then(() => setLooked(true)); }, [ai, m]);
  const v = ai ? signInView(m, ai, (m ? boxStatus(m) : H.status)?.ai) : null;
  const press = async (action: string) => { setOff(true); try { await pressAt(m, ai, action); await look(); } finally { setOff(false); } };
  return { v, off, press, m, done: !!v && looked && v.ok && !v.waiting && v.login.state !== "failed" };
}

const TYPES_PROMPT = typeof navigator !== "undefined" && /Windows/.test(navigator.userAgent);
const PASTE_KEY = typeof navigator !== "undefined" && /Mac/.test(navigator.userAgent) ? "Cmd+V" : "Ctrl+V";
function Texture({ pt, row }: { pt: Part; row: Row }) {
  const act = (action: string) => api("/api/texture", { id: pt.req, action });
  const copy = async () => { await act("copy"); pt.copied = true; partChanged(row, pt); setTimeout(() => { pt.copied = false; partChanged(row, pt); }, 1500); };
  return (
    <div class={"ask" + en(pt) + (pt.said ? " done" : "")}>
      <h4>{pt.said || "Make this texture in Gemini: " + pt.name}</h4>
      <p>{TYPES_PROMPT
        ? "The first button opens Gemini and pastes this prompt into its message box: press Enter there. Then copy the image it makes (right-click, Copy image). It is picked up here automatically. You can also paste or drop the image into this window. If the prompt does not appear in Gemini, press Ctrl+V."
        : `The first button opens Gemini with this prompt copied: click its message box, press ${PASTE_KEY}, then Enter. Then copy the image it makes (right-click, Copy image). It is picked up here automatically. You can also paste or drop the image into this window.`}</p>
      <pre>{pt.prompt}</pre>
      <div class="act">
        <button class="pill main" onClick={() => act("open")}>{TYPES_PROMPT ? "Open Gemini and paste prompt" : "Open Gemini and copy prompt"}</button>
        <button class="pill" onClick={copy}>{pt.copied ? "Copied" : "Copy prompt"}</button>
        <button class="pill" onClick={() => act("skip")}>Skip</button>
      </div>
      <div class="wait">Waiting for the image</div>
    </div>
  );
}

function CompactLine({ c }: { c: any }) {
  const w = compactWords(c);
  if (w.failed) return <Coffee icon="compact" title="We couldn’t shorten this chat" body="Try compacting again or start a new chat." raw={c.error} extra={en(c)} />;
  return <div class={"compact-line" + (w.running ? " running" : "") + en(c)} role="separator" aria-label={w.text}><span class="cl-in">{SHRINK}<Shine cls="cl-t" on={!!w.running} text={w.text} /></span></div>;
}

const THINK_MS = 320;
function ThinkingBlock({ pt }: { pt: Part }) {
  const text = String(pt.text || "").trimEnd(), active = !!pt.streaming && text.length > 0;
  const paras = text.split(/\n{2,}/).map((p) => p.trim()).filter(Boolean), currentPara = paras[paras.length - 1] || "", paraIndex = Math.max(0, paras.length - 1);
  const [shown, setShown] = useState(active), [phase, setPhase] = useState<"entering" | "open" | "leaving">(active ? "entering" : "leaving");
  const [exitingPara, setExitingPara] = useState<{ idx: number; text: string } | null>(null), [paraAnimKey, setParaAnimKey] = useState(0);
  const lastParaRef = useRef({ idx: paraIndex, text: currentPara }), stageRef = useRef<HTMLDivElement>(null), curRef = useRef<HTMLDivElement>(null), bodyRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (active) {
      setShown(true); setPhase("entering");
      let raf2 = 0; const raf1 = requestAnimationFrame(() => { raf2 = requestAnimationFrame(() => setPhase("open")); });
      return () => { cancelAnimationFrame(raf1); cancelAnimationFrame(raf2); };
    }
    if (!shown) return;
    setPhase("leaving");
    const t = window.setTimeout(() => setShown(false), THINK_MS);
    return () => clearTimeout(t);
  }, [active]);

  useEffect(() => {
    const prev = lastParaRef.current;
    if (!active || !currentPara) return;
    lastParaRef.current = { idx: paraIndex, text: currentPara };
    if (paraIndex > prev.idx && prev.text) {
      setExitingPara({ idx: prev.idx, text: prev.text }); setParaAnimKey((k) => k + 1);
      const t = window.setTimeout(() => setExitingPara(null), THINK_MS);
      return () => clearTimeout(t);
    }
  }, [active, paraIndex, currentPara]);

  useLayoutEffect(() => {
    if (stageRef.current && curRef.current) { const h = Math.min(168, curRef.current.scrollHeight || curRef.current.offsetHeight); if (h > 0) stageRef.current.style.height = h + "px"; }
    if (bodyRef.current && active) bodyRef.current.scrollTop = bodyRef.current.scrollHeight;
  }, [currentPara, paraAnimKey, active, phase]);

  if (!shown && !active) return null;
  return (
    <div class={"thinking-ephemeral " + phase} aria-live="polite"><div class="thinking-ephemeral-in"><div class="thinking-stage" ref={stageRef}>
      {exitingPara && <div key={"out-" + exitingPara.idx} class="thinking-para out" aria-hidden="true">{exitingPara.text}</div>}
      <div key={"cur-" + paraIndex} ref={curRef} class={"thinking-para cur" + (paraAnimKey > 0 ? " slide-in" : "")}><div class="thinking-ephemeral-text" ref={bodyRef}>{currentPara || lastParaRef.current.text}</div></div>
    </div></div></div>
  );
}

function LeadLine({ pt }: { pt: Part }) {
  const visible = useStore(s => !pt.shorts || shortsEnabled(s.status, s.projects.find(p => p.path === s.nav.proj)));
  return visible ? <div class={"promo-line" + en(pt)}><span>{pt.text}</span><button class="linkish" onClick={pt.press}>{pt.go}</button></div> : null;
}

const PartView = keep(function PartView({ pt, row }: { pt: Part; row: Row; v: number }) {
  const p = row.p;
  switch (pt.k) {
    case "thinking": return <ThinkingBlock pt={pt} />;
    case "steps": return null;
    case "prose": return String(pt.text || "").trim() ? <>
      <Prose pt={pt} from={p.id || ""} v={pt.v} streaming={!!pt.streaming} />
      {!pt.streaming && legacyGrok(pt.text) && <RecentCards load={() => api("/api/grok-cards", { agent: p.id })} open={openPage} />}
      {!pt.streaming && pt.text.includes("https://cursor.com/canvas/") && <Pages text={pt.text} open={openPage} />}
    </> : null;
    case "widget": return <BotWidget pt={pt as any} chat={p.id} />;
    case "grok": return <GrokCard card={pt.card} text={pt.text} open={openPage} send={async text => {
      const result = await api("/api/send", { agent: p.id, grok_agent: pt.card.agent, text, ...sendOpts(p), attachments: [], client_request_id: reqId() });
      return !!result?.ok;
    }} />;
    case "appcard": { const Card = pt.private ? SecretCard : AppCard; return <Card pt={pt} chat={p.id} waiting={!pt.said && !pt.shut && frontCard(p) !== pt} />; }
    case "question": return <Question pt={pt} p={p} waiting={pt.state === "open" && frontCard(p) !== pt} />;
    case "apptool": return <AppTool pt={pt} from={p.id || ""} />;
    case "appgroup": return <AppGroup pt={pt} row={row} from={p.id || ""} />;
    case "tag": return <span class={"tag" + en(pt)}>{pt.text}</span>;
    case "xp": return <XpLink x={pt.x} />;
    case "tex": return <Texture pt={pt} row={row} />;
    case "shots": return <div class={"shots" + en(pt)}>{pt.urls.filter((u: string) => withToken(u)).map((u: string) => <button class="shot" onClick={(ev) => zoom((ev.currentTarget.firstChild as HTMLImageElement).src)}><img ref={preparePreview} loading="eager" decoding="async" src={withToken(u)} alt="Result image" /></button>)}</div>;
    case "err": {
      if (pt.cut) return <CutOff pt={pt} row={row} />;
      const t = String(pt.text || "").trim();
      if (/^(stopped|interrupted|cancell?ed|aborted)\.?$/i.test(t) && !pt.signIn) return <div class={"sys-line" + en(pt)} role="note"><span>{t.replace(/\.$/, "").replace(/^./, (c) => c.toUpperCase())}</span></div>;
      return <ChatError pt={pt} row={row} />;
    }
    case "compact": return <CompactLine c={pt} />;
    case "line": return <LeadLine pt={pt} />;
  }
  return null;
}, (a, b) => a.pt === b.pt && a.v === b.v);

/** A Bot answers under its own name, whichever AI it thinks with; that one stands beside it. */
const TurnLabel = ({ row }: { row: Row }) => {
  const m = managerByChat(managers.use(), H.current || ""), bot = m && byBot(m) && row.label ? m.bot?.name || "" : "";
  if (bot && bot !== row.label) return <div class="label"><ProjectBotFace bot={bot} size={22} still />{bot}<span class="acct">{" · " + row.label}</span></div>;
  return <div class="label">{row.label && <ProjectBotFace bot={row.label} size={22} still />}{row.label}{row.acct && bot !== row.label && <span class="acct">{" · " + row.acct}</span>}</div>;
};

function EmptyTurn({ row }: { row: Row }) {
  useChatStatusTick(row.p);
  const p = row.p;
  if (!p?.busy || p.turn !== row) return <div class="turn-empty" style="height:0;margin:0;padding:0;overflow:hidden" aria-hidden="true" />;
  return <div class={"turn" + en(row)}><TurnLabel row={row} /><Working row={row} /></div>;
}

function Turn({ row }: { row: Row }) {
  const p = row.p, u = row.undo;
  const hasVisible = row.parts.some((pt: Part) => pt.k !== "steps" && (pt.k !== "thinking" || !!pt.streaming) && (pt.k !== "prose" || !!String(pt.text || "").trim()) && (pt.k !== "tag" || !!String(pt.text || "").trim()));
  if (!u && !hasVisible && !(p?.busy && p.turn === row)) return <EmptyTurn row={row} />;
  const undo = async () => {
    if (u.said || u.working) return;
    u.working = true; u.text = "Undoing..."; touch(row);
    const r = await quiet("/api/plugin", { action: "revert", agent: p.id });
    u.text = r?.text || "Could not undo."; u.said = true; u.working = false; touch(row);
  };
  const draw = (pt: Part) => <PartView key={pt.id} pt={pt} row={row} v={pt.v} />;
  return (
    <div class={"turn" + en(row)} data-row-key={row.key}>
      <TurnLabel row={row} />
      {blocksOf(row.parts).map((b) => Array.isArray(b) ? <Settled key={"b" + b[0].id} parts={b} v={b.reduce((v, pt) => v + pt.v, 0)} draw={draw} /> : draw(b))}
      {p && (p.turn === row || p.lastTurn === row) && <Working row={row} />}
      {u && <button class={"undo-turn" + (u.said ? " said" : "")} title="Undoes the changes agents made in Studio since this turn began, and puts scripts back as they were. It stops if your own edit is the newest step." onClick={undo}>{u.text}</button>}
      {row.learned && <LearnedChip row={row} />}
      <TurnActs row={row} />
    </div>
  );
}

function Working({ row }: { row: Row }) {
  useTick();
  const p = row.p, last = row.parts[row.parts.length - 1];
  const on = !!p?.busy && p.turn === row && !(last?.k === "prose" && last.streaming && !!String(last.text || "").trim());
  // A final text event usually precedes done by a fraction of a second.
  // Avoid inserting a temporary status row under the completed paragraph.
  const pending = on && last?.k === "prose" && !last.streaming &&
    (!p.now || p.now === "Writing" || p.now === "Working") ? last : null;
  const [waitingFor, setWaitingFor] = useState<Part | null>(null);
  useEffect(() => {
    if (!pending) { setWaitingFor(null); return; }
    const timer = setTimeout(() => setWaitingFor(pending), 400);
    return () => clearTimeout(timer);
  }, [pending]);
  const doing = doingOf(p), since = p?.since || 0;
  return <NowLine on={on && (!pending || waitingFor === pending)} now={doing.now} last={doing.last} tip={doing.tip}
    at={on ? sinceOf(p, doing) : 0} since={since} sum={on ? sumOf(turnRows(p)) : ""} />;
}

const retryable = (row: Row): Row | null => { const p = row.p, you = p?.lastYou as Row | null; return p?.lastTurn === row && you?.typed && row.nUser === you.n + 1 ? you : null; };
function TurnActs({ row }: { row: Row }) {
  useChatStatusTick(row.p);
  const p = row.p;
  const rewind = canRewind(p) && p.lastYou, you = rewind && retryable(row);
  const fork = rewind && !p.persistent;
  const text = p.turn !== row && !row.parts.some((x: Part) => x.k === "err") ? replyText(row.parts) : "";
  if (!you && !fork && !text) return null;
  return (
    <div class={"turn-acts" + (you && row.parts.some((x: Part) => x.k === "err" && x.text === "Stopped.") ? " shown" : "")}>
      {text && <Listen text={text} reply={row} />}
      {you && <button class="linkish retry" title="Go back to your last message and send it again. The AI starts a fresh conversation with the chat up to there." onClick={() => { const y = retryable(row); if (y) void resendFrom(p, y.n, y.text, y.text); }}>Retry</button>}
      {fork && <button class="linkish" title="Start a new chat with this conversation up to here. This chat stays as it is." onClick={() => void forkFrom(p, row.nUser)}>Fork chat from here</button>}
    </div>
  );
}
function YouActs({ row, edit }: { row: Row; edit(): void }) {
  useChatStatusTick(row.p);
  if (!row.typed || typeof row.n !== "number" || !canRewind(row.p)) return null;
  return <div class="you-acts"><button class="linkish" title="Change this message and send it again from here" onClick={edit}>Edit and resend</button></div>;
}

// A chat or project picked from the composer's "@" list reads as its chip, as in a reply; the rest stays as typed.
const APP_LINK = /\[([^\]\n]{1,200})\]\(fridae:\/\/(chat|project)\/([\w.~-]{1,120})\)/g;
function youText(text: string, from: string) {
  if (!text.includes("](fridae://")) return text;
  const out: any[] = [];
  let at = 0, m: RegExpExecArray | null;
  APP_LINK.lastIndex = 0;
  while ((m = APP_LINK.exec(text))) {
    if (m.index > at) out.push(text.slice(at, m.index));
    out.push(<AppChip key={m.index} l={{ kind: m[2], id: m[3], title: m[1] } as Link} from={from} />);
    at = m.index + m[0].length;
  }
  if (at < text.length) out.push(text.slice(at));
  return out;
}

function You({ row }: { row: Row }) {
  const p = row.p, [edit, setEdit] = useState(false), box = useRef<HTMLTextAreaElement>(null), [going, setGoing] = useState(false);
  const morphOnMount = useRef(fresh(row.born) && !row.wasStreaming).current;
  const fit = () => { const b = box.current; if (b) { b.style.height = "auto"; b.style.height = Math.min(b.scrollHeight, 320) + "px"; } };
  useLayoutEffect(() => { const b = box.current; if (!edit || !b) return; b.value = row.text || ""; fit(); b.focus(); b.setSelectionRange(b.value.length, b.value.length); }, [edit]);
  const go = async () => {
    const t = (box.current?.value || "").trim();
    if (!t || going) return;
    setGoing(true); const ok = await resendFrom(p, row.n, row.text, t); setGoing(false);
    if (ok) setEdit(false);
  };
  return (
    <div class={"you" + (morphOnMount ? " morph-in" : "") + (edit ? " editing" : "")}>
      {row.images && <div class="pics">{row.images.filter((src: string) => withToken(src)).map((src: string) => <img ref={preparePreview} loading="lazy" decoding="async" src={withToken(src)} alt="Attached image" onClick={(ev) => zoom((ev.currentTarget as HTMLImageElement).src)} />)}</div>}
      {row.files && <div class="docs">{row.files.map((label: string, i: number) => {
        const href = withToken(row.downloads?.[i]);
        return <FileTile key={href || i} label={label} href={href} />;
      })}</div>}
      {row.voice && <div class="voice">{row.voice.filter((u: string) => withToken(u)).map((u: string) => <span key={u} class="fc-wrap" dangerouslySetInnerHTML={{ __html: voiceCard(withToken(u)) }} />)}</div>}
      {edit ? (
        <div class="you-edit">
          <textarea ref={box} rows={1} aria-label="Your message, to send again" onInput={fit}
            onKeyDown={(e) => { if (e.key === "Enter" && !e.shiftKey && !e.isComposing) { e.preventDefault(); void go(); } else if (e.key === "Escape") { halt(e); setEdit(false); } }} />
          <p class="you-note">The chat goes back to here and starts a fresh conversation with what came before. Files changed after this message stay as they are.</p>
          <div class="act"><button class="pill" disabled={going} onClick={() => setEdit(false)}>Cancel</button><button class="pill main" disabled={going} onClick={() => void go()}>{going ? "Sending..." : "Resend from here"}</button></div>
        </div>
      ) : <div>{youText(row.text || "", p?.id || "")}</div>}
      {!edit && <YouActs row={row} edit={() => setEdit(true)} />}
    </div>
  );
}

function Needs() { useTick(); return <>{H.helloNeeds().map(([ok, name, what]: [boolean, string, string]) => <div class="c-row"><span class={"dot" + (ok ? " ok" : "")} /><div><b>{name}</b><small>{what}</small></div></div>)}</>; }
function Hello({ row }: { row: Row }) {
  useTick();
  const p = row.p, dt = p?.draft ? draftTargetFor(p.key) : null, m = p?.draft ? (dt ? dt.to : machineOf(p.key)) : "";
  const lede = p?.draft && p?.project && (dt || m) ? `A new chat for ${p.project.name} on ${nameOf(m)}.` : row.lede || "Say it in plain words. I show you what I made before calling it done.";
  const bot = managerByChat(managers.use(), p?.id || "");
  engines.use();
  if (isChief(p?.id)) return <ChiefHello cls={"hello" + en(row)} />;
  if (bot && byBot(bot)) return <BotHello m={bot} cls={"hello" + en(row)} />;
  return (
    <div class={"hello" + en(row)}>
      <img class="sigil" src="/logo.png" alt="" /><h1>What are we <span>building today?</span></h1>
      <p class="lede">{lede}</p>
      <div class="hello-needs"><Needs /></div>
      <StartCard p={row.p} />
    </div>
  );
}

function NightAsk({ row }: { row: Row }) {
  const p = row.p, tl = tlOf(p), when = new Date((p.night.start || 0) * 1000).toLocaleString([], { weekday: "short", hour: "numeric", minute: "2-digit" });
  const what = [
    p.night.studio ? "the agents' changes in Studio since then, step by step, stopping at the first step that is yours; and the text of every script goes back to how it was then, your own and other chats' script edits included (first, the scripts as they are now are saved in the game's folder, in .fridae/before-undo/ under the time of the undo)" : "",
    p.night.commit ? "the project's files, as they were at the checkpoint (the night's versions stay in git history)" : "",
  ].filter(Boolean);
  const undo1 = async (filesOnly: boolean) => {
    if (p.nightUndoing) return;
    if (!nightOpen(p) || !H.agents.has(p.id)) { drop(tl, row); return; }
    row.busy = filesOnly ? "files" : "go"; touch(row); p.nightUndoing = true; paintNightTag(p);
    const r = await quiet("/api/undo-night", { agent: p.id, files_only: filesOnly });
    p.nightUndoing = false;
    if (r?.ok) { drop(tl, row); p.nightUndone = true; paintNightTag(p); return; }
    paintNightTag(p); row.busy = "";
    if (r?.files_only) { row.said = r.text || " "; row.files = true; } else row.said = r?.text || "Could not undo the night.";
    touch(row);
  };
  return (
    <div class={"ask night-ask" + en(row)} data-chat={p.id}>
      <h4>Undo the night?</h4>
      <p>{row.said ? row.said.trim() : `Goes back to ${when}, when the overnight run in “${p.name}” began. Undone: ${what.join("; and ")}. The task cards are kept. Studio must still be open on the same place.`}</p>
      <div class="act">
        <button class="pill main" disabled={!!row.busy} onClick={() => void undo1(false)}>{row.busy === "go" ? "Undoing..." : "Undo the night"}</button>
        <button class="pill" hidden={!row.files} disabled={!!row.busy} onClick={() => void undo1(true)}>{row.busy === "files" ? "Undoing..." : "Undo the files only"}</button>
        <button class="pill" disabled={!!row.busy} onClick={() => drop(tl, row)}>Keep it</button>
      </div>
    </div>
  );
}

export function RowBody({ row }: { row: Row }) {
  const p = row.p;
  switch (row.k) {
    case "earlier": return <span class="tag"><button class="linkish" disabled={row.loading} onClick={async (e) => {
      const sc = e.currentTarget.closest("#scroll");
      const next = await loadOlder(row);
      if (sc && next) revealRow(sc.id, next);
    }}>{row.loading ? "Loading…" : row.failed ? "Try loading earlier messages again" : "Show earlier messages"}</button></span>;
    case "turn": return <Turn row={row} />;
    case "you": return <You row={row} />;
    case "tag": return row.aiFrom
      ? <div class="provider-notice"><span class="tag ai-tag">{row.text}</span></div>
      : <span class={(row.cls || "tag") + en(row)}>{row.text}</span>;
    case "hello": return <Hello row={row} />;
    case "xp": return <XpLink x={row.x} />;
    case "night": return <span class={"tag" + en(row)}><span>{row.text}</span>{!row.old && <button class="linkish" hidden={!row.btn} title="Put Studio back as it was before the overnight run began" onClick={() => askNight(p)}>Undo the night</button>}</span>;
    case "nightask": return <NightAsk row={row} />;
    case "compact": return <CompactLine c={row} />;
    case "card": return <div class={"ask app-note" + en(row)}><h4>{row.title}</h4><p style="white-space: pre-line">{row.text}</p></div>;
    case "wait": return <div class={"wait-row" + en(row)}><div><Waiting key={row.path} path={row.path} /></div></div>;
    case "queue": return <QueueBox row={row} />;
  }
  return null;
}

const QUEUE_OUT_MS = 240;
function QueueBox({ row }: { row: Row }) {
  const p = row.p, items: any[] = Array.isArray(row.items) ? row.items : [];
  const [rendered, setRendered] = useState(() => items.map((item) => ({ item, leaving: false })));
  const timers = useRef<Map<string, number>>(new Map());

  useEffect(() => {
    const liveIds = new Set(items.map((q) => q.qid));
    setRendered((prev) => {
      const next: { item: any; leaving: boolean }[] = [];
      for (const entry of prev) {
        const qid = entry.item.qid;
        if (liveIds.has(qid)) {
          const t = timers.current.get(qid);
          if (t) { clearTimeout(t); timers.current.delete(qid); }
          next.push({ item: items.find((q) => q.qid === qid) || entry.item, leaving: false });
        } else if (!entry.leaving) {
          next.push({ item: entry.item, leaving: true });
          timers.current.set(qid, window.setTimeout(() => { timers.current.delete(qid); setRendered((cur) => cur.filter((x) => x.item.qid !== qid)); }, QUEUE_OUT_MS));
        } else next.push(entry);
      }
      for (const q of items) if (!next.some((x) => x.item.qid === q.qid)) next.push({ item: q, leaving: false });
      return next;
    });
  }, [items]);
  useEffect(() => () => { timers.current.forEach((t) => clearTimeout(t)); timers.current.clear(); }, []);

  if (!rendered.length) return null;
  const steers = p.busy && canSteer(p), act = steers ? "Steer now" : "Send now";
  const tip = p.busy ? (steers ? "Give it this now without stopping what it's doing." : "Stop what it's doing and send this now.") : "Send this now.";
  return (
    <div class="qbox">
      {rendered.map(({ item: q, leaving }) => (
        <div class={"qitem-wrap" + (leaving ? " leaving" : "")} key={q.qid}><div class="qitem-in">
          <div class={"you queued" + (leaving ? "" : " morph-in")}>
            <div>{q.text}</div>
            <span class="qmeta">
              {row.kept ? "Kept. Sent with your next message." : "Queued · sends next"}
              {!row.paused && !leaving && <button title={tip} onClick={(ev) => queueCall(ev, "/api/send-now", p.id, q.qid, act)}>{act}</button>}
              {steers && !row.paused && !leaving && <button title="Stop what it's doing and send this now." onClick={(ev) => queueCall(ev, "/api/send-now", p.id, q.qid, "Interrupt", { interrupt: true })}>Interrupt</button>}
              {!leaving && <button onClick={(ev) => queueCall(ev, "/api/unqueue", p.id, q.qid, "Remove")}>Remove</button>}
            </span>
          </div>
        </div></div>
      ))}
    </div>
  );
}
