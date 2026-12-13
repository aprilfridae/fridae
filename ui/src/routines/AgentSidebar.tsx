import { useRef, useState } from "preact/hooks";
import { type ServerAgent, type TaskItem, deriveAgentStatus } from "../agents/agents";
import { type HeadlessServer } from "../agents/servers";
import { AgentBadge, agentColor } from "../agents/Identity";
import { AG_ICONS as I } from "../agents/shared";
import { H } from "../chat/host";
import { Stars } from "../chat/Twinkle";
import { Grip } from "../sidebar/Grip";
import { SearchBar } from "../sidebar/SearchBar";
import { SideHead } from "../sidebar/SideHead";
import { AiLogo } from "../ui/AiLogo";
import { PresetGlyph } from "../ui/projectIcon";
import { Chevron } from "../ui/icons";
import { navListKey, useNavSlide } from "../ui/slide";
import { activityLine, matchingPeers, type AgentThread } from "./agentNavigation";
import { tasksForAgent } from "./agentWorkModel";

export type Page = "connections" | "skills" | "agent-new" | "agent-edit" | null;

export function AgentSidebar(p: {
  server: HeadlessServer | null; servers: HeadlessServer[]; changeServer(id: string): void; manageServers(): void;
  director: ServerAgent | null; agents: ServerAgent[]; selected: ServerAgent | null; tasks: TaskItem[];
  chats: AgentThread[]; current: string | null; page: Page; busy: boolean;
  show(page: Page): void; select(agent: ServerAgent, thread?: string): void;
  newChat(agent: ServerAgent): void; context(event: MouseEvent, thread: AgentThread): void;
}) {
  const [query, setQuery] = useState(""), [index, setIndex] = useState(0);
  const nav = useRef<HTMLElement>(null);
  const list = useRef<HTMLDivElement>(null), pill = useRef<HTMLSpanElement>(null);
  const machine = p.server?.id || "", peer = p.selected;
  const q = query.trim().toLocaleLowerCase();
  const clear = () => { setQuery(""); setIndex(0); };
  const show = (page: Page) => { clear(); p.show(page); };
  const select = (agent: ServerAgent, thread?: string) => { clear(); p.select(agent, thread); };
  const manage = [
    { id:"connections" as const, title:"Connections", icon:I.branch },
    { id:"skills" as const, title:"Skills", icon:I.pkg },
  ].filter(x => p.server || x.id === "skills");
  const director = p.director;
  const isDirector = !!director && director.id === peer?.id;
  const results = q ? [
    ...(director && "director creates agents".includes(q) ? [{
      id: director.id, title: "Director", hint: "Creates agents", icon: <DirectorMark size={18}/>,
      open: () => select(director),
    }] : []),
    ...matchingPeers(p.agents, machine, query).map(({agent,thread}) => ({
      id:thread?.chatId || agent.id, title:thread?.label || agent.name, hint:thread ? agent.name : "Agent",
      icon:thread ? I.chat : <AgentBadge agent={agent} machine={machine} size="md" />,
      open:() => select(agent,thread?.chatId),
    })),
    ...manage.filter(x => x.title.toLowerCase().includes(q)).map(x => ({...x,hint:"Manage",open:() => show(x.id)})),
  ] : [];
  const at = Math.min(index,results.length - 1);
  const manageOn = p.page === "skills" || p.page === "connections";
  useNavSlide(list,pill,"button.on",q ? "result"+at : manageOn ? p.page : peer?.id,{freshKey:machine+q});
  return <nav ref={nav} onKeyDown={navListKey(nav,"#agp-director, #rt-list button:not(:disabled)")} class="st-nav sf-nav agp-nav" aria-label="Agent navigation">
    <div class="side-head" data-drag><SideHead /></div>
    {p.server && <div class="sb-morph sf-search"><SearchBar id="agent-search" label="Search agents and chats" value={query}
      onValue={value => { setQuery(value); setIndex(0); }} onKeyDown={e => {
        if (!results.length || e.isComposing) return;
        if (e.key === "Enter") { e.preventDefault(); list.current?.querySelector<HTMLButtonElement>(".sf-results button.on")?.click(); }
        if (e.key === "ArrowDown" || e.key === "ArrowUp") {
          e.preventDefault();
          setIndex((at + (e.key === "ArrowDown" ? 1 : -1) + results.length) % results.length);
          requestAnimationFrame(() => list.current?.querySelector(".on")?.scrollIntoView({block:"nearest"}));
        }
      }} /></div>}
    {!q && p.server && director && <div class="agp-director-section">
      <button id="agp-director" class={"agp-dir-pin" + (isDirector && !p.page ? " on" : "")}
        aria-pressed={isDirector && !p.page} onClick={() => select(director)}>
        <DirectorMark size={24}/>
        <span><strong>Director</strong><small>Creates agents</small></span>
        {Chevron}
      </button>
    </div>}
    <div class="st-nav-in"><div class="st-groups" id="rt-list" ref={list}>
      <span class="slide-hi" ref={pill} aria-hidden="true" />
      {q ? <div class="st-group sf-results"><h3 aria-live="polite">{results.length ? `Results (${results.length})` : "No matches"}</h3>
        <ul class="st-menu">{results.map((r,i) => <li key={r.id}><button class={at===i?"on":""} onFocus={()=>setIndex(i)} onClick={r.open}>
          {r.icon}<span>{r.title}<small>{r.hint}</small></span>{Chevron}</button></li>)}</ul>
      </div> : <>
        {p.server && <div class="st-group"><h3>Agents<button id="agp-add-agent" class="icon" title="New agent" aria-label="New agent" onClick={()=>show("agent-new")}>{I.plus}</button></h3>
          <ul class="agp-people" aria-label="Agents">{p.agents.map(a => {
            const tasks = tasksForAgent(p.tasks,a.id);
            const status = deriveAgentStatus(a,tasks), summary = activityLine(a,tasks);
            const on = !manageOn && peer?.id === a.id;
            return <li key={a.id} class="s-chat t3-card-wrap" style={{"--person":agentColor(machine,a)}}>
              <button class={"s-row t3-card"+(on?" on":"")} aria-pressed={on} title={a.name+" · "+summary} onClick={()=>select(a)}>
                <AgentBadge agent={a} machine={machine} />
                <span class="agp-bits"><span class="t3-top"><span class="t3-title">{a.name}</span>
                  <span class="t3-meta">{status==="working" ? <Stars variant="mini" size={16} /> : a.ai && <AiLogo ai={a.ai} size={13} />}</span></span>
                  <span class="t3-bot"><span class="t3-proj-name">{summary}</span></span></span>
              </button>
            </li>;
          })}</ul>
        </div>}
        {peer && !isDirector && <div class="st-group"><h3><span>{peer.name}’s chats</span>
          <button class="icon agp-chat-add" disabled={p.busy} title={"New chat with "+peer.name} aria-label={"New chat with "+peer.name} onClick={()=>p.newChat(peer)}>
            <svg width="16" height="16" viewBox="0 0 16 16" stroke="currentColor" fill="none" stroke-width="1.4" stroke-linejoin="round"><path d="M8 3H3a1 1 0 0 0-1 1v9a1 1 0 0 0 1 1h9a1 1 0 0 0 1-1V8M6 10l.5-2.5L13 1l2 2-6.5 6.5Z"/></svg>
          </button></h3>
          <ul class="st-menu agp-threads" aria-label={"Chats with "+peer.name}>{p.chats.map(c=>{
            const pane=H.agents.get(c.chatId);
            const label=pane?.name && pane.name!=="New chat" ? pane.name : c.label;
            return <li key={c.chatId}><button title={label} aria-current={!p.page && c.chatId===p.current?"page":undefined}
              onClick={()=> select(peer,c.chatId)} onContextMenu={e=>p.context(e,{...c,label,busy:c.busy||!!pane?.busy})}>
              {I.chat}<span>{label}</span>{(c.busy||pane?.busy) && <Stars variant="mini" size={16} />}</button></li>;
          })}</ul>
        </div>}
        <div class="st-group"><h3>Manage</h3><ul class="st-menu">{manage.map(x=>
          <li key={x.id}><button class={p.page===x.id?"on":""} id={"rt-tab-"+x.id} onClick={()=>show(x.id)}>{x.icon}<span>{x.title}</span></button></li>)}</ul></div>
      </>}
    </div></div>
    <div class="agp-server"><span class={"rt-dot"+(p.server?" ok":"")} />
      {p.servers.length>1 ? <select id="agent-server" aria-label="Choose server" value={machine} onChange={e=>p.changeServer(e.currentTarget.value)}>
        {p.servers.map(s=><option key={s.id} value={s.id}>{s.name}</option>)}</select> :
        <button onClick={p.manageServers} title="Manage computers"><span>{p.server?.name || "Pair a server"}</span>{Chevron}</button>}
    </div>
    <Grip />
  </nav>;
}


export function DirectorMark({ size }: { size: number }) {
  return <span class="agp-director-mark" aria-hidden="true"><PresetGlyph id="layers" size={size}/></span>;
}
