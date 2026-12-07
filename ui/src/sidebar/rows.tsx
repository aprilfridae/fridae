/* The sidebar's rows. Each is drawn again only when what it shows has changed (memo): a step taken by one chat
   touches that chat's row and nothing else, and a press that is down while a step arrives still lands. */
import { host } from "../host";
import { memo } from "../ui/memo";
import { foldProj, foldSide } from "./ease";
import { setBoxShut, setXpOpen, toggleEarlier, xpOld, xpOpen } from "./fold";
import { openMenu } from "./ProjectMenu";
import type { EarlierToggleRow, ExpertRow, MoreRow, PastChatRow, SecRow, ThreadCardRow } from "./model";
import { AiLogo, AI_NAME } from "../ui/AiLogo";
import { ago } from "../util";
import { bare } from "../remote/route";
import { ProjectIcon } from "../ui/projectIcon";
import { Stars } from "../chat/Twinkle";

const WorkAtom = () => <span class="s-ind" aria-hidden="true"><Stars variant="mini" size={16} /></span>;

const CHEVRON = <svg width="9" height="9" viewBox="0 0 9 9" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M3 1.5l3 3-3 3" /></svg>;
/* The project rows are laid out after T3 Code's project folders (MIT; see THIRD_PARTY.md): a plain header row (icon,
   name, and an arrow that turns when it folds) with its chats under it, each lined up with the project's name */
const FOLD = <svg aria-hidden="true" width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"><path d="M3 4.5l3 3 3-3" /></svg>;
const LOOSE = <svg aria-hidden="true" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linejoin="round"><path d="M2.5 4A1.5 1.5 0 0 1 4 2.5h8A1.5 1.5 0 0 1 13.5 4v5.5A1.5 1.5 0 0 1 12 11H6.5l-3 2.5V11h0A1 1 0 0 1 2.5 10z" /></svg>;
const things = (n: number, one: string, many: string) => n + (n === 1 ? one : many);

/* a new chat in this project: the empty page and the message box (nothing is made until the first message) */
const NewChat = ({ path, name }: { path: string; name: string }) => (
  <span class="p-new" role="button" tabIndex={0} aria-label={"New chat in " + name} title="New chat" onKeyDown={(ev) => { if (ev.key === "Enter" || ev.key === " ") { ev.preventDefault(); ev.stopPropagation(); host.newChat(path); } }} onClick={(ev) => { ev.stopPropagation(); host.newChat(path); }}>
    <svg aria-hidden="true" width="13" height="13" viewBox="0 0 14 14" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round"><path d="M7 2H3.5A1.5 1.5 0 0 0 2 3.5v7A1.5 1.5 0 0 0 3.5 12h7a1.5 1.5 0 0 0 1.5-1.5V7" /><path d="M10.6 1.6a1.1 1.1 0 0 1 1.6 1.6L7.4 8 5.5 8.5 6 6.6z" /></svg>
  </span>
);
/* the computer a project or chat of another of the user's computers is on, after its name */
const Where = ({ where }: { where: string }) => where ? <small class="p-where">{where}</small> : null;
/* A box's heading (Games, Programs, Websites): it folds the box away and opens it again, and says how many projects
   are in it while it is folded; dragged (or Alt+↑/↓), it moves the whole box among the others (drag.ts) */
export const CatRow = memo(function CatRow({ box, label, shut, n }: { box: string; label: string; shut: boolean; n: number }) {
  return (
    <button class={"p-cat" + (shut ? " shut" : "")} data-k={"cat:" + box} data-cat={box} aria-expanded={shut ? "false" : "true"} title={(shut ? "Show the " : "Fold away the ") + label.toLowerCase()} onClick={() => setBoxShut(box, !shut)}>
      <span>{label}</span>{shut && <small>{n}</small>}<span class="p-fold">{FOLD}</span>
    </button>
  );
});

/* A project's row. Pressed while another is in front, it comes to the front with its chats open; pressed while in
   front, its chats fold away or open again (with an expert in front, it goes back to the project's own chat). Its
   arrow folds or opens them without bringing it to the front; from the keyboard → and ← do (List.tsx). Several
   projects may be open at once (T3 Code's project folders). */
type ProjProps = { path: string; name: string; game: boolean; cls: string; n: number; strong: boolean; working: boolean; menu: boolean; ais: string; where: string; open: boolean; fold: string; front: boolean; xp: boolean };
export const ProjectRow = memo(function ProjectRow({ path, name, game, cls, n, strong, working, menu, ais, where, open, fold, front, xp }: ProjProps) {
  const waiting = (ev: Event) => { ev.stopPropagation(); host.openWaiting(path); };
  const press = () => {
    if (front && !xp) { foldProj(fold, !open); return; }
    if (!open) foldProj(fold, true);
    host.showProject(path);
  };
  return (
    <button class={"proj" + cls + (open ? " open" : "")} title={where ? bare(path) + " on " + where : path} data-k={"p:" + path} data-fold={fold} aria-expanded={open ? "true" : "false"} onClick={press}>
      <span class="p-ico"><ProjectIcon game={game} /></span>
      <span class="p-name"><b>{name}</b><Where where={where} /></span>
      <span class="state" key={!n && working ? "busy" : "idle"} title={!n && working ? "Agents are working on it" : undefined}>
        <NewChat path={path} name={name} />
        {/* the project's menu (Rename, Open folder, Delete): this button, a right-click, or Shift+F10 on the row */}
        <span class="p-more" role="button" tabIndex={0} onKeyDown={(ev) => { if (ev.key === "Enter" || ev.key === " ") { ev.preventDefault(); ev.stopPropagation(); openMenu(path, ev.currentTarget as Element); } }} aria-label={"Menu for " + name} aria-haspopup="menu" aria-expanded={menu ? "true" : "false"} title="Rename, open folder, delete" onClick={(ev) => { ev.stopPropagation(); openMenu(path, ev.currentTarget as Element); }}>
          <svg aria-hidden="true" width="12" height="12" viewBox="0 0 12 12" fill="currentColor"><circle cx="2" cy="6" r="1.1" /><circle cx="6" cy="6" r="1.1" /><circle cx="10" cy="6" r="1.1" /></svg>
        </span>
        {n > 0 ? <span class="need" role="button" tabIndex={0} title={things(n, " thing waits", " things wait") + " for you" + (strong ? ", and the run is stopped until you answer" : "") + ". Press to see them at the end of the project's chat."}
          onClick={waiting} onKeyDown={(ev) => { if (ev.key === "Enter" || ev.key === " ") { ev.preventDefault(); waiting(ev); } }}>{n}</span>
          : working ? <WorkAtom /> : null}
      </span>
      <span class="p-fold" aria-hidden="true" title={open ? "Fold away its chats" : "Show its chats"}
        onClick={(ev) => { ev.stopPropagation(); foldProj(fold, !open); }}>{FOLD}</span>
    </button>
  );
});

/* a pinned chat's small pin, after its name (Pin to top in its right-click menu) */
const PIN = <svg aria-hidden="true" width="11" height="11" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round"><path d="M7.6 1.5l2.9 2.9-1.6.6-1.9 1.9.2 2.2-1 1-2.1-2.1-2.4 2.4M3 6.9 1.9 5.9l1-1 2.2.2 1.9-1.9z" /></svg>;
type ChatProps = { id: string; name: string; on: boolean; live: boolean; count: number; open: boolean; active: boolean; tip: string; ai: string; where: string; pinned: boolean; asking: boolean };
export const ChatRow = memo(function ChatRow({ id, name, on, live, count, open, active, tip, ai, where, pinned, asking }: ChatProps) {
  const many = count === 1 ? "expert" : count + " experts";
  return (
    <div class="s-chat">
      {count > 0 && <button class="s-tw" data-k={"t:" + id} aria-controls={"kids-" + id} aria-expanded={open ? "true" : "false"} aria-label={(open ? "Hide the " : "Show the ") + many + " of " + name} title={(open ? "Hide" : "Show") + " the experts this chat started"}
        onClick={() => foldSide("k:" + id, open, () => setXpOpen(id, !open, active))}>{CHEVRON}</button>}
      <button class={"s-row" + (on ? " on" : "")} data-k={"c:" + id} title={tip} aria-current={on ? "true" : undefined} onClick={() => host.openChat(id)}>
        <b>{name}</b>{pinned && <span class="s-pin" title="Pinned to the top of the project's chats">{PIN}</span>}{where && <span class="s-where">{where}</span>}{asking ? <span class="s-ind"><span class="s-ask" role="img" aria-label="A question waits for your answer" /></span> : live ? <WorkAtom /> : null}<span class="s-ai" title={AI_NAME[ai] || ai}><AiLogo ai={ai} size={12} /></span>
      </button>
    </div>
  );
});

/* One expert's row. The row is a button in a plain block (.s-x), and the block draws its piece of the guide line: a
   line drawn from inside a button does not land where it is put. */
export const ExpertRowView = memo(function ExpertRowView(x: Omit<ExpertRow, "t" | "key">) {
  return (
    <div class={"s-x" + (x.of ? "" : " lone")}>
      <button class={"s-row sx" + x.cls} data-k={"x:" + x.id} data-of={x.of ? "c:" + x.of : undefined} title={x.tip} aria-current={x.on ? "true" : undefined} tabIndex={x.tab ? -1 : undefined} onClick={() => host.openChatById(x.id)}>
        <span class="s-t"><b><em>{x.who}</em>{" "}<span>{x.job}</span></b><small>{x.small}</small></span><span class="s-turn" key={x.turnTip ? "turn" : "none"} title={x.turnTip || undefined}>Studio</span><span class="s-ind">{x.dot === " live" ? <Stars variant="mini" size={16} /> : <span class={"dot" + x.dot}></span>}</span><span class="s-ai" title={AI_NAME[x.ai] || x.ai}><AiLogo ai={x.ai} size={12} /></span>
      </button>
    </div>
  );
});

/* a chat's earlier experts, behind one line */
export const MoreRowView = memo(function MoreRowView({ id, text, open, tip }: Omit<MoreRow, "t" | "key">) {
  return (
    <div class="s-x">
      <button class="s-more" data-k={"m:" + id} data-of={"c:" + id} aria-controls={"old-" + id} aria-expanded={open ? "true" : "false"} title={tip}
        onClick={() => foldSide("o:" + id, xpOld.has(id), () => { if (!xpOld.delete(id)) xpOld.add(id); })}>{CHEVRON}<span>{text}</span></button>
    </div>
  );
});

export const SecHeaderRow = memo(function SecHeaderRow({ label, action, tip, divider, active }: Omit<SecRow, "t" | "key">) {
  const onAdd = () => {
    if (action === "new-loose") host.newChat("");
    else host.showNewProject();
  };
  return (
    <div
      class={"s-sec" + (divider ? " div" : "") + (active ? " on" : "")}
      data-drop-loose={action === "new-loose" ? "1" : undefined}
    >
      <span class="s-sec-label">{label}</span>
      <button type="button" class="s-sec-btn" title={tip} aria-label={tip} onClick={onAdd}>
        <svg aria-hidden="true" width="11" height="11" viewBox="0 0 11 11" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"><path d="M5.5 1.5v8M1.5 5.5h8" /></svg>
      </button>
    </div>
  );
});

export const EarlierToggleRowView = memo(function EarlierToggleRowView({ scope, count, open }: Omit<EarlierToggleRow, "t" | "key">) {
  return (
    <button
      type="button"
      class="s-earlier-btn"
      data-k={"et:" + scope}
      aria-expanded={open ? "true" : "false"}
      title={(open ? "Hide" : "Show") + " " + count + " earlier closed " + (count === 1 ? "chat" : "chats")}
      onClick={() => toggleEarlier(scope)}
    >
      {CHEVRON}
      <span>Earlier · {count}</span>
    </button>
  );
});

const LaptopIcon = <svg class="t3-host-ico" aria-hidden="true" width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><rect x="2.5" y="3" width="11" height="7.5" rx="1.2" /><path d="M1.2 12.8h13.6" /></svg>;

export const ThreadCardRowView = memo(function ThreadCardRowView({
  id, name, projectName, badge, hostName, age, on, live, saved, count, open, active, tip, ai, pinned, asking,
}: Omit<ThreadCardRow, "t" | "key" | "projectPath" | "updated">) {
  const many = count === 1 ? "expert" : count + " experts";
  const openThread = () => {
    if (saved) void host.openSaved(id, "chat");
    else host.openChat(id);
  };
  return (
    <div class="s-chat t3-card-wrap">
      <button
        type="button"
        class={"s-row t3-card" + (on ? " on" : "") + (saved ? " saved" : "")}
        data-k={"c:" + id}
        title={tip}
        aria-current={on ? "page" : undefined}
        onClick={openThread}
      >
        <div class="t3-top">
          <span class="t3-proj">
            <span class="t3-badge" style={{ background: badge.bg }}>{badge.initials}</span>
            <span class="t3-proj-name">{projectName}</span>
          </span>
          <span class="t3-meta">
            {pinned && <span class="s-pin" title="Pinned to the top">{PIN}</span>}
            {asking ? (
              <span class="s-ind"><span class="s-ask" role="img" aria-label="A question waits for your answer" /></span>
            ) : live ? (
              <WorkAtom />
            ) : null}
            {age && <span class="t3-age">{age}</span>}
          </span>
        </div>
        <div class="t3-title">{name}</div>
        <div class="t3-bot">
          <span class="t3-host">
            {LaptopIcon}
            <span>{hostName}</span>
          </span>
          <span class="t3-bot-r">
            {count > 0 && (
              <span
                class="t3-xp-btn"
                role="button"
                tabIndex={0}
                aria-controls={"kids-" + id}
                aria-expanded={open ? "true" : "false"}
                aria-label={(open ? "Hide the " : "Show the ") + many + " of " + name}
                title={(open ? "Hide" : "Show") + " " + many}
                onClick={(ev) => {
                  ev.stopPropagation();
                  foldSide("k:" + id, open, () => setXpOpen(id, !open, active));
                }}
                onKeyDown={(ev) => {
                  if (ev.key === "Enter" || ev.key === " ") {
                    ev.preventDefault();
                    ev.stopPropagation();
                    foldSide("k:" + id, open, () => setXpOpen(id, !open, active));
                  }
                }}
              >
                {CHEVRON}
                <span>{count}</span>
              </span>
            )}
            <span class="t3-ai" title={AI_NAME[ai] || ai}><AiLogo ai={ai} size={14} /></span>
          </span>
        </div>
      </button>
    </div>
  );
});
export const PastChatRowView = memo(function PastChatRowView({ id, name, ai, updated, where }: Omit<PastChatRow, "t" | "key">) {
  const when = updated ? ago(updated) : "";
  return (
    <button
      type="button"
      class="s-past"
      data-k={"past:" + id}
      title={[name, AI_NAME[ai] || ai, when, where ? "on " + where : ""].filter(Boolean).join(" · ")}
      onClick={() => void host.openSaved(id, "chat")}
    >
      <b>{name}</b>
      {where && <span class="s-where">{where}</span>}
      {when && <small class="s-past-age">{when}</small>}
      <span class="s-ai" title={AI_NAME[ai] || ai}><AiLogo ai={ai} size={12} /></span>
    </button>
  );
});
