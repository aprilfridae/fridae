/* What a chat has around it on a phone: its bar, its details, the choices a new chat starts with, the way back to the
   end, and a suggested next message. The conversation and the message box are the app's own. */
import { useEffect, useLayoutEffect, useState } from "preact/hooks";
import { cell, store, useStore } from "../store";
import { H } from "../chat/host";
import { poke, useTick } from "../chat/chatStore";
import { C, effortOf, modelOf, modelParts, rowOf, togglePop, wayName } from "../chat/compose";
import { acceptSuggestion, suggestionOf } from "../chat/assist";
import { cannotCompact, compactNow, ctxOf, meterOf, tokens } from "../chat/compact";
import { exportChat } from "../chat/convo";
import { FindBar, findClose, findOpen, finder } from "../chat/finder";
import { jumpToLatest, useLatest } from "../chat/Timeline";
import { treeLabel } from "../chat/Tree";
import { listOf } from "../changes/state";
import { boxMachine } from "../remote/remote";
import { isHome, machineOf, nameOf } from "../remote/route";
import { askDeleteChat } from "../sidebar/DeleteChat";
import { archiveChat, pinChat, pinnedIds } from "../sidebar/ProjectMenu";
import { expertsOf, xpState } from "../sidebar/model";
import { markRead, settleChats } from "../sidebar/org";
import { AiLogo } from "../ui/AiLogo";
import { ChangesIcon } from "../ui/icons";
import { SlideTabs } from "../ui/SlideTabs";
import { ovMode, setMode, type Mode } from "../overview/mode";
import { Bar } from "./Bar";
import { openChanges } from "./link";
import { home, items, show, showsChat } from "./nav";
import { NameField, renameChatTo } from "./RowSheet";
import { fullName } from "./ChatRow";
import { Line, Lines, Sheet } from "./Sheet";
import { ArchiveIcon, BranchIcon, ClockIcon, ComputerIcon, DoneIcon, DownIcon, ExportIcon, FindIcon, GaugeIcon, HelperIcon, PinIcon, TrashIcon } from "./icons";

const details = cell(false);
const modelLine = (p: any) => {
  const ai = H.chatAi(p), row = rowOf(ai, modelOf(p)), effort = effortOf(p);
  return { ai, name: row ? modelParts(ai, row.name)[1] : H.aiName(ai), effort: effort ? wayName(effort) : "" };
};

/** Which AI, which computer, which folder: each a line that opens its choices. */
export function Choices({ p, before }: { p: any; before?: () => void }) {
  const m = modelLine(p), tree = treeLabel(p), 
    /* after this press is over: a press outside the message box closes its menus */
    pick = (name: string) => () => { before?.(); setTimeout(() => { if (C.pop !== name) togglePop(name); }, 0); };
  return <>
    <Line icon={<AiLogo ai={m.ai} size={20} />} name="Model" value={[m.name, m.effort].filter(Boolean).join(", ")} onClick={pick("model")} more />
    <Line icon={ComputerIcon} name="Runs on" value={nameOf(boxMachine())} onClick={pick("machine")} more />
    {tree && <Line icon={BranchIcon} name="Works in" value={tree} onClick={pick("tree")} more />}
  </>;
}

function Details({ p }: { p: any }) {
  const open = details.use(), close = () => details.set(false);
  useStore("saved"); useStore("chats");
  const go = (f: () => void) => () => { close(); f(); };
  const helper = H.isHelper(p), here = !machineOf(p.id), ctx = ctxOf(p), used = ctx ? meterOf(ctx) : null, why = ctx ? cannotCompact(p) : "";
  const row = store.get().chats.find((c) => c.id === p.id), s = store.get(), pinned = pinnedIds().includes(p.id);
  const helpers = row && !helper ? expertsOf({ ...s, defaultAi: s.status?.ai?.default || "claude" }, row).filter((x) => x.pane || x.name) : [];
  return (
    <Sheet open={open} onClose={close} label="About this chat" title={<NameField key={p.id} name={fullName(p.id, p.name)} fixed={helper} save={async (n) => { if (await renameChatTo(p.id, n)) { p.name = n; poke(); } }} />}>
      {!helper && <Lines><Choices p={p} before={close} />
        {used && <Line icon={GaugeIcon} name="Memory used" value={used.pct !== null ? used.pct + "%" : tokens(ctx!.used)} hint={why || "Tap to summarize the chat and free it up."} off={!!why} onClick={go(() => void compactNow(p, true))} />}
      </Lines>}
      {helpers.length > 0 && <Lines title="Helpers">{helpers.slice(0, 8).map((x) => <Line key={x.id} icon={HelperIcon} name={x.name || x.expert || "Helper"} hint={x.pane ? xpState(x.pane)[0] : "finished"} onClick={go(() => H.openChatById(x.id))} more />)}</Lines>}
      <Lines>
        <Line icon={FindIcon} name="Find in this chat" onClick={go(() => findOpen(""))} />
        {!helper && <Line icon={ClockIcon} name="Scheduled jobs" onClick={go(() => show({ k: "jobs" }))} more />}
        {p.started && <Line icon={ExportIcon} name="Export" onClick={go(() => void exportChat(p))} />}
        {here && !helper && <Line icon={PinIcon} name={pinned ? "Unpin" : "Pin to top"} onClick={go(() => void pinChat(p.id, !pinned))} />}
      </Lines>
      <Lines>
        {here && !helper && <Line icon={DoneIcon} name={p.busy ? "Stop and settle" : "Settle"} hint="Closes it. It stays in the list under Settled." onClick={go(() => { home(); settleChats([p.id]); })} />}
        {here && !helper && !p.busy && <Line icon={ArchiveIcon} name="Archive" onClick={go(() => { home(); void archiveChat(p.id, p.name); })} />}
        <Line icon={TrashIcon} name={helper ? "Delete helper" : "Delete chat"} danger onClick={go(() => askDeleteChat(p.id))} />
      </Lines>
    </Sheet>
  );
}

/** The bar over the chat. Its title opens the details; the button at its right is what the chat changed. */
export function ChatBar() {
  useTick(); items.use();
  const nav = useStore("nav"), saved = useStore("saved"), p = nav.chat ? H.agents.get(nav.chat) : null;
  const proj = nav.proj && !isHome(nav.proj) ? H.prName(nav.proj) : "", shown = showsChat();
  const list = p ? listOf(p.id) : [], files = list.length ? list[list.length - 1].files.length : 0;
  useEffect(() => { if (shown) markRead(nav.chat); }, [shown, nav.chat, saved]);
  useEffect(() => () => details.set(false), [nav.chat]);
  const state = p?.busy ? "" : p?.last === "Stopped" ? "Stopped" : p?.last === "Needs attention" ? "Stopped with an error" : "";
  return <>
    <Bar id="ph-chat-title" title={p ? fullName(p.id, p.name) : "New chat"} sub={[proj, state].filter(Boolean).join(", ")} open={details.use()}
      onTitle={p ? () => details.set(true) : undefined}
      right={proj || files ? <button type="button" class="ph-ico" aria-label={files ? `Changes, ${files} in the last turn` : "Changes"} onClick={openChanges}>{ChangesIcon}{files > 0 && <i class="ph-badge">{files}</i>}</button> : null} />
    {p && <Details p={p} />}
  </>;
}

/** The map's bar: which map, under its name. */
const MAPS: { id: Mode; label: string }[] = [{ id: "chats", label: "Chats" }, { id: "knowledge", label: "Notes" }, { id: "about", label: "About you" }];
export const MapBar = () => <><Bar title="Map" /><div class="ph-under"><SlideTabs<Mode> label="Which map" items={MAPS} value={ovMode.use()} onChange={setMode} /></div></>;

/** Find, and the way back down: both sit over the conversation. */
export function ChatFloats() {
  useTick();
  const find = finder.use().open, latest = useLatest(), p = H.agents.get(H.current);
  useLayoutEffect(() => () => findClose(), [H.current]);
  return <>
    {find && H.current && <div class="ph-findbar"><FindBar /></div>}
    <button type="button" class={"ph-down" + (latest && H.current ? " on" : "")} aria-label={p?.busy ? "Newest message, still writing" : "Newest message"} inert={!(latest && H.current)} onClick={jumpToLatest}>{DownIcon}</button>
  </>;
}

/** Over the message box: a new chat's choices, or a message to send as it is. */
export function BoxTop({ p, empty }: { p: any; empty: boolean }) {
  const [, again] = useState(0), said = p && empty ? suggestionOf(p) : "";
  if (!p?.started && !H.isHelper(p)) return <div class="ph-start"><Lines><Choices p={p} /></Lines></div>;
  if (!said) return null;
  return <button type="button" class="ph-suggest" onClick={() => { acceptSuggestion(p); poke(); again((n) => n + 1); }}>{said}</button>;
}
