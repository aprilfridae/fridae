import { useRef } from "preact/hooks";
import { useStore } from "../store";
import { attach, fileError, uploading } from "./files";
import { api } from "../api";
import { baseName } from "../project/kind";
import { guideLinks } from "./model";

const X = <svg width="8" height="8" viewBox="0 0 9 9" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"><path d="M1.5 1.5l6 6M7.5 1.5l-6 6" /></svg>;
const CLIP = <svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M13.5 7.5l-5.3 5.3a3.2 3.2 0 0 1-4.5-4.5l5.6-5.6a2.1 2.1 0 0 1 3 3l-5.6 5.6a1 1 0 0 1-1.5-1.5l5-5" /></svg>;
const FILM = <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round" aria-hidden="true"><rect x="2.5" y="2.5" width="11" height="11" rx="2" /><path d="M5.5 2.5v11M10.5 2.5v11M2.5 6h3M2.5 10h3M10.5 6h3M10.5 10h3" /></svg>;
export async function pick(kind: string): Promise<string[]> {
  const r = await api("/api/pick-files", { kind });
  if (!r.paths) throw Error(r.error || "Could not open the file picker.");
  return r.paths;
}

export function Brief({ value, change, guide }: {
  value: { text: string; references: string[]; clips?: string[] };
  change(next: typeof value): void; guide?: boolean;
}) {
  const web = useStore(s => s.status.web_mode), picker = useRef<HTMLInputElement>(null);
  const error = fileError.use(), progress = uploading.use();
  const add = async () => {
    fileError.set("");
    if (web) { picker.current?.click(); return; }
    try {
      const paths = await pick("clips");
      const field = guide ? "references" : "clips";
      if (paths.length) change({ ...value, [field]: [...new Set([...(value[field] || []), ...paths])] });
    } catch (e) { fileError.set(e.message); }
  };
  const chips = (field: "references" | "clips") => (value[field] || []).map(path => {
    const link = /^https?:\/\//i.test(path), label = link ? path.replace(/^https?:\/\/(www\.)?/, "") : baseName(path);
    return <span key={path} class="pr-chip" title={path}>
      {link ? <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"><path d="M6 10l4-4M5 6L3 8a3.5 3.5 0 0 0 5 5l2-2M11 10l2-2a3.5 3.5 0 0 0-5-5L6 5" /></svg> : FILM}
      <span>{label}</span>
      <button aria-label={"Remove " + label} onClick={() => change({ ...value, [field]: value[field].filter(x => x !== path) })}>{X}</button>
    </span>;
  });
  return <div>
    {web && <input type="file" hidden multiple accept=".mp4,.mov,.mkv,.webm" ref={picker} onChange={e => {
      void attach([...e.currentTarget.files], guide);
      e.currentTarget.value = "";
    }} />}
    <div class="pr-compose" id="pr-form">
      <div class="pr-atts" id="pr-clips">{chips("clips")}{chips("references")}</div>
      <textarea class="pr-brief" id="pr-brief" aria-label={guide ? "Guide description" : "Creative brief"} rows={3} maxLength={guide ? 400 : 4000}
        placeholder={guide ? "Describe the opening, rhythm and sound you want to reuse…" : "Describe your short. What should viewers see, hear and remember?"}
        value={value.text} onInput={e => change({ ...value, text: e.currentTarget.value })}
        onPaste={e => {
          const { text, links } = guideLinks(e.clipboardData?.getData("text/plain") || "");
          if (!links.length) return;
          e.preventDefault();
          const box = e.currentTarget;
          if (text) box.setRangeText(text, box.selectionStart, box.selectionEnd, "end");
          change({ ...value, text: box.value, references: [...new Set([...value.references, ...links])] });
        }} />
      <div class="pr-cbar">
        <button class="pr-attach" id="pr-add-clips" disabled={!!progress} onClick={add}>{CLIP}Attach clips</button>
        <span class="pr-clips-n" role="status">{progress || "Drop clips or paste TikTok, Reel or Short links"}</span>
      </div>
      <div class="pr-dropover" aria-hidden="true"><span>{CLIP}Drop to attach clips</span></div>
    </div>
    {error && <p class="sub warn" role="alert">{error}</p>}
  </div>;
}
