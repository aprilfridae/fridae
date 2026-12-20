/** One host adapter for all SDK pages. Plugins only import the SDK. */
import { useState } from "preact/hooks";
import type { Control, Panel, Plugin } from "../../../official-plugins/sdk";
import { Group } from "../ui/Group";
import { SettingsRow } from "../ui/SettingsRow";
import { Switch } from "../ui/Switch";
import { Fold } from "./Fold";
import { VaultLibrary } from "./Skills";
import { ShortsPanel } from "./General";
import { PublishingConnections } from "./PublishingConnections";
import { Studio, Engine } from "./Tools";
import { options, pluginHost, preferences, saving } from "./catalog";
import { invoke } from "./pluginActions";
import { showPage } from "./state";

const panels: Record<Panel, () => any> = {
  library: VaultLibrary, studio: Studio, panel: ShortsPanel,
  accounts: PublishingConnections, renderer: Engine,
};

function ControlView({plugin, control}: {plugin:Plugin; control:Control}) {
  const host = pluginHost.use(), busy = !!saving.use();
  const values = options.use(), local = preferences.use()[plugin.id];
  const [reply, setReply] = useState("");
  if (control.kind === "fold") {
    const Content = panels[control.content.name];
    return <Fold title={control.title}><Content/></Fold>;
  }
  const {title, desc} = control;
  if (control.kind === "row") return <SettingsRow title={title} desc={desc}/>;
  if (control.kind === "toggle") {
    const key = control.key, id = "pref-" + key;
    const legacy = plugin.id === "roblox" || plugin.id === "vault";
    return <SettingsRow title={title} desc={desc} labelFor={id}
      ctl={<Switch id={id} label={title} disabled={busy || !host.ready}
        on={local?.[key] ?? (legacy && !!values[key])}
        onChange={value=>invoke(plugin.id, "configure", {key,value})}/>}/>;
  }
  const {run} = control;
  const activate = async () => {
    if (run.kind === "navigate") return showPage(run.page,run.target);
    setReply("");
    const response = await invoke(plugin.id,run.name,run.input);
    if (typeof response?.result === "string") setReply(response.result);
  };
  return <SettingsRow title={title} desc={desc}
    ctl={<button type="button" class="pill sm" id={control.id}
      disabled={run.kind==="command" && (!host.ready || busy)} onClick={activate}>{control.label}</button>}>
    {reply && <span role="status">{reply}</span>}
  </SettingsRow>;
}

export function PluginContent({plugin}: {plugin:Plugin}) {
  const state = pluginHost.use();
  return <>{plugin.settings(state).map(block => {
    if (block.kind === "panel") {
      const Content = panels[block.name];
      return <Content key={block.name}/>;
    }
    return <Group key={block.title} title={block.title}>
      {block.children.map(item=><ControlView plugin={plugin} key={item.title} control={item}/>)}
    </Group>;
  })}</>;
}
