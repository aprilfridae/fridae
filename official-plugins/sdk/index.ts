/** Fridae Plugin SDK v1. The app renders these descriptions with its real controls. */
export interface Manifest {
  id: string; name: string; version: number; hostApi: number;
  settings: string[]; capabilities: string[]; jobs: string[];
}
export type Json = null | boolean | number | string | Json[] | { [key:string]: Json };
export type Intent =
  | {kind:"command"; name:string; input:Json}
  | {kind:"navigate"; page:"memory"|"skills"; target:string};
export interface State { ready:boolean; paused:boolean; }
const required = {
  library:"vault-sync", studio:"studio", panel:"library",
  accounts:"publish", renderer:"render"
};
export type Panel = keyof typeof required;
export const command = (name:string, input:Json=null):Intent => ({kind:"command",name,input});
export const navigate = (page:"memory"|"skills", target=""):Intent => ({kind:"navigate",page,target});
export const row = (title:string, desc?:string) => ({kind:"row" as const,title,desc});
export const toggle = (key:string,title:string,desc?:string) => ({kind:"toggle" as const,key,title,desc});
export const action = (title:string,label:string,run:Intent,desc?:string,id?:string) =>
  ({kind:"action" as const,title,label,run,desc,id});
export const panel = (name:Panel) => ({kind:"panel" as const,name});
export const fold = (title:string, content:ReturnType<typeof panel>) => ({kind:"fold" as const,title,content});
export type Control = ReturnType<typeof row | typeof toggle | typeof action | typeof fold>;
export const group = (title:string,...children:Control[]) => ({kind:"group" as const,title,children});
export type Block = ReturnType<typeof group | typeof panel>;
interface Definition {
  short:string; access:string; risk:string;
  before:{title:string;desc:string};
  settings(state:State):Block[];
}
export function definePlugin(manifest:Manifest, definition:Definition) {
  if (manifest.hostApi !== 1) throw new Error("Unsupported plugin API for "+manifest.id);
  const checkPanel = (name:Panel) => {
    if (!manifest.capabilities.includes(required[name]))
      throw new Error(manifest.id+" needs "+required[name]+" for panel "+name);
  };
  return {
    ...definition, manifest, id:manifest.id, name:manifest.name,
    settings(state:State) {
      const blocks = definition.settings(state);
      for (const block of blocks) {
        if (block.kind === "panel") checkPanel(block.name);
        else for (const child of block.children) {
          if (child.kind === "toggle" && !manifest.settings.includes(child.key))
            throw new Error(manifest.id+" has no setting "+child.key);
          if (child.kind === "fold") checkPanel(child.content.name);
        }
      }
      return blocks;
    },
  };
}
export type Plugin = ReturnType<typeof definePlugin>;
