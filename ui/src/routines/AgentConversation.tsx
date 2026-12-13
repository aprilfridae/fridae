import type { ComponentChildren } from "preact";
import { useLayoutEffect, useMemo, useRef, useState } from "preact/hooks";
import { postServerAgent, type ServerAgent } from "../agents/agents";
import { C, addFile, closePops, type AgentComposer, type AgentPick } from "../chat/compose";
import { Dock } from "../chat/Composer";
import { AgentSpeaker } from "../chat/Rows";
import { ChatTimeline } from "../chat/Timeline";
import { tlOf, useChatStatusTick, useTick } from "../chat/chatStore";
import { H } from "../chat/host";
import { bare, nameOf } from "../remote/route";
import { useAgain } from "../store";

type Props = {
  machine: string;
  serverName?: string;
  agent: ServerAgent;
  avatar?: ComponentChildren;
  chatId: string | null;
  empty?: ComponentChildren;
  banner?: ComponentChildren;
  onNewChat(): void;
  onReload(): void | Promise<void>;
  onMachine?: () => void;
  onFork?: (chatId: string) => void;
};

/* Keep the ordinary Chat selection in place behind the panel. The same dock,
   actions, and virtualized rows operate on the selected server-qualified ID. */
export function AgentConversation(props: Props) {
  return <Conversation key={props.chatId || props.agent.id} {...props} />;
}

function Conversation({ agent, machine, serverName, chatId, avatar, banner, empty, onMachine, onNewChat, onReload, onFork }: Props) {
  useTick();
  const p = chatId ? H.agents.get(chatId) : null;
  useChatStatusTick(p);
  const tl = p ? tlOf(p) : null, again = useAgain();
  const relayoutRef = useRef(() => {});
  const [saving, setSaving] = useState(false);
  const savingRef = useRef(false);
  const speaker = useMemo(() => ({ name: agent.name, avatar }), [agent.name, avatar]);
  useLayoutEffect(() => {
    if (!tl) return;
    tl.subs.add(again);
    return () => { tl.subs.delete(again); };
  }, [tl, again]);

  // Updating the agent also synchronizes its live chats on the server. Never
  // write a server's selection into the regular Chat panel's local defaults.
  const save = async (patch: AgentPick) => {
    if (savingRef.current || !p) return;
    savingRef.current = true;
    setSaving(true);
    try {
      const result = await postServerAgent(machine, { action: "update", id: agent.id, ...patch });
      if (!result.ok) { H.say(result.error || "Could not update " + agent.name + "."); return; }
      if (patch.ai) p.ai = patch.ai;
      await onReload();
    } finally {
      savingRef.current = false;
      setSaving(false);
    }
  };

  const fork = async (id: string) => {
    const result = await postServerAgent(machine, { action: "attach_chat", id: agent.id, chat_id: bare(id) });
    if (!result.ok) {
      H.say(result.error || "The fork is in Chat. It could not be attached to " + agent.name + ".");
      return;
    }
    await onReload();
    if (C.agent?.chatId === chatId) onFork?.(id);
  };
  const ai = agent.ai || p?.ai || H.chatAi(p);
  const target: AgentComposer | null = p && chatId ? {
    chatId, machine, name: agent.name, serverName: serverName || nameOf(machine), onNewChat, onMachine,
    ai, model: agent.model || H.status.ai?.default_models?.[ai] || (ai === "claude" ? "opus" : ""),
    effort: agent.effort || "high", account: agent.account, saving, onPick: save, onFork: fork,
  } : null;

  // The global drop listener ignores modal panels, so accept files only over
  // this conversation and never over a project, drawer, or different agent.
  const receive = (files: FileList | undefined, ev: Event) => {
    if (!files?.length || !target || C.agent?.chatId !== chatId) return;
    ev.preventDefault();
    for (const file of files) addFile(file);
  };
  return <section class="dir-chat-pane" aria-label={agent.name + " conversation"}
    onPaste={(e) => receive(e.clipboardData?.files, e)}
    onDragOver={(e) => {
      if (!target || !e.dataTransfer?.types.includes("Files")) return;
      e.preventDefault();
      e.currentTarget.querySelector(".composer")?.classList.add("drop");
    }}
    onDrop={(e) => receive(e.dataTransfer?.files, e)}
    onKeyDown={(e) => {
      if (e.key !== "Escape" || !C.pop) return;
      const button = document.getElementById(C.pop);
      e.preventDefault(); e.stopPropagation(); closePops(); button?.focus({ preventScroll: true });
    }}>
    <AgentSpeaker.Provider value={speaker}>
      <ChatTimeline tl={tl} relayoutRef={relayoutRef} banner={banner} scrollId="agent-scroll"
        empty={empty ?? <div class="dir-welcome">
          <h2>{agent.name}</h2>
          {agent.role_summary && <p>{agent.role_summary}</p>}
          {!chatId ? <button type="button" class="pill sm main" onClick={onNewChat}>Start chat</button>
            : !p ? <p role="status">Opening chat…</p> : null}
        </div>} />
    </AgentSpeaker.Provider>
    {target && <Dock agent={target} relayoutRef={relayoutRef} />}
  </section>;
}
