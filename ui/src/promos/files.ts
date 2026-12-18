import { api, apiRaw } from "../api";
import { cell, store } from "../store";
import { addPaths, guideDraft, setForm } from "./lib";

// Desktop pickers and native drops already give server-local paths. In a browser
// the same files need to go through Fridae's chunked attachment service first.
export const uploading = cell("");
export const fileError = cell("");

async function upload(file: File, dir: string) {
  const start = await api("/api/attach/start", { filename: file.name, size: file.size });
  if (!start.ok || !start.id) throw Error(start.error || "Could not start the upload.");
  const id = start.id, size = start.chunk_bytes || 8 * 1024 * 1024;
  try {
    for (let offset = 0; offset < file.size; offset += size) {
      uploading.set(`Uploading ${file.name} · ${Math.floor(offset / file.size * 100)}%`);
      const r = await apiRaw(`/api/attach/chunk?id=${encodeURIComponent(id)}&offset=${offset}`, file.slice(offset, offset + size));
      if (!r.ok) throw Error(r.error || "Could not upload the clip.");
    }
    const end = await api("/api/attach/finish", { id });
    if (!end.ok || !end.name || /[\\/]/.test(end.name)) throw Error(end.error || "Could not save the clip.");
    return dir + "/attachments/" + end.name;
  } catch (e) {
    void api("/api/attach/abort", { id }).catch(() => {});
    throw e;
  }
}

export async function attach(files: File[], guide = false) {
  if (uploading.get()) return;
  fileError.set("");
  const dir = store.get().status.web_work_dir;
  try {
    for (const file of files) {
      const video = /\.(mp4|mov|mkv|webm)$/i.test(file.name);
      if (!video && (guide || !/\.(mp3|wav|m4a|ogg)$/i.test(file.name))) throw Error("Choose an MP4, MOV, MKV or WebM clip.");
      const path = (file as File & { path?: string }).path;
      if (!path && !dir) throw Error("Use Attach clips to choose a local file on this computer.");
      uploading.set("Attaching " + file.name);
      const local = path || await upload(file, dir);
      if (guide) {
        const draft = guideDraft.get();
        guideDraft.set({ ...draft, references: [...new Set([...draft.references, local])] });
      } else if (video) addPaths([local], "new");
      else setForm({ music: local });
    }
  } catch (e) { fileError.set(e.message || "Could not attach this file."); }
  finally { uploading.set(""); }
}
