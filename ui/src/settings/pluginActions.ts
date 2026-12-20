import { api } from "../api";
import { host } from "../host";
import { acceptPlugins, pluginHost, problem, saving } from "./catalog";

import type { Json } from "../../../official-plugins/sdk";

export async function changePlugin(action:string, id?:string, value?:string|boolean) {
  return (await request({action,id,value}))?.ok === true;
}

export async function invoke(id:string, command:string, input:Json = null) {
  if (!pluginHost.get().sdk) {
    // The first native preview supported only these two operations.
    if (command === "resume" && id === "shorts") return request({action:"resume",id});
    if (command === "configure" && input && typeof input === "object" && "key" in input)
      return request({action:"option",id:String(input.key),value:input.value});
    problem.set("Update Fridae on this computer to use plugin commands.");
    return;
  }
  return request({action:"invoke",id,command,input});
}

async function request(body:{action:string; id?:string; value?:Json; command?:string; input?:Json}) {
  const {action,id}=body;
  if (saving.get() || !pluginHost.get().ready) return;
  saving.set(action==="install" ? action+"-"+id : action);
  problem.set("");
  try {
    const r=await api("/api/official-plugins",body);
    if(!r?.ok) {problem.set(r?.error || "Could not save plugin settings.");return;}
    acceptPlugins(r);
    void host.refresh();
    if(action !== "invoke" && (id==="roblox" || id==="shorts")) void host.loadProjects();
    return r;
  } catch {
    problem.set("Could not reach the host. Check the connection and try again.");
    return;
  } finally { saving.set(""); }
}
