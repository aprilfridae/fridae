/* An account's limits as bars: each filled to what is left, and when it starts again. `compact` is a smaller
   drawing for expanded account rows. */
import { useEffect, useState } from "preact/hooks";
import { PACE, formatResetsAt, formatResetsIn, paceOf, paceRemainingPercent, remainingPercent, type Win } from "./limits";

/* the time in seconds, read again once a minute: what is drawn from it changes no more often, so a tooltip stays put */
export function useNow(on = true) {
  const [, setMin] = useState(0);
  useEffect(() => {
    if (!on) return;
    const t = setInterval(() => {
      if (!document.hidden) setMin(Math.floor(Date.now() / 60000));
    }, 5000);
    return () => clearInterval(t);
  }, [on]);
  return Date.now() / 1000;
}

function Bar({ w, now }: { w: Win; now: number }) {
  const remaining = remainingPercent(w);
  const timeLeft = paceRemainingPercent(w, now);
  const resetsIn = formatResetsIn(w, now);
  const resetsAt = formatResetsAt(w, now);
  const said = w.label + ": " + remaining + "% left" + (timeLeft === null ? "" : ", " + timeLeft + "% of the time left") + (resetsIn ? ", " + resetsIn : "");
  const tip =
    remaining +
    "% left" +
    (timeLeft === null ? "" : " · " + timeLeft + "% of the time left") +
    "." +
    (resetsAt ? " Resets " + resetsAt + (resetsIn ? " · " + resetsIn : "") + "." : "");
  return (
    <div class={"lw-bar" + (remaining <= 20 ? " low" : "")} role="img" tabindex={0} aria-label={said} title={tip}>
      <div class="lw-clip">
        <div class="lw-track"></div>
        <div class="lw-fill" style={{ width: remaining + "%" }}></div>
      </div>
    </div>
  );
}

export function Pace({ pace, words }: { pace: string; words?: boolean }) {
  const [label, d] = PACE[pace];
  const mark = (
    <svg width="14" height="14" viewBox="0 0 15 15" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      {d.split("|").map((x) => (
        <path d={x} />
      ))}
    </svg>
  );
  if (words) {
    return (
      <span class={"lw-pace words " + pace} title={label}>
        {mark}
        <span>{label.split(":")[0]}</span>
      </span>
    );
  }
  return (
    <span class="lw-pace" role="img" aria-label={label} title={label}>
      {mark}
    </span>
  );
}

export function LimitWindows({ windows, now, compact }: { windows: Win[]; now: number; compact?: boolean }) {
  return (
    <div class={"lw" + (compact ? " compact" : "")}>
      {windows.map((w) => {
        const pace = paceOf(w, now);
        const resetsIn = formatResetsIn(w, now);
        const resetsAt = formatResetsAt(w, now);
        return [
          <span class="lw-name" key={w.id + "-n"} title={w.label}>
            <span>{w.label}</span>
            <b>{remainingPercent(w) + "% left"}</b>
          </span>,
          <Bar key={w.id + "-b"} w={w} now={now} />,
          <span class="lw-when" key={w.id + "-w"} title={resetsAt ? "Resets " + resetsAt : undefined}>
            {pace && <Pace pace={pace} />}
            <span>{resetsIn || "No reset reported"}</span>
          </span>,
        ];
      })}
    </div>
  );
}
