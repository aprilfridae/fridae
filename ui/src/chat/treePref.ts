/* Only the current draft can opt out. Saved chats keep their own choice on the host. */
let folderDraft = "";

export function startTreeDraft() {
  folderDraft = "";
}

export const wantsTree = (proj: string) => !!proj && proj !== folderDraft;

export function setTreePref(proj: string, on: boolean) {
  folderDraft = on ? "" : proj;
}
