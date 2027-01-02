/* The manager's jobs, in its message box: one line that says how they stand, which grows into the menu of them and back
   (jobsMorph.ts). A row is a chat, never a chat's steps; pressing it shows what it is at and what can be done. Finished
   ones fold into one line. */
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { host } from "../host";
import { useStore } from "../store";
import { AiLogo, AI_NAME } from "../ui/AiLogo";
import { Chevron, Check, Dots, stroke } from "../ui/icons";
import { flipRowMenu, menu } from "../sidebar/ProjectMenu";
import { Stars, useTook } from "../chat/Twinkle";
import { AccountMark, BrowserMark, MailMark } from "../ui/BotMark";
import { Computer } from "../remote/Computer";
import { halt, listen, spell, still } from "../util";
import { askManager, countWords, inOrder, managerByChat, managers, type Ask, type JobState } from "./model";
import { projectName, type Manager } from "./model";
import { attentionRows, explain } from "./supervision";
import { Segmented } from "../ui/Segmented";
import { JobsMorph } from "./jobsMorph";
import { canDismiss, canRetry, canStop, dismiss, dismissed, frontCard, keep, keyOfJob, UNDO_MS } from "./jobActions";
import "./manager.css";

const FEW_DONE = 3;
const CLOCK = stroke(14, 16, 1.5, <><circle cx="8" cy="8" r="5.6" /><path d="M8 5v3.2l2 1.3" /></>);
const STOPPED = stroke(14, 16, 1.5, <><circle cx="8" cy="8" r="5.6" /><path d="M5.6 8h4.8" /></>);
const FAIL = stroke(14, 16, 1.5, <><circle cx="8" cy="8" r="5.6" /><path d="M8 5.2v3.4M8 10.9v.1" /></>);
const AGAIN = stroke(16, 16, 1.5, <path d="M13 8a5 5 0 1 1-1.5-3.6M13 2v2.9h-2.9" />);
const STOP = stroke(16, 16, 1.5, <rect x="4.5" y="4.5" width="7" height="7" rx="1.2" />);
const mark = (s: JobState) =>
  s === "working" ? <Stars variant="mini" size={16} /> : s === "needs" ? <span class="mg-dot" /> : s === "waiting" ? CLOCK : s === "failed" ? FAIL : s === "stopped" ? STOPPED : Check;
const SAY: Record<JobState, string> = { working: "Working", needs: "Needs you", waiting: "Waiting", stopped: "Stopped", failed: "Failed", done: "Done" };
const GROUPS: JobState[] = ["needs", "working", "waiting", "failed", "stopped"];
const NONE = { waiting: 0, working: 0, needs: 0, done: 0, stopped: 0, failed: 0 };
const Took = ({ since }: { since: number }) => <span class="mg-time">{useTook(true, since, spell)}</span>;

const OWN = { browser: [BrowserMark, "The Bot does this itself, in its browser"], mail: [MailMark, "The Bot does this itself, in your mail"], account: [AccountMark, "The Bot does this itself, in an account you connected to it"] } as const;

type Line = ReturnType<typeof inOrder>[number] & { owner: Manager; ask?: Ask };
type Do = "retry" | "stop" | "dismiss" | "answer" | "open";
type RowProps = { r: Line; here: string; across: boolean; open: boolean; busy: boolean; flip: () => void; act: (what: Do, r: Line, target?: string) => void };

function Row({ r, here, across, open, busy, flip, act }: RowProps) {
  const { job, chat, now, owner, ask } = r, ai = chat?.ai || "";
  const saved = useStore((s) => (chat ? "" : (s.saved.chats || []).find((c: any) => c.id === job.chat)?.ai || ""));
  const info = explain(r, owner.jobs, ask), id = "mg-" + keyOfJob(owner, job).replace(/[^\w-]/g, "_");
  const target = (ask && now.state === "needs" ? owner.chat : info.target) || (info.attention ? owner.chat : "");
  const latest = job.decisions?.at(-1);
  const title = across ? projectName(owner.project) + " · " + job.title : job.title;
  const known = !!job.chat && !!(chat || saved);
  // the line says what happened; what to do about it is under it
  const line = now.state === "failed" ? now.words : info.words, more = info.words.startsWith(line) ? info.words.slice(line.length).replace(/^ · /, "") : info.words;
  const text = useRef<HTMLElement>(null), [cut, setCut] = useState(false);
  const quick = canStop(owner, job) ? (["stop", "Stop", STOP] as const) : canRetry(owner, job) ? (["retry", job.state === "stopped" ? "Resume" : "Retry", AGAIN] as const) : null;
  const dots = known && <button type="button" class="icon mg-dots p-more" aria-label={"More for " + job.title} title="More" aria-haspopup="menu" onClick={(ev) => flipRowMenu("c:" + job.chat, ev.currentTarget)}>{Dots}</button>;
  return (
    <li class={"mg-row is-" + now.state + (open ? " open" : "") + (cut ? " mg-long" : "")} data-job={keyOfJob(owner, job)} onContextMenu={(ev) => { if (known && flipRowMenu("c:" + job.chat, { x: ev.clientX, y: ev.clientY })) ev.preventDefault(); }}>
      <button type="button" class="mg-job" aria-expanded={open} aria-controls={id} title={`${title}${job.far ? ` on ${job.far.name}` : ""}. ${SAY[now.state]}: ${info.words}`}
        onClick={() => { const t = text.current; setCut(!!t && t.scrollWidth > t.clientWidth); flip(); }}>
        <span class="mg-mark" aria-hidden="true">{mark(now.state)}</span>
        <span class="mg-t"><b>{title}</b><small ref={text}>{line}</small></span>
        {job.far && <Computer name={job.far.name} />}
        {now.since > 0 ? <Took since={now.since} /> : null}
        {job.own && <span class="mg-ai" role="img" aria-label={OWN[job.own][1]} title={OWN[job.own][1]}>{OWN[job.own][0]}</span>}
        {!job.own && (ai || saved) && <span class="mg-ai" title={AI_NAME[ai || saved] || ai || saved}><AiLogo ai={ai || saved} size={14} /></span>}
      </button>
      {quick ? <button type="button" class="icon mg-quick" disabled={busy} title={quick[1]} aria-label={quick[1] + " " + job.title} onClick={() => act(quick[0], r)}>{quick[2]}</button> : dots}
      <div class="mg-detail" id={id} inert={!open}><div><div class="mg-in">
        {cut && <p class="mg-whole">{line}</p>}
        {more && <p>{more}</p>}
        {latest && <p>Question {latest.state}{latest.after?.length ? " · Affects " + latest.after.map((x) => owner.jobs.find((j) => j.id === x)?.title || x).join(", ") : ""}</p>}
        <div class="mg-acts">
          {quick && <button type="button" class={quick[0] === "retry" ? "first" : ""} disabled={busy} onClick={() => act(quick[0], r)}>{quick[1]}</button>}
          {now.state === "needs" && ask && owner.chat === here ? <button type="button" class="first" onClick={() => act("answer", r)}>Answer</button>
            : target && target !== here && <button type="button" onClick={() => act("open", r, target)}>Open chat</button>}
          {info.url && <a href={info.url} target="_blank" rel="noopener noreferrer">{info.label} ↗</a>}
          {canDismiss(owner, job) && <button type="button" class="quiet" title="Take it off this list. Its chat stays." onClick={() => act("dismiss", r)}>Dismiss</button>}
          {quick && dots}
        </div>
      </div></div></div>
    </li>
  );
}

/** `aside`: something else of the message box is open over it. */
export function Jobs({ chat, aside = false }: { chat: string; aside?: boolean }) {
  const byKey = managers.use(), gone = dismissed.use(), m = managerByChat(byKey, chat), chats = useStore("chats");
  const urgent = attentionRows(Object.values(byKey), chats).filter((r) => !gone[keyOfJob(r.owner, r.job)]);
  return m && (m.jobs.length || urgent.length) ? <Menu key={chat} m={m} chat={chat} aside={aside} gone={gone} urgent={urgent} /> : null;
}

type Said = { words: string; then?: { word: string; run: () => void } };
function Menu({ m, chat, aside, gone, urgent }: { m: Manager; chat: string; aside: boolean; gone: Record<string, unknown>; urgent: ReturnType<typeof attentionRows> }) {
  const chats = useStore("chats");
  const [open, setOpen] = useState(false), [all, setAll] = useState(false), [shown, setShown] = useState(""), [filter, pick] = useState<"jobs" | "attention">("jobs");
  const [said, setSaid] = useState<Said | null>(null), [busy, setBusy] = useState<Record<string, true>>({});
  const shell = useRef<HTMLElement>(null), bar = useRef<HTMLButtonElement>(null), label = useRef<HTMLElement>(null), scroll = useRef<HTMLDivElement>(null), list = useRef<HTMLDivElement>(null);
  const morph = useRef<JobsMorph | null>(null), pulled = useRef(false), live = useRef(true);

  // (this Bot's own are in the list as it is: the other view is for those of other projects)
  const elsewhere = urgent.some((r) => r.owner.key !== m.key), across = filter === "attention" && elsewhere;
  const of = (r: ReturnType<typeof inOrder>[number], owner: Manager): Line => ({ ...r, owner, ask: owner.asks.find((a) => a.job === r.job.id) });
  const mine = inOrder(m.jobs, chats, m.asks).filter((r) => !gone[keyOfJob(m, r.job)]).map((r) => of(r, m));
  const rows = across ? urgent.map((r) => of(r, r.owner)) : mine;
  const done = rows.filter((r) => r.now.state === "done"), going = rows.length - done.length;
  const word = (s: JobState, n: number) => countWords({ ...NONE, [s]: n });
  const groups: { state: JobState; words: string; rows: Line[] }[] = GROUPS.map((state) => ({ state, rows: rows.filter((r) => r.now.state === state), words: "" })).filter((g) => g.rows.length).map((g) => ({ ...g, words: word(g.state, g.rows.length) }));
  if (!going) groups.push({ state: "done", words: "All done", rows: all ? done : done.slice(0, FEW_DONE) });
  const hidden = going ? done.length : Math.max(0, done.length - FEW_DONE);

  /* ---- what changed place slides there ---- */
  const sign = groups.map((g) => g.state + ":" + g.rows.map((r) => keyOfJob(r.owner, r.job))).join("|"), was = useRef(sign), before = useRef<Map<string, number> | null>(null), held = useRef("");
  const places = () => { const top = list.current!.getBoundingClientRect().top, out = new Map<string, number>(); for (const el of list.current!.querySelectorAll<HTMLElement>("[data-job], .mg-h")) out.set(el.dataset.job || el.dataset.head!, el.getBoundingClientRect().top - top); return out; };
  // (read while the list is still as it was: a job that goes to another group is a new row there)
  if (sign !== was.current && list.current) {
    before.current = morph.current?.settled && !still() ? places() : null;
    held.current = (document.activeElement?.closest?.("[data-job]") as HTMLElement | null)?.dataset.job || "";
  }
  useLayoutEffect(() => {
    const moved = sign !== was.current; was.current = sign;
    morph.current?.refresh();
    if (!moved) return;
    const old = before.current, hold = held.current; before.current = null; held.current = "";
    if (old) for (const el of list.current!.querySelectorAll<HTMLElement>("[data-job], .mg-h")) {
      const y = old.get(el.dataset.job || el.dataset.head!), dy = y === undefined ? 0 : y - places().get(el.dataset.job || el.dataset.head!)!;
      if (y === undefined) el.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 220, easing: "ease-out" });
      else if (Math.abs(dy) > 1) el.animate([{ transform: `translateY(${dy}px)` }, { transform: "none" }], { duration: 300, easing: "cubic-bezier(.22,1,.36,1)" });
    }
    if (hold && !shell.current!.contains(document.activeElement)) (jobButton(hold) || bar.current)?.focus({ preventScroll: true });
  });
  const buttons = () => [...list.current!.querySelectorAll<HTMLElement>(".mg-job, .mg-more")];
  const jobButton = (k: string) => [...list.current!.querySelectorAll<HTMLElement>("[data-job]")].find((el) => el.dataset.job === k)?.querySelector<HTMLElement>(".mg-job");

  const turn = (on: boolean) => {
    if (!on && list.current!.contains(document.activeElement)) bar.current!.focus({ preventScroll: true });
    if (!on) pick("jobs");
    setOpen(on);
  };
  const turnNow = useRef(turn); turnNow.current = turn;

  useLayoutEffect(() => {
    const at = { shell: shell.current!, bar: bar.current!, label: label.current!, scroll: scroll.current!, list: list.current! };
    const mo = morph.current = new JobsMorph(at);
    mo.refresh();
    const ro = new ResizeObserver(() => requestAnimationFrame(() => { if (live.current) mo.refresh(); }));
    ro.observe(at.list); const dock = at.shell.closest(".dock"); if (dock) ro.observe(dock);
    void document.fonts?.ready.then(() => { if (live.current) mo.refresh(); });
    const ended = (e: PointerEvent) => { const on = mo.up(e); if (on !== null) turnNow.current(on); };
    const offs = [
      listen(window, "pointermove", (e: PointerEvent) => { if (mo.move(e)) pulled.current = true; }),
      listen(window, "pointerup pointercancel", ended), listen(window, "resize", () => mo.refresh()),
    ];
    return () => { live.current = false; ro.disconnect(); mo.stop(); offs.forEach((off) => off()); };
  }, []);
  useLayoutEffect(() => { morph.current!.go(open); if (!open) { setShown(""); setAll(false); } }, [open]);
  useEffect(() => { if (aside) turnNow.current(false); }, [aside]);

  const state = useRef({ open, shown }); state.current = { open, shown };
  useEffect(() => {
    const inMain = (t: EventTarget | null) => t === document.body || (t instanceof Element && !!t.closest(".main > .dock, .main > .scroll-frame"));
    return listen(window, "keydown", (e: KeyboardEvent) => {
      if (e.isComposing || e.defaultPrevented || menu.get().on) return;
      if (e.altKey && !e.ctrlKey && !e.metaKey && !e.shiftKey && e.code === "KeyJ" && inMain(e.target)) { halt(e); turnNow.current(!state.current.open); bar.current!.focus({ preventScroll: true }); }
      else if (e.key === "Escape" && state.current.open && inMain(e.target)) {
        halt(e);
        const k = state.current.shown;
        if (k && list.current!.contains(document.activeElement)) { setShown(""); jobButton(k)?.focus({ preventScroll: true }); } else turnNow.current(false);
      }
    }, true);
  }, []);
  // a press in the conversation or beside it puts the menu away
  useEffect(() => open ? listen(document, "pointerdown", (e: PointerEvent) => {
    const t = e.target as Element;
    if (t.closest?.(".main, #side") && !t.closest(".composer, #proj-menu")) turnNow.current(false);
  }) : undefined, [open]);

  const arrows = (e: KeyboardEvent) => {
    if (!["ArrowDown", "ArrowUp", "Home", "End"].includes(e.key) || e.altKey || e.ctrlKey || e.metaKey) return;
    const t = e.target as HTMLElement;
    if (t.closest(".mg-filter")) return;
    e.preventDefault();
    if (!open) setOpen(true);
    const stops = [bar.current!, ...buttons()], row = t.closest<HTMLElement>("[data-job]");
    const i = t === bar.current ? 0 : Math.max(0, stops.indexOf(row?.querySelector<HTMLElement>(".mg-job") || t));
    const to = e.key === "Home" ? 1 : e.key === "End" ? stops.length - 1 : Math.min(stops.length - 1, Math.max(0, i + (e.key === "ArrowDown" ? 1 : -1)));
    const el = stops[to];
    // (its list can't have the keyboard while it is shut: once it is drawn open)
    const go = () => { el?.focus({ preventScroll: !morph.current?.settled }); if (to === 1 && morph.current?.settled) scroll.current!.scrollTop = 0; };
    if (open) go(); else requestAnimationFrame(() => requestAnimationFrame(go));
  };

  /* ---- what can be done ---- */
  useEffect(() => { if (!said) return; const t = setTimeout(() => setSaid(null), UNDO_MS); return () => clearTimeout(t); }, [said]);
  const named = (rs: Line[]) => (rs.length === 1 ? `“${rs[0].job.title}”` : `${rs.length} jobs`);
  async function tell(what: "retry" | "stop", rs: Line[]) {
    const ks = rs.map((r) => keyOfJob(r.owner, r.job));
    setBusy((b) => ({ ...b, ...Object.fromEntries(ks.map((k) => [k, true as const])) }));
    const went: Line[] = [], resumed = rs.every((r) => r.job.state === "stopped");
    let why = "";
    for (const r of rs) {
      const a = await askManager(r.owner.key, { action: "job", id: r.job.id, state: what });
      if (a.ok) went.push(r); else why = a.error || "That did not work.";
    }
    if (live.current) {
      setBusy((b) => Object.fromEntries(Object.entries(b).filter(([k]) => !ks.includes(k))) as Record<string, true>);
      if (went.length) {
        setShown("");
        // (a turn that began can't be taken back, so what undoes it is called what it is)
        setSaid(what === "stop" ? { words: "Stopped " + named(went), then: { word: "Resume", run: () => void tell("retry", went.map((r) => ({ ...r, job: { ...r.job, state: "stopped" } }))) } }
          : { words: (resumed ? "Resumed " : "Retrying ") + named(went), then: { word: "Stop", run: () => void tell("stop", went) } });
      }
    }
    if (why) host.say(why);
  }
  const act = (what: Do, r: Line, target = "") => {
    if (what === "retry" || what === "stop") void tell(what, [r]);
    else if (what === "open") { turn(false); host.openChatById(target); }
    else if (what === "answer") { turn(false); frontCard.set(r.ask!.card); requestAnimationFrame(() => document.querySelector<HTMLElement>(".mg-asks :is(.q-card, .appcard) :is(button, input, textarea)")?.focus({ preventScroll: true })); }
    else {
      setShown(""); dismiss(r.owner, r.job);
      setSaid({ words: "Dismissed " + named([r]), then: { word: "Undo", run: () => { keep(r.owner, r.job); setSaid(null); } } });
    }
  };

  const row = (r: Line) => {
    const k = keyOfJob(r.owner, r.job);
    return <Row key={k} r={r} here={chat} across={across} open={shown === k} busy={!!busy[k]} act={act} flip={() => {
      const next = shown === k ? "" : k; setShown(next);
      const li = next && jobButton(k)?.parentElement; if (li) morph.current!.show(li);
    }} />;
  };
  return (
    <div class="mg-wrap">
      <section class={"mg-jobs" + (open ? " open" : "")} aria-label="Jobs" ref={shell} onKeyDown={arrows}>
        <button type="button" class="mg-head" ref={bar} aria-expanded={open} aria-controls="mg-list" title="Jobs (Alt+J)"
          onPointerDown={(e) => { pulled.current = false; morph.current!.down(e); }} onClick={() => { if (pulled.current) pulled.current = false; else turn(!open); }}>
          <b ref={label}>Jobs</b><span class="mg-sum">{groups.map((g) => g.words).join(" · ")}</span>
          <span class="mg-chev" aria-hidden="true">{Chevron}</span>
        </button>
        {groups.slice(1).map((g) => <span class="mg-sep" aria-hidden="true" key={g.state}>·</span>)}
        <div class={"mg-note" + (open && said ? " on" : "")} inert={!open || !said}>
          <span role="status" title={said?.words}>{open ? said?.words : ""}</span>
          {said?.then && <button type="button" onClick={said.then.run}>{said.then.word}</button>}
        </div>
        <div class="mg-scroll" ref={scroll}>
          <div class="mg-list" id="mg-list" ref={list} inert={!open}>
            {elsewhere && <div class="mg-filter" data-tail>
              <Segmented<"jobs" | "attention"> label="Filter jobs" value={across ? "attention" : "jobs"} onPick={pick}
                options={[{ value: "jobs", label: "All jobs" }, { value: "attention", label: "Needs attention · " + urgent.length, title: "Across projects" }]} />
            </div>}
            {groups.map((g) => {
              const again = g.state === "failed" ? g.rows.filter((r) => canRetry(r.owner, r.job)) : [];
              return <div class={"mg-group is-" + g.state} data-group key={g.state}>
                <div class="mg-h" data-head={g.state}><span class="mg-word" id={"mg-w-" + g.state}>{g.words}</span>
                  {again.length > 1 && <button type="button" class="mg-all" disabled={again.some((r) => busy[keyOfJob(r.owner, r.job)])} onClick={() => void tell("retry", again)}>Retry all</button>}
                </div>
                <ul aria-labelledby={"mg-w-" + g.state}>{g.rows.map(row)}</ul>
              </div>;
            })}
            {hidden > 0 && <div class="mg-rest" data-tail>
              <button type="button" class="mg-more" aria-expanded={all} onClick={() => setAll(!all)}>{all ? "Hide what is done" : `${done.length} done`}</button>
              {all && going > 0 && <ul>{done.map(row)}</ul>}
            </div>}
          </div>
        </div>
      </section>
    </div>
  );
}
