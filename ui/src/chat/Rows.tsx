/* What a row of the conversation looks like: your message, the app's lines, the agent's turn with its steps, words
   and cards. Each is the markup the old page built by hand, so the page's CSS applies as it is. */
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { api, withToken } from "../api";
import { zoom } from "../review/Lightbox";
import { Waiting } from "../review/Waiting";
import { caps, pressOpenCode, pressSignIn } from "../ai";
import { H } from "./host";
import { askNight, drop, fresh, frontCard, nightOpen, paintNightTag, partChanged, tlOf, toLatest, touch, useChatStatusTick, useTick, type Part, type Row } from "./chatStore";
import { sendApp } from "./compose";
import { extOf, md } from "./md";
import { patchStreamingProse, resetStreamingProse } from "./streamMd";
import { canRewind, forkFrom, resendFrom } from "./convo";
import { keep } from "./keep";
import { StartCard } from "./StartCard";
import { AppCard } from "./AppCard";
import { CardWaits, Question } from "./Question";
import { counted, known, openLink, wireChips, type Link } from "./appTools";
import { compactWords } from "./compact";
import { NowLine } from "./Twinkle";
import { PastChats, isPastChats } from "./PastChats";
import { LearnedChip } from "./Learned";
import { isDirectorChatId } from "../agents/servers";
import { openRoutines } from "../windows";

/* a waiting message's Send now or Remove: the button is off while the call runs (a second press would send or remove
   it twice), and a call that failed says so */
function queueCall(ev: Event, path: string, agent: string, qid: string, what: string) {
  const b = ev.currentTarget as HTMLButtonElement;
  if (b.disabled) return;
  b.disabled = true;
  if (path === "/api/send-now") {
    const p = H.agents.get(agent);
    if (p) toLatest(tlOf(p));
  }
  const failed = (why?: string) => H.say(what + " didn't work" + (why ? ": " + why : ".") + " Try again.");
  api(path, { agent, qid }).then((r: any) => { if (r && r.ok === false) failed(typeof r.error === "string" ? r.error : ""); }, () => failed()).then(() => { b.disabled = false; });
}

const en = (x: { born: number; wasStreaming?: boolean }) => (fresh(x.born) && !x.wasStreaming ? " enter" : "");
const REDUCED_MOTION = typeof matchMedia !== "undefined" ? matchMedia("(prefers-reduced-motion: reduce)") : null;
const FOLD = <svg width="9" height="9" viewBox="0 0 9 9" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M3 1.5l3 3-3 3" /></svg>;

/* a file as a small tile: its kind and its name */
export function FileTile({ label }: { label: string }) { return <><span class="ext">{extOf(label)}</span><span class="fname">{label}</span></>; }

/* Zero-reflow visibility guard for per-frame 120Hz rAF checks: avoids offsetWidth/getComputedStyle layout flushes. */
const isProseVisible = (el: HTMLElement) =>
  el.isConnected &&
  (typeof document === "undefined" || !document.hidden) &&
  !document.body.classList.contains("setup") &&
  !document.body.classList.contains("usage") &&
  !document.body.classList.contains("routines") &&
  !el.closest("[hidden]");

/* the agent's words: smoothly paced rAF reveal + incremental markdown patching while streaming, then finalized with chips & zoom */
function Prose({ pt, from, v, streaming }: { pt: Part; from: string; v: number; streaming: boolean }) {
  const ref = useRef<HTMLDivElement>(null);
  const rafRef = useRef<number>(0);
  const ptRef = useRef<Part | null>(null);
  const targetRef = useRef<string>("");
  const shownLenRef = useRef<number>(0);
  const lastStepRef = useRef<number>(0);
  const streamingRef = useRef<boolean>(streaming);

  useEffect(() => () => {
    if (rafRef.current) { cancelAnimationFrame(rafRef.current); rafRef.current = 0; }
    lastStepRef.current = 0;
    const cur = ptRef.current;
    if (cur && cur.streaming) cur.shownLen = (cur.text || "").length;
    if (ref.current) resetStreamingProse(ref.current);
  }, []);

  useLayoutEffect(() => {
    const b = ref.current;
    if (!b) return;
    streamingRef.current = streaming;
    const full = pt.text || "";
    const switched = ptRef.current !== pt;
    if (switched) {
      if (rafRef.current) { cancelAnimationFrame(rafRef.current); rafRef.current = 0; }
      lastStepRef.current = 0;
      resetStreamingProse(b);
      ptRef.current = pt;
      shownLenRef.current = streaming ? Math.min(full.length, typeof pt.shownLen === "number" ? pt.shownLen : 0) : full.length;
    }

    if (!streaming) {
      if (rafRef.current) { cancelAnimationFrame(rafRef.current); rafRef.current = 0; }
      resetStreamingProse(b);
      targetRef.current = full;
      shownLenRef.current = full.length;
      pt.shownLen = full.length;
      b.innerHTML = pt.html || (pt.html = md(full, 0, pt.pics || null));
      wireChips(b, from);
      /* the pictures its words show (md.ts picture): pressed, seen large */
      b.querySelectorAll<HTMLButtonElement>(".md-pic").forEach((x) => { x.onclick = () => { const i = x.querySelector("img"); if (i) zoom(i.src, undefined, x); }; });
      return;
    }

    targetRef.current = full;
    if (shownLenRef.current > full.length) shownLenRef.current = full.length;

    if (REDUCED_MOTION?.matches || !isProseVisible(b)) {
      if (rafRef.current) { cancelAnimationFrame(rafRef.current); rafRef.current = 0; }
      shownLenRef.current = full.length;
      pt.shownLen = full.length;
      patchStreamingProse(b, full, null, false);
      return;
    }

    if (switched && shownLenRef.current > 0) {
      patchStreamingProse(b, full.slice(0, shownLenRef.current), null, false);
    }

    const step = (now?: number) => {
      rafRef.current = 0;
      const el = ref.current;
      if (!el || !streamingRef.current) return;
      const target = targetRef.current;
      if (!isProseVisible(el)) {
        lastStepRef.current = 0;
        shownLenRef.current = target.length;
        pt.shownLen = target.length;
        patchStreamingProse(el, target, null, false);
        return;
      }
      const t = typeof now === "number" ? now : performance.now();
      const dt = lastStepRef.current ? Math.min(50, Math.max(1, t - lastStepRef.current)) : 16.667;
      lastStepRef.current = t;
      const lag = target.length - shownLenRef.current;
      if (lag <= 0) { lastStepRef.current = 0; return; }
      const frac = 1 - Math.pow(1 - 0.28, dt / 16.667);
      const adv = lag <= 3 ? lag : Math.max(1, Math.ceil(lag * frac));
      let nextLen = Math.min(target.length, shownLenRef.current + adv);
      if (nextLen < target.length) {
        const code = target.charCodeAt(nextLen - 1);
        if (code >= 0xd800 && code <= 0xdbff) nextLen++;
      }
      shownLenRef.current = nextLen;
      pt.shownLen = nextLen;
      patchStreamingProse(el, target.slice(0, nextLen), null, true);
      if (shownLenRef.current < targetRef.current.length && streamingRef.current) {
        rafRef.current = requestAnimationFrame(step);
      } else {
        lastStepRef.current = 0;
      }
    };

    if (shownLenRef.current === 0 && full.length > 0) {
      step();
    } else if (shownLenRef.current < full.length && !rafRef.current) {
      rafRef.current = requestAnimationFrame(step);
    } else if (full.length === 0) {
      patchStreamingProse(b, "", null, false);
    }
  }, [pt, v, streaming]);

  return <div class={"prose" + (streaming ? " streaming" : "") + (streaming || pt.wasStreaming ? "" : en(pt))} ref={ref} />;
}
/* A chat or project an app toolbox call named: a chip that opens it, or its name in plain words when the page does
   not know it (the same element md.ts makes for links in the agent's words) */
function AppChip({ l, from }: { l: Link; from: string }) {
  if (!known(l.kind, l.id, from)) return <span class="app-link plain">{l.title}</span>;
  const data = l.kind === "chat" ? { "data-chat": l.id } : { "data-project": l.id };
  return <a class="chip app-link" href={"fridae://" + l.kind + "/" + l.id} {...data} onClick={(ev) => { ev.preventDefault(); openLink(l.kind, l.id, from); }}>{l.title}</a>;
}
/* One call to the app toolbox: Fridae's mark, what it is doing or did (T3 Code's tool row words, made by the app),
   and the chats and projects it named. One that failed or was declined says so in the error words' colour. */
function AppTool({ pt, from }: { pt: Part; from: string }) {
  /* chat_search: the chats it found, in the step's `.step-more` (PastChats.tsx) */
  if (pt.status === "done" && isPastChats(pt)) return <PastChats pt={pt} from={from} />;
  return (
    <div class={"app-tool " + pt.status + en(pt)}>
      <img class="at-mark" src="/logo.png" alt="" width={12} height={12} />
      <span class="at-label">{pt.label}</span>
      {(pt.links || []).map((l: Link) => <AppChip l={l} from={from} />)}
    </div>
  );
}
/* a finished turn's run of the same calls: one counted line ("Renamed 2 projects") that opens to each */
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
/* an expert the chat started: one line where it was started, which opens the expert's own chat while still alive */
function XpLink({ x }: { x: any }) {
  const [who, job] = H.splitExpert(x.name, x.expert), h = H.agents.get(x.id), alive = !!h || H.chatKnown(x.id);
  if (!alive) {
    return (
      <div class="xp-link gone" title={[who, job, "Finished"].filter(Boolean).join(" · ")}>
        <span class="dot ok" /><b>{who}</b><span class="xp-job">{job}</span><span class="xp-go">Done</span>
      </div>
    );
  }
  return (
    <button class="xp-link" title={[who, job, x.runsOn ? "on " + x.runsOn : ""].filter(Boolean).join(" · ") + ". Opens its own chat."} onClick={() => H.openChatById(x.id)}>
      <span class={"dot" + (h ? H.xpState(h)[1] : "")} /><b>{who}</b><span class="xp-job">{job}</span><span class="xp-go">Open its chat</span>
    </button>
  );
}
/* A sign-in button beside a failed message (the tool's own sign-in, or Fridae's OpenCode): what a press does and
   what is said next are ui/src/ai.ts; no notice is in view here, so what comes next is said over the message box. */
function SignIn({ ai }: { ai: string }) {
  const [off, setOff] = useState(false);
  const press = async () => {
    setOff(true);
    try {
      if (ai === "opencode") { await pressOpenCode("login"); return; }
      const said = await pressSignIn(ai, "login", true);
      H.say(said);
    } finally { setOff(false); }
  };
  return <button class="pill sm" disabled={off} onClick={press}>Sign in</button>;
}
/* Gemini textures: the prompt to run in Gemini, and the wait for the image. Only Windows types the prompt into Gemini's
   box for the user (textures.rs, paste_into_gemini); a Mac or Linux opens Gemini with the prompt copied, to paste. */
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
        : "The first button opens Gemini with this prompt copied: click its message box, press " + PASTE_KEY + ", then Enter. Then copy the image it makes (right-click, Copy image). It is picked up here automatically. You can also paste or drop the image into this window."}</p>
      <pre>{pt.prompt}</pre>
      <div class="act"><button class="pill main" onClick={() => act("open")}>{TYPES_PROMPT ? "Open Gemini and paste prompt" : "Open Gemini and copy prompt"}</button><button class="pill" onClick={copy}>{pt.copied ? "Copied" : "Copy prompt"}</button><button class="pill" onClick={() => act("skip")}>Skip</button></div>
      <div class="wait">Waiting for the image</div>
    </div>
  );
}
/* Programs that can start any other program (git aliases and hooks, env, xargs, find -exec, shells, interpreters...):
   the blocked card says so before the user allows one. */
const RUNS_ANY = ["git", "env", "xargs", "find", "sh", "bash", "zsh", "fish", "dash", "python", "python3", "node", "ruby", "perl", "php", "lua", "make", "npm", "npx", "pnpm", "yarn", "bun", "deno", "cargo", "ssh", "sudo", "nice", "time", "nohup", "timeout", "watch", "awk", "osascript", "open", "pwsh", "powershell", "cmd", "command", "exec", "stdbuf", "caffeinate", "doas", "parallel"];
/* Programs agents may run. Chats run without anyone watching, so a command the user has not allowed is refused; the
   chat then shows what was refused and one button to allow that program from now on. */
function Blocked({ pt, row, p }: { pt: Part; row: Row; p: any }) {
  const names: string[] = pt.commands.map((c: any) => c.name), one = names.length === 1, any = names.filter((n) => RUNS_ANY.includes(n));
  const finish = (said: string) => { pt.said = said; partChanged(row, pt); };
  const yes = async () => {
    if (p.busy) { H.say("Wait for the agent to finish, then allow it."); return; }
    if (pt.answering) return;   /* a second press while the first is on its way */
    pt.answering = true;
    try {
      if (!(await H.allowCommands(names, true))) return;
      finish("Allowed: " + names.join(", "));
      sendApp(p, "You may now run " + names.join(", ") + ". Run what was refused and carry on.");
    } finally { pt.answering = false; }
  };
  const done = !!pt.said || pt.shut;
  return (
    <div class={"ask" + en(pt) + (done ? " done" : "")} data-approval={pt.approval ? "1" : undefined}>
      <h4>{pt.said || "The agent was not allowed to run " + names.join(", ")}</h4>
      <p>{"Agents only run programs you have allowed. Allowing " + (one ? "it" : "them") + " lets every Claude, Cursor and OpenCode chat run " + (one ? "this program" : "these programs") + " from now on without asking (you can take that back in Settings). Gemini chats run commands only in Full auto."
        + (any.length ? " Note: " + any.join(", ") + (any.length === 1 ? " can" : " can each") + " run any other program, so allowing " + (any.length === 1 ? "it" : "them") + " is close to allowing everything." : "")}</p>
      <pre>{pt.commands.map((c: any) => c.command).join("\n")}</pre>
      {!done && <div class="act"><button class="pill main" onClick={yes}>{"Allow " + names.join(", ") + " and carry on"}</button><button class="pill" onClick={() => finish("Not allowed: " + names.join(", "))}>Not now</button></div>}
    </div>
  );
}
/* A command the app did not approve by itself for how it is written (not for its program): the card says why in plain
   words and, unless it could read other programs' settings, offers to run that exact command once in this chat. */
function Refused({ pt, row, p }: { pt: Part; row: Row; p: any }) {
  const commands: any[] = pt.commands, runnable = commands.filter((c) => c.once);
  const finish = (said: string) => { pt.said = said; partChanged(row, pt); };
  const yes = async () => {
    if (p.busy) { H.say("Wait for the agent to finish, then answer."); return; }
    if (pt.answering) return;   /* a second press while the first is on its way */
    pt.answering = true;
    try {
      let ok = true;
      for (const c of runnable) { const r = await api("/api/run-once", { agent: p.id, command: c.command }); ok = ok && r && r.ok; }
      if (!ok) { H.say("That command can no longer be run from here."); return; }
      finish("Allowed once");
      sendApp(p, "You may run this exactly as written, one time: " + runnable.map((c) => c.command).join("\n") + "\nRun it now, then carry on.");
    } catch (e) { H.say("Could not reach the app."); } finally { pt.answering = false; }
  };
  const done = !!pt.said || pt.shut;
  return (
    <div class={"ask" + en(pt) + (done ? " done" : "")} data-approval={pt.approval ? "1" : undefined}>
      <h4>{pt.said || (commands.length === 1 ? "A command was not run" : "Some commands were not run")}</h4>
      <div class="why">
        {commands.map((c) => <>
          {/* shown whole, never in a scrolling box; characters that would not show as themselves are written out */}
          <pre class="whole">{c.shown || c.command}</pre>
          <p>{"Not run because " + c.reason}</p>
          {c.no_once && <p>{"There is no button to run it from here, because " + c.no_once + "."}</p>}
        </>)}
      </div>
      {!done && <div class="act">
        {runnable.length > 0 && <button class="pill main" title="Only this exact command, only in this chat, only one time." onClick={yes}>{runnable.length === 1 ? "Run it once" : "Run these once"}</button>}
        <button class="pill" onClick={() => finish(runnable.length ? "Not run" : "Not run: " + commands.map((c) => c.shown || c.command).join(", "))}>{runnable.length ? "Not now" : "OK"}</button>
      </div>}
    </div>
  );
}

/* A compaction: one centred line across the chat with its words between two rules, as T3 Code draws it
   (ContextCompactionTimelineRow): a gentle shimmer while it runs, the error colour when it failed. */
const SHRINK = <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M4 14h6v6M20 10h-6V4M14 10l7-7M3 21l7-7" /></svg>;
const ALERT = <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="10" /><path d="M12 8v4M12 16h.01" /></svg>;
function CompactLine({ c }: { c: any }) {
  const w = compactWords(c);
  return (
    <div class={"compact-line" + (w.failed ? " failed" : "") + (w.running ? " running" : "") + en(c)} role="separator" aria-label={w.text}>
      <span class="cl-in">{w.failed ? ALERT : SHRINK}<span class="cl-t">{w.text}</span></span>
    </div>
  );
}

/* Ephemeral live thinking text: smoothly expands in on mount, slides vertically from paragraph to paragraph as
   reasoning advances, and smoothly collapses & slides out when a tool call, prose, or turn end takes over. */
const THINK_OUT_MS = 320;
const THINK_SLIDE_MS = 320;

function splitThinkingParagraphs(raw: string): string[] {
  return raw
    .split(/\n{2,}/)
    .map((p) => p.trim())
    .filter(Boolean);
}

function ThinkingBlock({ pt }: { pt: Part }) {
  const text = String(pt.text || "").trimEnd();
  const active = !!pt.streaming && text.length > 0;
  const paras = splitThinkingParagraphs(text);
  const currentPara = paras.length ? paras[paras.length - 1] : "";
  const paraIndex = Math.max(0, paras.length - 1);

  const [shown, setShown] = useState(active);
  const [phase, setPhase] = useState<"entering" | "open" | "leaving">(active ? "entering" : "leaving");
  const [exitingPara, setExitingPara] = useState<{ idx: number; text: string } | null>(null);
  const [paraAnimKey, setParaAnimKey] = useState(0);
  const lastParaRef = useRef<{ idx: number; text: string }>({ idx: paraIndex, text: currentPara });
  const stageRef = useRef<HTMLDivElement>(null);
  const curRef = useRef<HTMLDivElement>(null);
  const bodyRef = useRef<HTMLDivElement>(null);

  /* Enter / exit lifecycle driven purely by state transitions (never blocked by fill-mode animations) */
  useEffect(() => {
    if (active) {
      setShown(true);
      setPhase("entering");
      let raf2 = 0;
      const raf1 = requestAnimationFrame(() => {
        raf2 = requestAnimationFrame(() => setPhase("open"));
      });
      return () => {
        cancelAnimationFrame(raf1);
        cancelAnimationFrame(raf2);
      };
    }
    if (!shown) return;
    setPhase("leaving");
    const t = window.setTimeout(() => {
      setShown(false);
    }, THINK_OUT_MS);
    return () => clearTimeout(t);
  }, [active]);

  /* Smooth vertical slide whenever a new thinking paragraph begins */
  useEffect(() => {
    const prev = lastParaRef.current;
    if (active && currentPara) {
      if (paraIndex > prev.idx && prev.text) {
        setExitingPara({ idx: prev.idx, text: prev.text });
        setParaAnimKey((k) => k + 1);
        const t = window.setTimeout(() => setExitingPara(null), THINK_SLIDE_MS);
        lastParaRef.current = { idx: paraIndex, text: currentPara };
        return () => clearTimeout(t);
      }
      lastParaRef.current = { idx: paraIndex, text: currentPara };
    }
  }, [active, paraIndex, currentPara]);

  /* Smoothly morph stage height to the active paragraph and keep long single paragraphs scrolled to latest line */
  useLayoutEffect(() => {
    const stage = stageRef.current;
    const cur = curRef.current;
    if (stage && cur) {
      const h = Math.min(168, cur.scrollHeight || cur.offsetHeight);
      if (h > 0) stage.style.height = h + "px";
    }
    const el = bodyRef.current;
    if (el && active) el.scrollTop = el.scrollHeight;
  }, [currentPara, paraAnimKey, active, phase]);

  if (!shown && !active) return null;
  const shownText = currentPara || lastParaRef.current.text;
  return (
    <div class={"thinking-ephemeral " + phase} aria-live="polite">
      <div class="thinking-ephemeral-in">
        <div class="thinking-stage" ref={stageRef}>
          {exitingPara && (
            <div key={"out-" + exitingPara.idx} class="thinking-para out" aria-hidden="true">
              {exitingPara.text}
            </div>
          )}
          <div
            key={"cur-" + paraIndex}
            ref={curRef}
            class={"thinking-para cur" + (paraAnimKey > 0 ? " slide-in" : "")}
          >
            <div class="thinking-ephemeral-text" ref={bodyRef}>{shownText}</div>
          </div>
        </div>
      </div>
    </div>
  );
}

/* one thing in a turn; drawn again only when it changed (pt.v) */
const PartView = keep(function PartView({ pt, row }: { pt: Part; row: Row; v: number }) {
  const p = row.p;
  switch (pt.k) {
    case "thinking": return <ThinkingBlock pt={pt} />;
    case "steps": return null;
    case "prose": return <Prose pt={pt} from={p.id || ""} v={pt.v} streaming={!!pt.streaming} />;
    /* one card at a time in a chat: an open card behind a newer one waits as a line (chatStore frontCard) */
    case "appcard": return !pt.said && !pt.shut && frontCard(p) !== pt ? <CardWaits title={pt.title} /> : <AppCard pt={pt} row={row} p={p} />;
    case "question": return pt.state === "open" && frontCard(p) !== pt ? <CardWaits title={pt.question} /> : <Question pt={pt} row={row} p={p} />;
    case "apptool": return <AppTool pt={pt} from={p.id || ""} />;
    case "appgroup": return <AppGroup pt={pt} row={row} from={p.id || ""} />;
    case "tag": return <span class={"tag" + en(pt)}>{pt.text}</span>;
    case "xp": return <XpLink x={pt.x} />;
    case "tex": return <Texture pt={pt} row={row} />;
    case "shots": return <div class={"shots" + en(pt)}>{pt.urls.filter((u: string) => withToken(u)).map((u: string) => <button class="shot" onClick={(ev) => zoom((ev.currentTarget.firstChild as HTMLImageElement).src)}><img loading="lazy" decoding="async" src={withToken(u)} alt="Result image" /></button>)}</div>;
    case "blocked": return <Blocked pt={pt} row={row} p={p} />;
    case "refused": return <Refused pt={pt} row={row} p={p} />;
    /* a turn that was stopped or cut short is a quiet line across the chat with the word in its middle, as T3 Code
       marks it (TimelineSystemDivider); anything else that went wrong stays a box of its own, in the error tint */
    case "err": {
      const t = String(pt.text || "").trim(), stop = /^(stopped|interrupted|cancell?ed|aborted)\.?$/i.test(t);
      if (stop && !pt.signIn) return <div class={"sys-line" + en(pt)} role="note"><span>{t.replace(/\.$/, "").replace(/^./, (c) => c.toUpperCase())}</span></div>;
      return <div class={"err" + en(pt)}>{pt.text}{pt.signIn && <SignIn ai={pt.signIn} />}</div>;
    }
    case "compact": return <CompactLine c={pt} />;
    case "line": return <div class={"promo-line" + en(pt)}><span>{pt.text}</span><button class="linkish" onClick={pt.press}>{pt.go}</button></div>;
  }
  return null;
}, (a, b) => a.pt === b.pt && a.v === b.v);

/* When a turn has no visible output yet (only collapsed "steps" and no undo), render its header only while that
   turn is actively working; once finished, empty turns collapse out so helper chats never stack repeated "Gemini" labels. */
function EmptyTurn({ row }: { row: Row }) {
  useChatStatusTick(row.p);
  const p = row.p;
  if (!p || !p.busy || p.turn !== row) return <div class="turn-empty" style="height:0;margin:0;padding:0;overflow:hidden" aria-hidden="true" />;
  return (
    <div class={"turn" + en(row)}>
      <div class="label">{row.label}{row.acct && <span class="acct">{" · " + row.acct}</span>}</div>
      <Working row={row} />
    </div>
  );
}

/* the agent's turn: who answered, then its steps, words and cards in the order they came */
function Turn({ row }: { row: Row }) {
  const p = row.p, u = row.undo;
  const hasVisible = row.parts.some((pt: Part) => pt.k !== "steps" && (pt.k !== "thinking" || !!pt.streaming) && (pt.k !== "prose" || !!String(pt.text || "").trim()) && (pt.k !== "tag" || !!String(pt.text || "").trim()));
  if (!u && !hasVisible && !(p && p.busy && p.turn === row)) return <EmptyTurn row={row} />;
  const undo = async () => {
    if (u.said || u.working) return;   /* one undo at a time: a second press would undo the turn before too */
    u.working = true;
    u.text = "Undoing..."; touch(row);
    let r: any = null;
    try { r = await api("/api/plugin", { action: "revert", agent: p.id }); } catch (e) {}
    u.text = (r && r.text) || "Could not undo."; u.said = true; u.working = false; touch(row);
  };
  return (
    <div class={"turn" + en(row)}>
      <div class="label">{row.label}{row.acct && <span class="acct">{" · " + row.acct}</span>}</div>
      {row.parts.map((pt: Part) => <PartView key={pt.id} pt={pt} row={row} v={pt.v} />)}
      {p && (p.turn === row || p.lastTurn === row) && <Working row={row} />}
      {u && <button class={"undo-turn" + (u.said ? " said" : "")} title="Undoes the changes agents made in Studio since this turn began, and puts scripts back as they were. It stops if your own edit is the newest step." onClick={undo}>{u.text}</button>}
      {/* what the learning reviewer saved after this reply: its own line, always in sight (Retry and Fork stay under the turn, on hover) */}
      {row.learned && <LearnedChip row={row} />}
      <TurnActs row={row} />
    </div>
  );
}
/* the newest turn while its chat works and its message has not come: the stars at its foot with what it is doing
   (the step it is on, else "Thinking"), each step fading into the next, and the line fading away as the message
   comes. Live tool details and the latest output tail show right inside the sheen text. */
function Working({ row }: { row: Row }) {
  useTick();
  const p = row.p, last = row.parts[row.parts.length - 1];
  const on = !!p && !!p.busy && p.turn === row && !(last && last.k === "prose" && last.streaming);
  const stepItem = last && last.k === "steps" && last.live && last.list.length ? last.list[last.list.length - 1] : null;
  let text = p && p.now && p.now !== "Writing" && p.now !== "Working" ? p.now : "Thinking";
  let tip = text;
  if (stepItem) {
    const base = String(stepItem.t || "").trim();
    const tail = String(stepItem.out || "").split(/\r?\n/).map((l: string) => l.trim()).filter(Boolean).pop() || "";
    const detail = String(stepItem.d || "").replace(/\s+/g, " ").trim();
    const extra = tail || detail;
    const shownExtra = extra.length > 72 ? extra.slice(0, 71) + "…" : extra;
    text = base ? (shownExtra ? `${base} — ${shownExtra}` : base) : (shownExtra || text);
    tip = [base, detail, tail].filter(Boolean).join("\n") || text;
  }
  return <NowLine on={on} text={text} tip={tip} since={(p && p.since) || 0} />;
}
/* Under the pointer, at the foot of a reply: Retry on the newest one (always in sight when it failed), and Fork chat
   from here on any. Neither while the chat works. */
/* Retry sends again the message this reply answers: only the newest reply, and only to a message the user typed */
function retryable(row: Row): Row | null {
  const p = row.p, you = p && (p.lastYou as Row | null);
  const last = p && p.lastTurn === row;
  return last && you && you.typed && row.nUser === you.n + 1 ? you : null;
}
function TurnActs({ row }: { row: Row }) {
  useChatStatusTick(row.p);   /* drawn again as the chat starts and stops working, and as newer replies come */
  const p = row.p;
  if (!canRewind(p) || !p.lastYou) return null;
  const isDir = !!(p && (p.persistent || isDirectorChatId(p.id)));
  const you = retryable(row), failed = !!you && row.parts.some((x: Part) => x.k === "err");
  if (!you && isDir) return null;
  const retry = () => { const y = retryable(row); if (y) resendFrom(p, y.n, y.text, y.text); };
  return (
    <div class={"turn-acts" + (failed ? " shown" : "")}>
      {you && <button class="linkish retry" title="Go back to your last message and send it again. The AI starts a fresh conversation with the chat up to there." onClick={retry}>Retry</button>}
      {!isDir && <button class="linkish" title="Start a new chat with this conversation up to here. This chat stays as it is." onClick={() => forkFrom(p, row.nUser)}>Fork chat from here</button>}
    </div>
  );
}
/* Edit and resend under your message, while the chat is not working (drawn again as that changes) */
function YouActs({ row, edit }: { row: Row; edit(): void }) {
  useChatStatusTick(row.p);
  if (!row.typed || typeof row.n !== "number" || !canRewind(row.p)) return null;
  return <div class="you-acts"><button class="linkish" title="Change this message and send it again from here" onClick={edit}>Edit and resend</button></div>;
}
/* Your message. One you typed can be edited and sent again: the chat goes back to it, and the words open for editing
   in the same bubble. */
function You({ row }: { row: Row }) {
  const p = row.p, [edit, setEdit] = useState(false), box = useRef<HTMLTextAreaElement>(null), [going, setGoing] = useState(false);
  /* Latch mount-time freshness so the morph entrance finishes smoothly even if the server confirms the row mid-flight */
  const morphOnMount = useRef(fresh(row.born) && !row.wasStreaming).current;
  useLayoutEffect(() => {
    const b = box.current; if (!edit || !b) return;
    b.value = row.text || ""; b.style.height = "auto"; b.style.height = Math.min(b.scrollHeight, 320) + "px";
    b.focus(); b.setSelectionRange(b.value.length, b.value.length);
  }, [edit]);
  const fit = () => { const b = box.current; if (b) { b.style.height = "auto"; b.style.height = Math.min(b.scrollHeight, 320) + "px"; } };
  const go = async () => {
    const t = (box.current ? box.current.value : "").trim();
    if (!t || going) return;
    setGoing(true);
    const ok = await resendFrom(p, row.n, row.text, t);
    setGoing(false); if (ok) setEdit(false);   /* once it went, the chat is drawn again without this row; keep draft if it failed */
  };
  return (
    <div class={"you" + (morphOnMount ? " morph-in" : "") + (edit ? " editing" : "")}>
      {row.images && <div class="pics">{row.images.filter((src: string) => withToken(src)).map((src: string) => <img loading="lazy" decoding="async" src={withToken(src)} alt="Attached image" onClick={(ev) => zoom((ev.currentTarget as HTMLImageElement).src)} />)}</div>}
      {row.files && <div class="docs">{row.files.map((label: string) => <span class="d"><FileTile label={label} /></span>)}</div>}
      {edit
        ? <div class="you-edit">
            <textarea ref={box} rows={1} aria-label="Your message, to send again" onInput={fit}
              onKeyDown={(e) => { if (e.key === "Enter" && !e.shiftKey && !e.isComposing) { e.preventDefault(); go(); } else if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); setEdit(false); } }} />
            <p class="you-note">The chat goes back to here and starts a fresh conversation with what came before. Files changed after this message stay as they are.</p>
            <div class="act"><button class="pill" disabled={going} onClick={() => setEdit(false)}>Cancel</button><button class="pill main" disabled={going} onClick={go}>{going ? "Sending..." : "Resend from here"}</button></div>
          </div>
        : <div>{row.text}</div>}
      {!edit && <YouActs row={row} edit={() => setEdit(true)} />}
    </div>
  );
}

/* a new chat mentions only what is missing for its work: its AI, and Studio for a Roblox project */
function Needs() {
  useTick();
  return <>{H.helloNeeds().map(([ok, name, what]: [boolean, string, string]) => <div class="c-row"><span class={"dot" + (ok ? " ok" : "")} /><div><b>{name}</b><small>{what}</small></div></div>)}</>;
}
function Hello({ row }: { row: Row }) {
  return (
    <div class={"hello" + en(row)}>
      <img class="sigil" src="/logo.png" alt="" /><h1>What are we <span>building today?</span></h1>
      <p class="lede">{row.lede || "Say it in plain words. I show you what I made before calling it done."}</p>
      <div class="hello-needs"><Needs /></div>
      <StartCard p={row.p} />
    </div>
  );
}

/* The card that asks before undoing one chat's night. It checks once more that the night is still there to undo
   before it calls the app. While the call is on its way the chat is marked (nightUndoing), so its undo is offered
   nowhere else until the app has answered. */
function NightAsk({ row }: { row: Row }) {
  const p = row.p, tl = tlOf(p);
  const when = new Date((p.night.start || 0) * 1000).toLocaleString([], { weekday: "short", hour: "numeric", minute: "2-digit" });
  const what = [p.night.studio ? "the agents' changes in Studio since then, step by step, stopping at the first step that is yours; and the text of every script goes back to how it was then, your own and other chats' script edits included (first, the scripts as they are now are saved in the game's folder, in .fridae/before-undo/ under the time of the undo)" : "", p.night.commit ? "the project's files, as they were at the checkpoint (the night's versions stay in git history)" : ""].filter(Boolean);
  const undo1 = async (filesOnly: boolean) => {
    if (p.nightUndoing) return;                                               /* already on its way */
    if (!nightOpen(p) || !H.agents.has(p.id)) { drop(tl, row); return; }      /* undone meanwhile, at work again, or closed */
    row.busy = filesOnly ? "files" : "go"; touch(row);
    p.nightUndoing = true; paintNightTag(p);
    let r; try { r = await api("/api/undo-night", { agent: p.id, files_only: filesOnly }); } catch (e) { r = null; }
    p.nightUndoing = false;
    if (r && r.ok) { drop(tl, row); p.nightUndone = true; paintNightTag(p); return; }
    paintNightTag(p);
    row.busy = "";
    /* it stays open and says why; when the app refused only Studio's part, the files alone can still go back */
    if (r && r.files_only) { row.said = r.text || " "; row.files = true; }
    else row.said = (r && r.text) || "Could not undo the night.";
    touch(row);
  };
  return (
    <div class={"ask night-ask" + en(row)} data-chat={p.id}>
      <h4>Undo the night?</h4>
      <p>{row.said ? row.said.trim() : "Goes back to " + when + ", when the overnight run in “" + p.name + "” began. Undone: " + what.join("; and ") + ". The task cards are kept. Studio must still be open on the same place."}</p>
      <div class="act">
        <button class="pill main" disabled={!!row.busy} onClick={() => undo1(false)}>{row.busy === "go" ? "Undoing..." : "Undo the night"}</button>
        {/* shown only after the app refused Studio's part: the files go back, Studio is left as it is */}
        <button class="pill" hidden={!row.files} disabled={!!row.busy} onClick={() => undo1(true)}>{row.busy === "files" ? "Undoing..." : "Undo the files only"}</button>
        <button class="pill" disabled={!!row.busy} onClick={() => drop(tl, row)}>Keep it</button>
      </div>
    </div>
  );
}

function DirectorMentionRow({ row }: { row: Row }) {
  const ref = useRef<HTMLDivElement>(null);
  const reply = row.reply || "";
  const from = (row.p && row.p.id) || "";
  useLayoutEffect(() => {
    if (!ref.current) return;
    ref.current.innerHTML = reply ? md(reply) : "";
    wireChips(ref.current, from);
  }, [reply, from, row.v]);
  const st = row.status || "working";
  return (
    <div class={"dir-mention-card" + en(row)} role="region" aria-label="Director response">
      <div class="dm-head">
        <span class={"dm-dot " + (st === "working" ? "busy" : st === "error" ? "is-err" : "ok")} aria-hidden="true" />
        <span class="dm-badge">@director</span>
        <span class="dm-status">
          {st === "working" ? (row.phase || "Reading this chat…") : st === "error" ? "Could not reach Director" : "Handled"}
        </span>
        <span class="grow" />
        <button type="button" class="linkish dm-open" onClick={() => openRoutines("overview")}>Open Director</button>
      </div>
      {row.request && <div class="dm-req">{row.request}</div>}
      {st === "error" && row.error && <p class="dm-err">{row.error}</p>}
      <div class="dm-body md" ref={ref} hidden={!reply} />
    </div>
  );
}

export function RowBody({ row }: { row: Row }) {
  const p = row.p;
  switch (row.k) {
    case "turn": return <Turn row={row} />;
    case "you": return <You row={row} />;
    case "tag": return <span class={(row.cls || "tag") + en(row)}>{row.text}</span>;
    case "dir_mention": return <DirectorMentionRow row={row} />;
    case "hello": return <Hello row={row} />;
    case "xp": return <XpLink x={row.x} />;
    case "night": return <span class={"tag" + en(row)}><span>{row.text}</span>{!row.old && <button class="linkish" hidden={!row.btn} title="Put Studio back as it was before the overnight run began" onClick={() => askNight(p)}>Undo the night</button>}</span>;
    case "nightask": return <NightAsk row={row} />;
    case "compact": return <CompactLine c={row} />;
    case "card": return <div class={"ask app-note" + en(row)}><h4>{row.title}</h4><p style="white-space: pre-line">{row.text}</p></div>;
    case "wait": return <div class={"wait-row" + en(row)}><Waiting path={row.path} /></div>;
    case "queue": return <QueueBox row={row} />;
  }
  return null;
}

/* Queued messages list: each item morphs in smoothly and collapses smoothly out when sent or removed. */
const QUEUE_OUT_MS = 240;
function QueueBox({ row }: { row: Row }) {
  const p = row.p;
  const items: any[] = Array.isArray(row.items) ? row.items : [];
  const [rendered, setRendered] = useState<{ item: any; leaving: boolean }[]>(() => items.map((item) => ({ item, leaving: false })));
  const timers = useRef<Map<string, number>>(new Map());

  useEffect(() => {
    const liveIds = new Set(items.map((q) => q.qid));
    setRendered((prev) => {
      const next: { item: any; leaving: boolean }[] = [];
      for (const entry of prev) {
        if (liveIds.has(entry.item.qid)) {
          const t = timers.current.get(entry.item.qid);
          if (t) { clearTimeout(t); timers.current.delete(entry.item.qid); }
          const freshItem = items.find((q) => q.qid === entry.item.qid) || entry.item;
          next.push({ item: freshItem, leaving: false });
        } else if (!entry.leaving) {
          next.push({ item: entry.item, leaving: true });
          const qid = entry.item.qid;
          const t = window.setTimeout(() => {
            timers.current.delete(qid);
            setRendered((cur) => cur.filter((x) => x.item.qid !== qid));
          }, QUEUE_OUT_MS);
          timers.current.set(qid, t);
        } else {
          next.push(entry);
        }
      }
      for (const q of items) {
        if (!next.some((x) => x.item.qid === q.qid)) next.push({ item: q, leaving: false });
      }
      return next;
    });
  }, [items]);

  useEffect(() => () => { timers.current.forEach((t) => clearTimeout(t)); timers.current.clear(); }, []);

  if (!rendered.length) return null;
  const hook = !!caps(H.chatAi(p)).steerable_hooks;
  const act = p.busy && hook ? "Steer now" : "Send now";
  const tip = p.busy ? (hook ? "Give it this now. It reads it at its next step and carries on." : "Stop what it's doing and send this now.") : "Send this now.";
  return (
    <div class="qbox">
      {rendered.map(({ item: q, leaving }) => (
        <div class={"qitem-wrap" + (leaving ? " leaving" : "")} key={q.qid}>
          <div class="qitem-in">
            <div class={"you queued" + (leaving ? "" : " morph-in")}>
              <div>{q.text}</div>
              <span class="qmeta">
                {row.paused ? "Held while the studio run is paused. Sent when you press Resume." : row.kept ? "Kept. Sent with your next message." : "Queued · sends next"}
                {!row.paused && !leaving && <button title={tip} onClick={(ev) => queueCall(ev, "/api/send-now", p.id, q.qid, act)}>{act}</button>}
                {!leaving && <button onClick={(ev) => queueCall(ev, "/api/unqueue", p.id, q.qid, "Remove")}>Remove</button>}
              </span>
            </div>
          </div>
        </div>
      ))}
    </div>
  );
}
