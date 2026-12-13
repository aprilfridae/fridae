import { isDirectorName, activeTaskCountForAgent, deriveAgentStatus, qualifyId, type ServerAgent, type TaskItem } from "../agents/agents";
import { bare } from "../remote/route";

// Director has a dedicated entry. Prefer a user agent until Director is explicitly selected.
export function peerNavigation(serverAgents: ServerAgent[], selectedId: string | null) {
  const agents = serverAgents.filter(a => !isDirectorName(a.name));
  const director = serverAgents.find(a => isDirectorName(a.name)) ?? null;
  const selected = serverAgents.find(a => a.id === selectedId) ?? agents[0] ?? director;
  return { director, agents, selected };
}

export type AgentThread = { chatId: string; label: string; standing: boolean; busy: boolean };
export function agentThreads(agent: ServerAgent, machine: string) {
  const byId = new Map<string, AgentThread>();
  const standing = bare(agent.standing_chat_id || "");
  function add(id: string, name?: string, fixed = false, busy = false) {
    if (!id || byId.has(bare(id))) return;
    const raw = bare(id);
    byId.set(raw, { chatId: qualifyId(machine, raw), label: name || (standing === raw ? agent.name : "New chat"), standing: fixed || raw === standing, busy });
  }
  for (const c of agent.chats || []) add(c.id, c.name, c.standing, c.busy);
  for (const id of agent.chat_ids || []) add(id);
  add(standing);
  add(agent.last_chat_id || agent.chat_id || "");
  return [...byId.values()];
}

export function matchingPeers(agents: ServerAgent[], machine: string, query: string) {
  const q = query.trim().toLocaleLowerCase();
  const found: { agent: ServerAgent; thread?: AgentThread }[] = [];
  if (q) for (const agent of agents) {
    if ([agent.name, agent.role_summary].some(s => s?.toLocaleLowerCase().includes(q))) found.push({ agent });
    for (const thread of agentThreads(agent, machine)) {
      if (thread.label.toLocaleLowerCase().includes(q)) found.push({ agent, thread });
    }
  }
  return found;
}

// Caller supplies only work scoped to this agent, including any legacy unassigned work.
export function activityLine(agent: ServerAgent, tasks: TaskItem[]) {
  const status = deriveAgentStatus(agent, tasks);
  if (status === "paused") return "Paused";
  if (status === "circuit_open") return "Needs attention";
  const running = activeTaskCountForAgent(agent, tasks);
  const queued = tasks.filter(t => t.state === "queued").length;
  const blocked = tasks.filter(t => t.state === "blocked").length;
  return [running && running + " running", queued && queued + " queued", blocked && blocked + " blocked"].filter(Boolean).join(" · ")
    || (status === "working" ? "Working" : agent.role_summary || "Ready");
}
