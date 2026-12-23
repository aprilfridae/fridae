/* Assistant deliveries are immutable chat attachments. Index links, never project
   directories, user uploads, or account data. No scheduling or media copies here. */
import { api } from "../api";
import { cell, store, type Project } from "../store";
import { at, eventFrom, withM } from "../remote/route";
import type { Card } from "./lib";
import { quiet } from "../util";

type Source = Pick<Project, "path" | "shorts"> & {
  projectId?: string; machine?: string; shorts_set?: boolean; plugin_access?: { shorts?: boolean };
};
export type Delivery = { key: string; url: string; relative: string; machine: string; projectId: string };
// A chat link to an exported file is not a separate draft. Keep the claim
// for this immutable snapshot even if the user later deletes the native card.
const claimed = new Set<string>();
const claimKey = (url: string) => "shorts-exported:" + url;
function claimedByExport(url: string, matches: boolean) {
  if (claimed.has(url)) return true;
  try {
    if (matches) localStorage.setItem(claimKey(url),"1");
    else if (localStorage.getItem(claimKey(url)) !== "1") return false;
  } catch { if (!matches) return false; }
  claimed.add(url);
  return true;
}
const videos = /\.(mp4|mov|webm|m4v|mkv)$/i;
const cache = "shorts-deliveries-v1";
export const projectDrafts = cell(new Map<string, Card>());
const enabled = (p?: Source) => p?.shorts && p.shorts_set !== false && p.plugin_access?.shorts !== false;
const projectId = (p: Source) => p.projectId || p.path;

export function draftFrom(p: Source, agent: string, key: string, url: string): Card | undefined {
  if (!enabled(p) || !agent || !p.path || !key.startsWith("attachment:") || typeof url !== "string") return;
  const machine = p.machine || "";
  if (machine && (!/^[\w-]+$/.test(machine) || !agent.startsWith(machine + "~"))) return;
  const prefix = at(machine, "/att/");
  if (!url.startsWith(prefix) || !/^[\w-]+\.(mp4|mov|webm|m4v|mkv)$/i.test(url.slice(prefix.length))) return;
  let relative: string;
  try { relative = decodeURIComponent(key.slice(11)).replace(/\\/g,"/"); } catch { return; }
  relative = relative.split("/").filter(part => part !== ".").join("/");
  if (relative.length > 4096 || /[:\x00-\x1f]/.test(relative) || !videos.test(relative) ||
      relative.split("/").some(part => !part || part.startsWith("."))) return;
  const ext = relative.match(videos)![1].toLowerCase();
  if (!url.toLowerCase().endsWith("." + ext)) return;
  const title = relative.split("/").pop()!.replace(videos, "").replace(/[_-]+/g, " ");
  const id = "draft/" + JSON.stringify([machine, projectId(p), relative]);
  return { id, project:p.path, agent, title, source:"chat", delivery:{key, url, relative, machine, projectId:projectId(p)} };
}

export function pairedCard(machine: string, c: Card): Card | undefined {
  if (!/^[\w-]+$/.test(machine) || typeof c?.id !== "string" || !/^[\w.-]+$/.test(c.id) || c.id.includes("..")) return;
  if ([c.agent, c.video, c.folder, c.title, c.caption_text, c.created].some(v=>v!=null && typeof v!=="string")) return;
  return {id:"paired/"+machine+"/"+c.id, remote:{machine, id:c.id}, title:c.title, source:c.source,
    video:c.video, folder:c.folder, created:c.created, duration:c.duration, mtime:c.mtime,
    agent:c.agent ? withM(machine,c.agent) : undefined, caption_text:c.caption_text};
}

// Only this device's small reference list persists, so older chat pages and
// closing a chat don't make its deliveries disappear. Revalidate every field.
type Saved = { machine:string; projectId:string; agent:string; key:string; url:string; mtime:number };
function read(): Saved[] {
  try {
    const rows=JSON.parse(localStorage.getItem(cache) || "[]");
    return Array.isArray(rows) ? rows.filter(v => v && typeof v.key==="string" && typeof v.agent==="string" && Number.isFinite(v.mtime)) : [];
  } catch { return []; }
}
export function restoreDrafts(projects: Source[]) {
  const map=projectDrafts.get();
  for (const row of read()) {
    const p=projects.find(x => projectId(x)===row.projectId && (x.machine||"")===row.machine);
    if (!p) continue;
    const c=draftFrom(p,row.agent,row.key,row.url);
    if (c && !map.has(c.id)) map.set(c.id,{...c,mtime:row.mtime});
  }
}
export function indexDeliveries(p: Source, agent: string, pics: Record<string,string>, older=false) {
  if (!enabled(p)) return false;
  const map=projectDrafts.get(), changed: Saved[]=[];
  for (const [key,url] of Object.entries(pics)) {
    const c=draftFrom(p,agent,key,url);
    if (!c) continue;
    const prev=map.get(c.id);
    if (prev && (older || prev.delivery?.url === url)) continue;
    c.mtime=Date.now()/1000;
    map.set(c.id,c);
    const {machine,projectId}=c.delivery!;
    changed.push({machine,projectId,agent,key,url,mtime:c.mtime});
  }
  if (!changed.length) return false;
  try {
    const old=read().filter(r=>!changed.some(x=>x.machine===r.machine && x.projectId===r.projectId && x.key===r.key));
    localStorage.setItem(cache,JSON.stringify([...changed,...old].slice(0,1000)));
  } catch { /* private browsing still has the current session */ }
  projectDrafts.poke();
  return true;
}

export function eligibleDrafts(projects: Source[], native: Iterable<Card>) {
  const active=new Set(store.get().machines.filter(m=>m.online).map(m=>m.id));
  const files=new Set<string>();
  for (const c of native) if (typeof c.video==="string" && !c.delivery) files.add(withM(c.remote?.machine||"",c.video.replace(/\\/g,"/")));
  return [...projectDrafts.get().values()].filter(c=>{
    const d=c.delivery!;
    const p=projects.find(x=>projectId(x)===d.projectId && (x.machine||"")===d.machine);
    if (!enabled(p) || (d.machine && !active.has(d.machine))) return false;
    return !claimedByExport(d.url,files.has(p!.path.replace(/\\/g,"/").replace(/\/$/,"")+"/" + d.relative));
  });
}

// Open chats carry a bounded history window. Walk its older pages only for
// Shorts projects, newest first, without opening the chat or changing its UI.
type Cursor = {before:number;users:number};
const earlier=new Map<string,{p:Source;cursor:Cursor}>();
export function rememberEarlier(p:Source, agent:string, cursor:Cursor) {
  if (enabled(p) && cursor.before>0 && Number.isSafeInteger(cursor.before) && Number.isSafeInteger(cursor.users)) {
    earlier.set(agent,{p,cursor:{before:cursor.before,users:cursor.users}});
  }
}
let filling:Promise<void> | undefined;
export function backfill(onChange:()=>void=()=>{}) {
  if (!filling) filling=readPages(onChange).finally(()=>{filling=undefined;});
  return filling;
}
async function readPages(onChange:()=>void) {
  for (const [agent,job] of earlier) {
    const {p}=job;
    const machine=p.machine||"";
    if (machine && (!/^[\w-]+$/.test(machine) || !agent.startsWith(machine+"~"))) continue;
    while (earlier.get(agent)===job) {
      const {before,users}=job.cursor;
      const state=store.get();
      if (!state.projects.some(x=>x.path===p.path && enabled(x))) break;
      if (machine && !state.machines.some(x=>x.id===machine && x.online)) break;
      const path="/api/chat-page?chat="+encodeURIComponent(agent)+"&before="+before+"&users="+users;
      const page=await quiet(path);
      if (!page?.ok || !Array.isArray(page.events) || earlier.get(agent)!==job) break;
      let next:Cursor | undefined;
      let changed=false;
      for (const row of page.events.reverse()) {
        if (row?.kind==="history_before") next=row;
        if (row?.kind!=="text" || !row.pics) continue;
        const pics=machine ? eventFrom(machine,row,false)?.pics : row.pics;
        if (pics && indexDeliveries(p,agent,pics,true)) changed=true;
      }
      if (changed) onChange();
      if (next && Number.isSafeInteger(next.before) && next.before>0 && next.before<before && Number.isSafeInteger(next.users)) job.cursor=next;
      else earlier.delete(agent);
    }
  }
}
