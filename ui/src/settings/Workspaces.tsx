import { useState } from "preact/hooks";
import { SlideTabs } from "../ui/SlideTabs";
import { Group } from "../ui/Group";
import { SettingsRow } from "../ui/SettingsRow";
import {changePlugin} from "./pluginActions";
import { method, pluginHost, saving } from "./catalog";

export function Workspaces() {
  const choice = method.use(), service=pluginHost.use(), busy=saving.use();
  const [ran,run]=useState(false);
  const jj = choice!=="git";
  const note = choice==="auto" ? "Use jj in compatible Jujutsu projects and Git worktrees in other Git projects." :
    jj ? "Each agent gets a separate change in a jj workspace. Requires a jj project on the host." :
    "Each agent gets a folder and a Git branch. Requires a Git repository on the host.";
  const words = jj ? ["Search change","Toolbar change"] : ["search branch","toolbar branch"];
  return <>
    <Group id="workspace-choice" title="Parallel agents">
      <SettingsRow title="Workspace method" desc={note} ctl={service.ready ? <SlideTabs id="ws-choice" label="Workspace method" value={choice}
        onChange={v=>{if(!busy && service.ready) void changePlugin("method",undefined,v);run(false)}} items={[
          {id:"auto",label:"Auto",data:{"data-method":"auto"}},{id:"git",label:<span>Git<span class="ws-full"> worktrees</span></span>,say:"Git worktrees",text:"Git",data:{"data-method":"git"}},
          {id:"jj",label:<span>jj<span class="ws-full"> workspaces</span></span>,say:"jj workspaces",text:"jj",data:{"data-method":"jj"}}
        ]}/> : <span>Git worktrees</span>}/>
      <SettingsRow title="Per-chat choice" desc="Use the folder menu in the composer before your first message to override this setting for one chat."/>
    </Group>
    <Group title="Example project" act={<span class="us-sec-aside">Field Notes</span>}>
      <div class="ws-compact" aria-label="Two agents work from the same starting point">
        <strong>Starting revision</strong><div>{words.map((word,i)=><span><b>Agent {i+1}</b>{word}</span>)}</div>
        <strong>{ran?"Review · 1 conflict":"Review changes"}</strong></div>
      <svg viewBox="0 0 620 152" class="ws-tree" role="img" aria-label="One starting revision, two separate workspaces and a review before integration">
        <path class="ws-edge" d="M140 76h22q15 0 15-15V46q0-15 15-15h28M140 76h22q15 0 15 15v15q0 15 15 15h28M400 31h28q15 0 15 15v15q0 15 15 15h22M400 121h28q15 0 15-15V91q0-15 15-15h22"/>
        {[[76,76,"Project","Starting revision"],[310,31,"Agent 1",words[0]],[310,121,"Agent 2",words[1]],[544,76,"Review",ran?"1 conflict":"Compare edits"]].map(([x,y,label,sub],i)=>
          <g transform={"translate("+x+" "+y+")"} text-anchor="middle">
            <rect class="ws-node" x={i===0||i===3?-64:-90} y="-28" width={i===0||i===3?128:180} height="56" rx="10" />
            <text y="-3">{label}</text><text class="ws-small" y="14">{sub}</text>
          </g>)}
        {[140,480].map(x=><circle class="ws-mark" cx={x} cy="76" r="3"/>)}
      </svg>
      <SettingsRow title={ran?"Two edits to version.txt":"Two agents, one starting point"}
        desc={ran?"Both agents changed the same line. Review their changes before applying either one.":"Each agent works in its own folder. Your project stays unchanged while you review their work."}
        ctl={<button class="pill sm" id="ws-demo" onClick={()=>run(!ran)}>{ran?"Reset example":"Compare edits"}</button>}/>
      {ran && <div class="ws-result">{["filter","tools"].map((v,i)=><div><b>{words[i]}</b><code class="ws-minus">− initial</code><code class="ws-add">+ {v}</code></div>)}</div>}
    </Group>
    <Group title="Compatibility">
      <SettingsRow title="Project setup" desc="Fridae checks for Git and jj on the computer running the task. Auto leaves existing Git repositories as they are." />
      <SettingsRow title="When a method is unavailable" desc="An explicit choice stops with setup instructions. Parallel agents never share the project folder."/>
    </Group>
  </>;
}
