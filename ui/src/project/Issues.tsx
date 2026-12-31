import { useEffect, useState } from "preact/hooks";
import { api } from "../api";
import { at, bare, machineOf } from "../remote/route";
import { kindOf } from "../manager/servers";
import { Segmented } from "../ui/Segmented";
import { stroke } from "../ui/icons";
import { host } from "../host";
import { linkedJob, jobChat, type Bot, type IssueJob } from "./issueJobs";
import "./issues.css";

const Back = stroke(14, 14, 1.6, "M8.6 3.2 4.8 7l3.8 3.8");

const names = { github:"GitHub", gitlab:"GitLab", linear:"Linear", jira:"Jira" };
type Provider = keyof typeof names;
type Issue = {id:string;key:string;title:string;state:string;description?:string;url:string};
type State = {id:string;name:string};

export function Issues({project,back}:{project:string;back:()=>void}) {
  const [provider, pick] = useState<Provider>("github");
  return <>
    <div class="is-head">
      <button type="button" class="pd-btn quiet sm is-back" aria-label="Back to the project" title="Back to the project" onClick={back}>{Back}</button>
      <h2>Issues</h2>
      <Segmented label="Issue tracker" value={provider} onPick={pick}
        options={(Object.keys(names) as Provider[]).map(value=>({value,label:names[value]}))} />
    </div>
    <Tracker key={JSON.stringify([project,provider])} provider={provider} project={project}/>
  </>;
}

function Tracker({project,provider}:{project:string;provider:Provider}) {
  const [settings,setSettings] = useState<any>();
  const [busy,setBusy] = useState(false);
  const [error,setError] = useState("");
  const [rows,setRows] = useState<Issue[]>([]);
  const [states,setStates] = useState<State[]>([]);
  const [selected,select] = useState<Issue|null>(null);
  const [query,search] = useState("");
  const [mode,setMode] = useState<"list"|"create"|"settings"|"detail">("list");
  const [notice,setNotice] = useState("");
  const [bots,setBots]=useState<Bot[]>([]);
  const [owner,setOwner]=useState("");
  const [jobs,setJobs]=useState<IssueJob[]>([]);
  const job=selected && linkedJob(jobs,selected.id);
  const connection=settings?.connection;
  const jira=provider==="jira";
  async function request(action:string,data:Record<string,unknown>={}) {
    const result=await api(at(machineOf(project),"/api/issues"),{...data,action,provider,project:bare(project)});
    if (!result?.ok) throw new Error(result?.error || "Could not reach the tracker.");
    return result;
  }
  async function run(fn:()=>Promise<void>) {
    if(busy)return;
    setBusy(true);setError("");setNotice("");
    try {await fn();} catch(e) { setError(e instanceof Error ? e.message : "Request failed."); }
    finally {setBusy(false);}
  }
  function apply(result:any) {
    const available:Bot[]=result.bots||[];
    setBots(available);
    setOwner(old=>available.some(b=>b.id===old)?old:available[0]?.id||"");
    setJobs(result.links||[]);
    setRows(result.issues || []);setStates(result.states || []);
  }
  function navigate(next:typeof mode) {setMode(next);setError("");setNotice("");}
  async function refresh(q=query) {apply(await request("list",{query:q}));}
  useEffect(()=>{void run(async()=>{
    const info=await request("settings");
    // (signed in to GitHub, and the project says which repository: there is nothing to ask)
    if(!info.connection&&info.signedIn&&info.hint) {
      const result=await request("connect",{scope:info.hint}).catch(()=>null);
      if(result) {setSettings({...info,connection:result.connection});apply(result);return;}
    }
    setSettings(info);
    if(info.connection)await refresh();
    else setMode("settings");
  });},[]);
  const button="pd-btn sm";
  return <div class={"issues-body"+(busy&&settings?" busy":"")} aria-busy={busy}>
    {error && <p role="alert">{error}</p>}
    {notice && <p role="status">{notice}</p>}
    {busy && !settings && <small role="status">Loading…</small>}
    {!settings ? !busy && <button class={button} onClick={()=>void run(async()=>{
      const info=await request("settings");setSettings(info);if(info.connection)await refresh();else setMode("settings");
    })}>Retry</button> : mode==="settings" ?
      <form onSubmit={e=>{e.preventDefault();
        const fields=Object.fromEntries(new FormData(e.currentTarget));
        void run(async()=>{const result=await request("connect",fields);apply(result);search("");
          setSettings({...settings,connection:result.connection});navigate("list");});
      }}>
        <label>{jira?"Project key":provider==="linear"?"Team key":"Repository"}
          <input class="field" name="scope" required defaultValue={connection?.scope||settings.hint||""} placeholder={jira||provider==="linear"?"ENG":"owner/repository"}/></label>
        {jira && <><label>Jira Cloud host<input class="field" name="site" required defaultValue={connection?.site||""} placeholder="company.atlassian.net" /></label>
          <label>Account email<input class="field" name="email" required type="email"/></label></>}
        <label>{jira?"API token":provider==="linear"?"Personal API key":"Access token"}
          <input class="field" type="password" autoComplete="off" name="token" required={!settings.signedIn}
            placeholder={settings.signedIn?"Leave blank to use your GitHub sign-in":""}/></label>
        <small>Saved privately on the project host. {provider==="gitlab"?"Use a GitLab.com token with API access.":""}</small>
        <div class="issues-row">
          {connection && <><button class={button} type="button" disabled={busy} onClick={()=>void run(async()=>{
            await request("disconnect");setSettings({...settings,connection:null});setRows([]);setNotice("Disconnected.");
          })}>Disconnect</button><button type="button" class={button} disabled={busy} onClick={()=>navigate("list")}>Cancel</button></>}
          <button class={button+" primary"} disabled={busy}>Connect {names[provider]}</button>
        </div>
      </form>
    : mode==="list" ? <>
      <form class="issues-row" onSubmit={e=>{e.preventDefault();void run(()=>refresh());}}>
        <input class="field" type="search" value={query} placeholder={`Search ${connection?.scope||"issues"}`} aria-label="Search issues" onInput={e=>search(e.currentTarget.value)}/>
        <button type="button" class={button} disabled={busy} onClick={()=>navigate("create")}>New issue</button>
        <button type="button" class={button+" quiet"} title={`Connected to ${connection?.scope}`} onClick={()=>navigate("settings")}>Change</button>
      </form>
      {!busy&&!error&&!rows.length&&<p class="is-none">{query?"Nothing matches.":"No open issues."}</p>}
      <div class="is-list">{rows.map(row=><button key={row.id} class="issue-item" disabled={busy} onClick={()=>{
         select(row);navigate("detail");
         if(jira){setStates([]);void run(async()=>setStates((await request("status",{id:row.id})).states||[]));}
      }}><small>{row.key}</small><span>{row.title}</span><small class="is-state">{row.state}</small></button>)}</div>
    </> : <>
      <button class={button+" quiet"} disabled={busy} onClick={()=>navigate("list")}>‹ {connection?.scope}</button>
      {mode==="create" ? <form onSubmit={e=>{e.preventDefault();const fields=Object.fromEntries(new FormData(e.currentTarget));
        void run(async()=>{await request("create",fields);navigate("list");search("");setNotice("Issue created.");await refresh("");});
      }}>
        <label>Title<input name="title" class="field" required maxLength={240}/></label>
        <label>Description<textarea name="description" class="field" rows={5}/></label>
        <button class={button+" primary"} disabled={busy}>Create issue</button>
      </form> : selected && <>
        <h3>{selected.key} · {selected.title}</h3>
        <div class="issues-row"><small>{selected.state}</small>
          {/^https:\/\//.test(selected.url)&&<a target="_blank" rel="noopener noreferrer" href={selected.url}>Open in {names[provider]} ↗</a>}</div>
        {selected.description && <div class="issue-description">{selected.description}</div>}
        {job ? <div class="issues-row">
          <button class={button} type="button" disabled={!job.chat} onClick={()=>host.openChatById(jobChat(machineOf(project),job.chat))}>Job {job.job}</button>
          <small>{job.bot} · {job.state}</small>
          {job.branch && <code>{job.branch}</code>}
          {job.pull && job.url?.startsWith("https://") && <a target="_blank" rel="noopener noreferrer" href={job.url}>PR #{job.pull} ↗</a>}
          <button type="button" class={button+" quiet"} disabled={busy} onClick={()=>void run(()=>refresh())}>Refresh</button>
        </div> : bots.length>0 && <div class="issues-row">
          <button type="button" class={button+" primary"} disabled={busy} onClick={()=>void run(async()=>{
            const result=await request("assign",{id:selected.id,scope:connection.scope,site:connection.site,bot:owner,query});
            setNotice(`Job ${result.job} belongs to ${result.bot}.`);
            await refresh();
          })}>Give to its {kindOf(project)}</button>
          {bots.length===1 ? <small>{bots[0].name}</small> :
            <select class="field" aria-label="Who gets it" value={owner} disabled={busy} onChange={e=>setOwner(e.currentTarget.value)}>
              {bots.map(b=><option key={b.id} value={b.id}>{b.name}</option>)}
            </select>}
        </div>}
        {states.length>0&&<form class="issues-row" onSubmit={e=>{e.preventDefault();const state=new FormData(e.currentTarget).get("state");
          void run(async()=>{await request("status",{id:selected.id,state});navigate("list");setNotice("Status updated.");await refresh();});
        }}>
          <select class="field" name="state" required aria-label="Change status"><option value="">Change status…</option>
            {states.map(s=><option key={s.id} value={s.id}>{s.name}</option>)}</select>
          <button class={button} disabled={busy}>Apply</button>
        </form>}
        <form onSubmit={e=>{e.preventDefault();const form=e.currentTarget;
          void run(async()=>{await request("comment",{id:selected.id,comment:new FormData(form).get("comment")});form.reset();setNotice("Comment posted.");});
        }}><label>Comment<textarea class="field" name="comment" disabled={busy} rows={3} required /></label>
        <button class={button} disabled={busy}>Post comment</button></form>
      </>}
    </>}
  </div>;
}
