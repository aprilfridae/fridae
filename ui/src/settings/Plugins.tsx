import { PluginContent } from "./PluginContent";
import { useState } from "preact/hooks";
import { useStore } from "../store";
import { changePlugin } from "./pluginActions";
import { Switch } from "../ui/Switch";
import { Group } from "../ui/Group";
import { SettingsRow } from "../ui/SettingsRow";
import { SearchBar } from "../sidebar/SearchBar";
import { showPage } from "./state";
import { Fold } from "./Fold";
import { PluginArt } from "./PluginArt";
import { catalog, installs, saving, problem, pluginHost, options, type Plugin } from "./catalog";
import "./plugins.css";
export { Workspaces } from "./Workspaces";

function Preference({ id, title, desc }: { id: string; title: string; desc?: string }) {
  const current = options.use();
  return <SettingsRow title={title} labelFor={"pref-"+id} desc={desc}
    ctl={<Switch id={"pref-"+id} on={!!current[id]} disabled={!!saving.use()} onChange={value=>void changePlugin("option",id,value)} />}/>;
}

function Install({ item }: { item: Plugin }) {
  const busy=saving.use(),service=pluginHost.use();
  const install = async () => {
    if (await changePlugin("install",item.id)) showPage(item.id);
  };
  return <button class="pill sm main" data-install={item.id} disabled={!!busy || !service.ready} onClick={install} aria-label={"Install "+item.name}>
    {busy==="install-"+item.id ? "Installing…" : "Install"}
  </button>;
}

function Entry({ item }: { item: Plugin }) {
  const state=installs.use()[item.id];
  const open=()=>showPage(item.id);
  return <article class="pl-entry" data-entry={item.id}>
    <button class="pl-open" data-open-plugin={item.id} onClick={open} aria-label={"View "+item.name}>
      <span class="pl-image"><PluginArt id={item.id}/></span>
      <span class="pl-words"><strong>{item.name}</strong><span>{item.short}</span></span>
    </button>
    <div class="pl-end">
      <span class="pl-state">{state ? (state==="on"?"Installed":"Disabled") : ""}</span>
      {state ? <button class="pill sm" onClick={open} aria-label={item.name+" settings"}>Settings</button> : <Install item={item}/>}
    </div>
  </article>;
}
export function Marketplace() {
  const [q, search]=useState("");
  const service=pluginHost.use(), checking=saving.use()==="check";
  const [checked,setChecked]=useState(false);
  const items=catalog.filter(item=>(item.name+" "+item.short+" "+item.access).toLowerCase().includes(q.trim().toLowerCase()));
  const reset=()=>search("");
  return <div id="plugin-catalog" class="pl-market pl-grid">
    <div class="pl-controls">
      <h2>Official plugins</h2>
      <div class="sb-morph sf-search pl-search"><SearchBar id="plugin-search" label="Search plugins" value={q} onValue={search} placeholder="Search plugins" /></div>
    </div>
    {items.length ? <div class="pl-entries">{items.map(item=><Entry key={item.id} item={item}/>)}</div> :
      <div class="sg pl-empty"><SettingsRow title={q?"No matching plugins":"No plugins installed"} ctl={<button data-clear-filter="" class="pill sm" onClick={reset}>Show all</button>}/></div>}
    <Group title="Source">
      <Fold title="Official repository" hint="aprilfridae/fridae-plugins">
        <div class="sg">
          <SettingsRow title="aprilfridae/fridae-plugins" desc="The app includes verified packages for offline installation. Check GitHub for compatible updates."
            ctl={<button type="button" class="pill sm" disabled={checking || !service.ready} onClick={async()=>setChecked(await changePlugin("check"))}>
              {checking?"Checking…":checked?"Up to date":"Check for updates"}</button>}/>
          {service.ready && <Preference id="auto" title="Update plugins automatically" desc="Get updates for installed plugins from the official repository."/>}
        </div>
      </Fold>
    </Group>
  </div>;
}

export function PluginPage() {
  const page=useStore(s=>s.settings.page);
  const item=catalog.find(x=>x.id===page)!;
  const all=installs.use(), status=all[item.id], on=status==="on", id=item.id;
  const [confirm, ask]=useState<"remove"|"pause"|null>(null);
  const service=pluginHost.use(), busy=!!saving.use();
  const set=async(enabled:boolean)=>{if(await changePlugin(enabled?"enable":"disable",id)) ask(null)};
  const remove=async()=>{if(await changePlugin("remove",id)) showPage("plugins")};
  const risk=item.risk;
  const pauseOnDisable=item.manifest.jobs.includes("publish");
  return <>
    <div class="pl-heading">
      <span class="pl-image"><PluginArt id={id}/></span>
      <div class="pl-summary"><h2>{item.name}</h2><p>{item.access}</p></div>
      {!service.ready ? null : status ? <div class="pl-enabled"><span>{on?"Enabled":"Disabled"}</span><Switch id={"plugin-switch-"+id} disabled={busy} label={"Enable "+item.name} on={on}
        onChange={enabled=>!enabled && pauseOnDisable ? ask("pause") : set(enabled)}/></div> : <Install item={item}/>}
    </div>
    {confirm==="pause" && <Group title="Pause scheduled posts?"><SettingsRow title="Disable Shorts?" desc={risk}
       ctl={<><button class="pill sm" onClick={()=>ask(null)}>Keep on</button><button class="pill sm danger" onClick={()=>set(false)}>Pause and disable</button></>}/></Group>}
    {!status && <Group title="Before installing">
      <SettingsRow {...item.before}/>
    </Group>}
    {status && !on && <div class="sg"><SettingsRow title={item.name+" is disabled"} desc="Turn it back on to restore your settings and tools."/></div>}
    {on && <PluginContent key={id} plugin={item}/>}
    {service.ready && status && <Group title="Manage plugin">
      <SettingsRow title={confirm==="remove" ? "Remove "+item.name+"?" : item.name} desc={confirm==="remove" ? risk : "Plugin API " + item.manifest.hostApi + " · v" + item.manifest.version}
        ctl={confirm==="remove"? <><button class="pill sm" onClick={()=>ask(null)}>Keep</button><button class="pill sm danger" data-confirm-remove="" onClick={remove}>Remove</button></>
        : <button class="pill sm" data-remove-plugin="" onClick={()=>ask("remove")}>Remove plugin</button>} />
    </Group>}
  </>;
}

export function PluginNotice(){
  const state=pluginHost.use(), error=problem.use();
  const text=state.error || error || (!state.ready && "Update the app on this computer to install or manage plugins and choose jj workspaces. Existing features remain available.");
  return text ? <div class="notice" role="status">{text}</div> : null;
}
