import { host } from "../host";
import { memo } from "../ui/memo";
import { foldSide } from "./ease";
import { setXpOpen, xpOld } from "./fold";
import type { ExpertRow, MoreRow, ThreadCardRow } from "./model";
import { AiLogo, AI_NAME } from "../ui/AiLogo";
import { ProjectBadgeMark } from "../ui/projectIcon";
import { Stars } from "../chat/Twinkle";

const WorkAtom = () => <span class="s-ind" aria-hidden="true"><Stars variant="mini" size={16} /></span>;
const CHEVRON = <svg width="9" height="9" viewBox="0 0 9 9" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M3 1.5l3 3-3 3" /></svg>;
const PIN = <svg aria-hidden="true" width="11" height="11" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round"><path d="M7.6 1.5l2.9 2.9-1.6.6-1.9 1.9.2 2.2-1 1-2.1-2.1-2.4 2.4M3 6.9 1.9 5.9l1-1 2.2.2 1.9-1.9z" /></svg>;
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

export const ThreadCardRowView = memo(function ThreadCardRowView({
  id, name, projectName, badge, hostName, age, on, live, saved, count, open, active, tip, ai, pinned, asking,
}: Omit<ThreadCardRow, "t" | "key" | "projectPath" | "updated">) {
  const many = count === 1 ? "expert" : count + " experts";
  const toggleExperts = (ev: Event) => {
    ev.stopPropagation();
    foldSide("k:" + id, open, () => setXpOpen(id, !open, active));
  };
  return (
    <div class="s-chat t3-card-wrap">
      <button
        type="button"
        class={"s-row t3-card" + (on ? " on" : "") + (saved ? " saved" : "")}
        data-k={"c:" + id} title={tip} aria-current={on ? "page" : undefined}
        onClick={() => (saved ? void host.openSaved(id, "chat") : host.openChat(id))}
      >
        <div class="t3-top">
          <span class="t3-title">{name}</span>
          <span class="t3-meta">
            {pinned && <span class="s-pin" title="Pinned to the top">{PIN}</span>}
            {asking ? <span class="s-ind"><span class="s-ask" role="img" aria-label="A question waits for your answer" /></span> : live ? <WorkAtom /> : null}
            {age && <span class="t3-age">{age}</span>}
          </span>
        </div>
        <div class="t3-bot">
          <span class="t3-context">
            <span class="t3-proj">
              <ProjectBadgeMark badge={badge} />
              <span class="t3-proj-name">{projectName}</span>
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
