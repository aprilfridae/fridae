import { host } from "../host";
import { memo } from "../ui/memo";
import { foldSide } from "./ease";
import { setXpOpen, xpOld } from "./fold";
import type { ExpertRow, FewRow, MoreRow, SecRow, ThreadCardRow } from "./model";
import { redraw } from "./fold";
import { setSecOpen, settledAll } from "./org";
import { openSnooze, settlePress } from "./quick";
import { AiLogo, AI_NAME } from "../ui/AiLogo";
import { ProjectBadgeMark } from "../ui/projectIcon";
import { Stars } from "../chat/Twinkle";

const WorkAtom = () => <span class="s-ind" aria-hidden="true"><Stars variant="mini" size={16} /></span>;
const CHEVRON = <svg width="9" height="9" viewBox="0 0 9 9" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M3 1.5l3 3-3 3" /></svg>;
/* a chat on a branch of its own (its worktree): solid dots, like the other row marks */
const BRANCH = <svg aria-hidden="true" width="11" height="11" viewBox="0 0 16 16"><path d="M4.5 5.2v5.6M11.5 6.8c0 2.7-2.3 3.6-5.6 4.5" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" /><g fill="currentColor"><circle cx="4.5" cy="3.6" r="2.2" /><circle cx="4.5" cy="12.4" r="2.2" /><circle cx="11.5" cy="5" r="2.2" /></g></svg>;
const CLOCK = <svg aria-hidden="true" width="15" height="15" viewBox="0 0 16 16" fill="currentColor" fill-rule="evenodd"><path d="M8 1.5a6.5 6.5 0 1 0 0 13 6.5 6.5 0 0 0 0-13Zm-.75 2.9h1.5v3.3l2.35 1.4-.77 1.28L7.25 8.5Z" /></svg>;
const CHECK = <svg aria-hidden="true" width="15" height="15" viewBox="0 0 16 16" fill="currentColor" fill-rule="evenodd"><path d="M8 1.5a6.5 6.5 0 1 0 0 13 6.5 6.5 0 0 0 0-13Zm3.55 4.9-4.1 4.5a.75.75 0 0 1-1.08.03L4.45 9.05l1.05-1.07 1.35 1.33 3.58-3.92Z" /></svg>;
const LaptopIcon = <svg class="t3-host-ico" aria-hidden="true" width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><rect x="2.5" y="3" width="11" height="7.5" rx="1.2" /><path d="M1.2 12.8h13.6" /></svg>;

export const ExpertRowView = memo(function ExpertRowView(x: Omit<ExpertRow, "t" | "key">) {
  return (
    <div class={"s-x" + (x.of ? "" : " lone")}>
      <button
        class={"s-row sx" + x.cls} data-k={"x:" + x.id} data-of={x.of ? "c:" + x.of : undefined}
        title={x.tip} aria-current={x.on ? "true" : undefined} tabIndex={x.tab ? -1 : undefined}
        onClick={() => host.openChatById(x.id)}
      >
        <span class="s-t"><b><em>{x.who}</em>{" "}<span>{x.job}</span></b><small>{x.small}</small></span>
        <span class="s-turn" key={x.turnTip ? "turn" : "none"} title={x.turnTip || undefined}>Studio</span>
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
        aria-controls={"old-" + id} aria-expanded={open ? "true" : "false"} title={tip}
        onClick={() => foldSide("o:" + id, xpOld.has(id), () => { if (!xpOld.delete(id)) xpOld.add(id); })}
      >
        {CHEVRON}<span>{text}</span>
      </button>
    </div>
  );
});

/** A section's heading (Pinned, Active…) or a group's: the sidebar's own "N earlier" row, with a count. */
export const SecRowView = memo(function SecRowView({ id, label, n, open, grp, first, tip }: Omit<SecRow, "t" | "key">) {
  const key = grp ? id : "s:" + id, dom = grp ? "grp-" + id.slice(2) : "sec-" + id;
  return (
    <button
      type="button" class={"s-more s-sec-h" + (grp ? " grp" : "") + (first ? " first" : "")} data-k={"h:" + id}
      aria-controls={dom} aria-expanded={open ? "true" : "false"} title={tip}
      onClick={() => foldSide(key, open, () => setSecOpen(id, !open))}
    >
      {CHEVRON}<span class="s-sec-l">{label}</span><span class="s-sec-n">{n}</span>
    </button>
  );
});

export const FewRowView = memo(function FewRowView({ n }: Omit<FewRow, "t" | "key">) {
  return (
    <button type="button" class="s-more s-few" data-k="few" title="Show every settled chat" onClick={() => { settledAll.on = true; redraw.poke(); }}>
      <span>{n} earlier</span>
    </button>
  );
});

const act = (ev: Event, run: (el: HTMLElement) => void) => { ev.stopPropagation(); ev.preventDefault(); run(ev.currentTarget as HTMLElement); };
const actKey = (run: (el: HTMLElement) => void) => (ev: KeyboardEvent) => { if (ev.key === "Enter" || ev.key === " ") act(ev, run); };

export const ThreadCardRowView = memo(function ThreadCardRowView({
  id, name, projectName, badge, hostName, age, on, live, saved, count, open, active, tip, ai, asking, unread, wake, sec, act: canAct, snooze, branch,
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
        class={"s-row t3-card" + (on ? " on" : "") + (saved ? " saved" : "") + (unread ? " is-unread" : "") + (sec === "settled" || sec === "snoozed" ? " quiet" : "") + (canAct ? " can-act" : "")}
        data-k={"c:" + id} title={tip} aria-current={on ? "page" : undefined}
        onClick={() => (saved ? void host.openSaved(id, "chat") : host.openChat(id))}
      >
        <div class="t3-top">
          <span class="t3-title">{name}</span>
          <span class="t3-meta">
            {asking ? <span class="t3-needs">Needs you</span> : live ? <WorkAtom /> : null}
            {unread && !asking && <span class="s-ind"><span class="s-ask" role="img" aria-label="Unread: it finished while you were elsewhere" /></span>}
            {wake ? <span class="t3-wake">{CLOCK}<span>{wake}</span></span> : age && !asking && <span class="t3-age">{age}</span>}
          </span>
        </div>
        {/* over the top-right corner, not in the title's line: showing them on hover never re-wraps the title */}
        {canAct && (
          <span class="t3-acts">
            {snooze && <span
              class="t3-act" role="button" tabIndex={-1} aria-haspopup="menu" title={wake ? "Snoozed until " + wake : "Snooze: hide it until later"} aria-label={`Snooze ${name}`}
              onClick={(ev) => act(ev, (el) => openSnooze(id, el))} onKeyDown={actKey((el) => openSnooze(id, el))}
            >{CLOCK}</span>}
            <span
              class="t3-act" role="button" tabIndex={-1} title={live ? "Stop and settle. Drag down to settle several." : "Settle. Drag down to settle several."} aria-label={`Settle ${name}`}
              onPointerDown={(ev) => settlePress(ev, id)} onClick={(ev) => { ev.stopPropagation(); ev.preventDefault(); }}
              onKeyDown={actKey(() => settlePress(null, id))}
            >{CHECK}</span>
          </span>
        )}
        <div class="t3-bot">
          <span class="t3-context">
            <span class="t3-proj">
              <ProjectBadgeMark badge={badge} />
              <span class="t3-proj-name">{projectName}</span>
              {branch && <span class="t3-branch" role="img" aria-label={"On its own branch, " + branch} title={branch}>{BRANCH}</span>}
            </span>
            <span class="t3-host" title={hostName}>{LaptopIcon}<span>{hostName}</span></span>
          </span>
          <span class="t3-bot-r">
            {count > 0 && (
              <span
                class="t3-xp-btn" role="button" tabIndex={0}
                aria-controls={"kids-" + id} aria-expanded={open ? "true" : "false"}
                aria-label={`${open ? "Hide" : "Show"} the ${many} of ${name}`}
                title={`${open ? "Hide" : "Show"} ${many}`}
                onClick={toggleExperts}
                onKeyDown={(ev) => { if (ev.key === "Enter" || ev.key === " ") { ev.preventDefault(); toggleExperts(ev); } }}
              >
                {CHEVRON}<span>{count}</span>
              </span>
            )}
            <span class="t3-ai" title={AI_NAME[ai] || ai}><AiLogo ai={ai} size={14} /></span>
          </span>
        </div>
      </button>
    </div>
  );
});
