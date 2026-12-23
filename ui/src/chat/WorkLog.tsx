/* A turn's work log: its thoughts and steps, folded under the line that says what the turn is doing. Once the turn is
   finished it is above the answer instead, under how long the turn took ("Worked for 2m 14s · 9 steps"). */
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { tlOf, touch, type Row } from "./chatStore";
import { FOLD } from "./Twinkle";
import { hasWork, pastWords, workOf, type Step } from "./work";

const CLOSE_MS = 180;
const AT_END = 24;

function StepLine({ row, step }: { row: Row; step: Step }) {
  const detail = String(step.d || ""), out = String(step.out || "").trimEnd(), more = !!out || detail.length > 48 || detail.includes("\n");
  const head = <>
    <span class="wl-t">{step.t || "Step"}</span>
    {detail && <code class="wl-d">{detail.replace(/\s+/g, " ")}</code>}
    {step.bad && <span class="wl-bad">Failed</span>}
  </>;
  if (!more) return <div class="wl-step">{head}</div>;
  return <>
    <button type="button" class="wl-step" aria-expanded={step.open ? "true" : "false"} title={step.open ? "Show less" : "Show all of it"} onClick={() => { step.open = !step.open; touch(row); }}>{head}</button>
    {step.open && <pre class="wl-more">{[detail, out].filter(Boolean).join("\n\n")}</pre>}
  </>;
}

export function WorkLog({ row, live, id }: { row: Row; live: boolean; id: string }) {
  const open = !!row.logOpen, [drawn, setDrawn] = useState(open), [wide, setWide] = useState(open);
  const box = useRef<HTMLDivElement>(null), atEnd = useRef(true);
  useLayoutEffect(() => {
    if (open) { setDrawn(true); const f = requestAnimationFrame(() => setWide(true)); return () => cancelAnimationFrame(f); }
    setWide(false);
    const t = setTimeout(() => setDrawn(false), CLOSE_MS);
    return () => clearTimeout(t);
  }, [open]);
  useEffect(() => { if (open) atEnd.current = true; }, [open]);
  // While the turn runs the newest entry stays in view, unless the reader scrolled up in the log.
  useLayoutEffect(() => { const b = box.current; if (b && live && atEnd.current) b.scrollTop = b.scrollHeight; });
  if (!drawn && !open) return null;
  return (
    <div class={"wl" + (wide && open ? " open" : "") + (live ? " live" : "")} id={id}><div class="wl-clip">
      <div class="wl-in" ref={box} role="region" aria-label="What this turn did" tabIndex={live ? 0 : undefined}
        onScroll={(e) => { const b = e.currentTarget as HTMLElement; atEnd.current = b.scrollHeight - b.scrollTop - b.clientHeight < AT_END; }}>
        {workOf(row.parts).map((x) => x.k === "thought" ? <p key={x.key} class="wl-think">{x.text}</p> : <StepLine key={x.key} row={row} step={x.step} />)}
      </div>
    </div></div>
  );
}

/** What a finished turn keeps above its answer. `fresh`: it finished on screen, so the line comes in as the live one leaves. */
export function PastWork({ row, fresh }: { row: Row; fresh: boolean }) {
  const words = pastWords(row.parts, row.took || 0), id = "past-" + row.id;
  if (!words) return null;
  const toggle = () => {
    // The log opens downwards from the line that was pressed; following the end of the chat would push that line away.
    const tl = tlOf(row.p);
    if (!row.logOpen && tl.follow) { tl.follow = false; tl.anchor = null; }
    row.logOpen = !row.logOpen;
    touch(row);
  };
  const work = hasWork(row.parts);
  return <>
    <div class={"now-line past" + (fresh ? "" : " still")}>
      {work ? <button type="button" class="now-in" aria-expanded={row.logOpen ? "true" : "false"} aria-controls={row.logOpen ? id : undefined} onClick={toggle}>{words}{FOLD}</button>
        : <span class="now-in">{words}</span>}
    </div>
    {work && <WorkLog row={row} live={false} id={id} />}
  </>;
}
