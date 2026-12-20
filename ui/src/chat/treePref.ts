/* Only the current draft can opt out. Saved chats keep their own choice on the host. */
let folderDraft = "";
let override: {project:string;method:"git"|"jj"} | undefined;
export const workspaceFor=(proj:string)=>override?.project===proj ? override.method : undefined;

export function startTreeDraft() {
  override=undefined;
  folderDraft = "";
}

export const wantsTree = (proj: string) => !!proj && proj !== folderDraft;

export function setTreePref(proj: string, on: boolean, method?:"git"|"jj") {
  override=on && method ? {project:proj,method} : undefined;
  folderDraft = on ? "" : proj;
}
