import { host } from "../host";
import { useEffect, useState } from "preact/hooks";
import { memo } from "../ui/memo";
import { foldSide } from "./ease";
import { setXpOpen, xpOld } from "./fold";
import type { DueRow, ExpertRow, FewRow, MoreRow, SecRow, ThreadCardRow } from "./model";
import { redraw } from "./fold";
import { setSecOpen, settledAll } from "./org";
import { settlePress } from "./quick";
import { AiLogo, AI_NAME } from "../ui/AiLogo";
import { ProjectBadgeMark } from "../ui/projectIcon";
import { Stars, useTook } from "../chat/Twinkle";
import { stroke } from "../ui/icons";
import { BadgeFace } from "../manager/ProjectBotFace";
import { until, wayTo } from "../manager/model";
import { useMainColor } from "../ui/mainColor";
import type { ProjectBadge } from "./badge";
import { newBot } from "../manager/NewBot";
import { botProject } from "./ProjectBar";
import { spell } from "../util";

const WorkAtom = () => <span class="s-ind" aria-hidden="true"><Stars variant="mini" size={16} /></span>;
/* How long a chat has been working. It counts by itself, so the rest of the row is not drawn again each second. */
const WorkTime = ({ since }: { since: number }) => <span class="t3-age" title="How long it has been working">{useTook(true, since, spell)}</span>;
const PLUS = stroke(13, 12, 1.5, "M6 2.2v7.6M2.2 6h7.6");
const CHEVRON = stroke(9, 9, 1.5, "M3 1.5l3 3-3 3");
/* a chat on a branch of its own (its worktree): solid dots, like the other row marks */
const BRANCH = <svg aria-hidden="true" width="11" height="11" viewBox="0 0 16 16"><path d="M4.5 5.2v5.6M11.5 6.8c0 2.7-2.3 3.6-5.6 4.5" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" /><g fill="currentColor"><circle cx="4.5" cy="3.6" r="2.2" /><circle cx="4.5" cy="12.4" r="2.2" /><circle cx="11.5" cy="5" r="2.2" /></g></svg>;
const CLOCK = <svg aria-hidden="true" width="15" height="15" viewBox="0 0 16 16" fill="currentColor" fill-rule="evenodd"><path d="M8 1.5a6.5 6.5 0 1 0 0 13 6.5 6.5 0 0 0 0-13Zm-.75 2.9h1.5v3.3l2.35 1.4-.77 1.28L7.25 8.5Z" /></svg>;
const CHECK = <svg aria-hidden="true" width="15" height="15" viewBox="0 0 16 16" fill="currentColor" fill-rule="evenodd"><path d="M8 1.5a6.5 6.5 0 1 0 0 13 6.5 6.5 0 0 0 0-13Zm3.55 4.9-4.1 4.5a.75.75 0 0 1-1.08.03L4.45 9.05l1.05-1.07 1.35 1.33 3.58-3.92Z" /></svg>;
const LaptopIcon = stroke(13, 16, 1.35, <><rect x="2.5" y="3" width="11" height="7.5" rx="1.2" /><path d="M1.2 12.8h13.6" /></>, "t3-host-ico");

export const ExpertRowView = memo(function ExpertRowView(x: Omit<ExpertRow, "t" | "key">) {
  return (
    <div class={"s-x" + (x.of ? "" : " lone")}>
      <button
        class={"s-row sx" + x.cls} data-k={"x:" + x.id} data-of={x.of ? "c:" + x.of : undefined}
        title={x.tip} aria-current={x.on ? "true" : undefined} tabIndex={x.tab ? -1 : undefined}
        onClick={() => host.openChatById(x.id)}
      >
        <span class="s-t"><b><em>{x.who}</em>{" "}<span>{x.job}</span></b><small>{x.small}</small></span>
        <span class="s-ind">{x.dot === " live" ? <Stars variant="mini" size={16} /> : <span class={"dot" + x.dot} />}</span>
        <span class="s-ai" title={AI_NAME[x.ai] || x.ai}><AiLogo ai={x.ai} size={12} /></span>
      </button>
    </div>
  );
});

export const MoreRowView = memo(function MoreRowView({ id, text, open, tip }: Omit<MoreRow, "t" | "key">) {
  return (
    <div class="s-x">
      <button
        class="s-more" data-k={"m:" + id} data-of={"c:" + id}
        aria-controls={"old-" + id} aria-expanded={open} title={tip}
        onClick={() => foldSide("o:" + id, xpOld.has(id), () => { if (!xpOld.delete(id)) xpOld.add(id); })}
      >
        {CHEVRON}<span>{text}</span>
      </button>
    </div>
  );
});

/** A section's heading (Pinned, Active…) or a group's: the sidebar's own "N earlier" row, with a count. */
export const SecRowView = memo(function SecRowView({ id, label, n, open, grp, first, tip, plus }: Omit<SecRow, "t" | "key">) {
  const key = grp ? id : "s:" + id, dom = grp ? "grp-" + id.slice(2) : "sec-" + id;
  const head = (
    <button
      type="button" class={"s-more s-sec-h" + (grp ? " grp" : "") + (first ? " first" : "")} data-k={"h:" + id}
      aria-controls={dom} aria-expanded={open} title={tip}
      onClick={() => foldSide(key, open, () => setSecOpen(id, !open))}
    >
      {CHEVRON}<span class="s-sec-l">{label}</span><span class="s-sec-n">{n}</span>
    </button>
  );
  if (!plus) return head;
  return <div class="s-bots-h">{head}<button type="button" class="s-plus" data-k="plus" title={(n ? "Make another " : "Make a ") + plus} aria-label={(n ? "Make another " : "Make a ") + plus} onClick={() => { const p = botProject(); if (p) newBot(p); else host.sayTop(`Open a project first: a ${plus} belongs to one.`); }}>{PLUS}</button></div>;
});

export const FewRowView = memo(function FewRowView({ n }: Omit<FewRow, "t" | "key">) {
  return (
    <button type="button" class="s-more s-few" data-k="few" title="Show every settled chat" onClick={() => { settledAll.on = true; redraw.poke(); }}>
      <span>{n} earlier</span>
    </button>
  );
});

/** The time in seconds, looked at twice a minute. */
function useNow(): number {
  const [now, set] = useState(() => Date.now() / 1000);
  useEffect(() => { const t = setInterval(() => set(Date.now() / 1000), 30_000); return () => clearInterval(t); }, []);
  return now;
}
const NextUp = ({ name, at }: { name: string; at: number }) => { const now = useNow(); return <>{at > now ? `${name} in ${until(at, now)}` : `${name} now`}</>; };
/** Around a Bot's face: it fills up until the Bot does its next thing. */
function Ring({ badge, from, at }: { badge: ProjectBadge; from: number; at: number }) {
  const way = wayTo(from, at, useNow()), round = 2 * Math.PI * 18.5;
  return <svg class="bot-ring" width="40" height="40" viewBox="0 0 40 40" aria-hidden="true"><circle cx="20" cy="20" r="18.5" stroke={useMainColor(badge)} stroke-dasharray={`${(way * round).toFixed(1)} ${round.toFixed(1)}`} transform="rotate(-90 20 20)" /></svg>;
}
const TICK = stroke(12, 12, 1.5, "M2.6 6.4l2.3 2.3 4.6-5");
export const DueRowView = memo(function DueRowView({ name, time, state, first, tip }: Omit<DueRow, "t" | "key">) {
  return <div class={"s-due" + (first ? " first" : "") + (state === "off" ? " off" : "") + (state === "failed" ? " bad" : "")} title={tip}>
    <span class="s-due-m" role={state === "next" || state === "off" ? undefined : "img"} aria-label={state === "ran" ? "Ran" : state === "failed" ? "Did not work" : state === "running" ? "Running" : undefined}>{state === "ran" ? TICK : state === "running" ? <WorkAtom /> : state === "failed" ? "!" : null}</span>
    <span class="s-due-n">{name}</span><span class="s-due-t">{time}</span>
  </div>;
});

export const ThreadCardRowView = memo(function ThreadCardRowView({
  id, name, projectName, badge, hostName, age, on, live, saved, count, open, active, tip, ai, asking, unread, draft, wake, sec, act: canAct, branch, since, doing, jobs, bot, finished, nextUp, nextAt, nextFrom,
}: Omit<ThreadCardRow, "t" | "key" | "projectPath" | "updated" | "pinned">) {
  const many = count === 1 ? "expert" : count + " experts";
  const toggleExperts = (ev: Event) => {
    ev.stopPropagation();
    foldSide("k:" + id, open, () => setXpOpen(id, !open, active));
  };
  return (
    <div class="s-chat t3-card-wrap">
      <button
        type="button"
        class={"s-row t3-card" + (on ? " on" : "") + (saved ? " saved" : "") + (unread ? " is-unread" : "") + (sec === "settled" || sec === "snoozed" ? " quiet" : "") + (canAct ? " can-act" : "") + (bot ? " bot" : "")}
        data-k={"c:" + id} title={tip} aria-current={on ? "page" : undefined}
        onClick={() => (saved ? void host.openSaved(id, "chat") : host.openChat(id))}
      >
        {bot && <BadgeFace badge={badge} size={32} mood={bot} done={finished} />}
        {bot && !!nextAt && <Ring badge={badge} from={nextFrom || 0} at={nextAt} />}
        <div class="t3-top">
          <span class="t3-title">{name}</span>
          <span class="t3-meta">
            {asking ? <span class="t3-needs">Needs you</span> : live ? <WorkAtom /> : null}
            {unread && !asking && <span class="s-ind"><span class="s-ask" role="img" aria-label="Unread: it finished while you were elsewhere" /></span>}
            {draft && <span class="t3-draft">Draft</span>}
            {wake ? <span class="t3-wake">{CLOCK}<span>{wake}</span></span> : since > 0 ? <WorkTime since={since} /> : age && !asking && !draft && <span class="t3-age">{age}</span>}
          </span>
        </div>
        {canAct && (
          <span
            class="t3-act" role="button" tabIndex={-1} title={live ? "Stop and settle. Drag down to settle several." : "Settle. Drag down to settle several."} aria-label={`Settle ${name}`}
            onPointerDown={(ev) => settlePress(ev, id)} onClick={(ev) => { ev.stopPropagation(); ev.preventDefault(); }}
            onKeyDown={(ev) => {
              if (ev.key !== "Enter" && ev.key !== " ") return;
              ev.stopPropagation(); ev.preventDefault(); settlePress(null, id);
            }}
          >{CHECK}</span>
        )}
        <div class="t3-bot">
          <span class="t3-context">
            <span class="t3-proj">
              {!bot && <ProjectBadgeMark badge={badge} />}
              <span class={"t3-proj-name" + (doing || jobs || nextUp ? " t3-doing" : "")}>{jobs || doing || (nextUp && nextAt ? <NextUp name={nextUp} at={nextAt} /> : projectName)}</span>
              {branch && <span class="t3-branch" role="img" aria-label={"On its own branch, " + branch} title={branch}>{BRANCH}</span>}
            </span>
            {!doing && !jobs && !nextUp && <span class="t3-host" title={hostName}>{LaptopIcon}<span>{hostName}</span></span>}
          </span>
          <span class="t3-bot-r">
            {count > 0 && (
              <span
                class="t3-xp-btn" role="button" tabIndex={0}
                aria-controls={"kids-" + id} aria-expanded={open}
                aria-label={`${open ? "Hide" : "Show"} the ${many} of ${name}`}
                title={`${open ? "Hide" : "Show"} ${many}`}
                onClick={toggleExperts}
                onKeyDown={(ev) => { if (ev.key === "Enter" || ev.key === " ") { ev.preventDefault(); toggleExperts(ev); } }}
              >
                {CHEVRON}<span>{count}</span>
              </span>
            )}
            {ai && !bot && <span class="t3-ai" title={AI_NAME[ai] || ai}><AiLogo ai={ai} size={14} /></span>}
          </span>
        </div>
      </button>
    </div>
  );
});
