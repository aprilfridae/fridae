import { useState } from "preact/hooks";
import { Switch } from "../ui/Switch";
import { SettingsRow } from "../ui/SettingsRow";
import { Group } from "../ui/Group";
import { baseName } from "../project/kind";
import { Brief } from "./Brief";
import { uploading } from "./files";
import { guides } from "./data";
import { form, guideDraft, promoPick, setForm } from "./lib";
import { guideLinks, type Guide } from "./model";

function CreateGuide({ done, busy }: { done(id: string): void; busy: boolean }) {
  const progress = uploading.use(), draft = guideDraft.use(), { text, links } = guideLinks(draft.text);
  const references = [...new Set([...draft.references, ...links])];
  const create = async () => {
    const r = await guides.request({
      action: "from_references", name: draft.name.trim(), prompt: text, auto_learn: draft.learn,
      references: references.map(p => /^https?:\/\//.test(p) ? { url: p } : { path: p }),
    });
    if (r?.guide) {
      guideDraft.set({ text: "", name: "", references: [], learn: true });
      done(r.guide.id);
    }
  };
  return <>
    <input class="field" aria-label="Guide name" placeholder="Guide name" maxLength={80} value={draft.name}
      onInput={e => guideDraft.set({ ...draft, name: e.currentTarget.value })} />
    <Brief guide value={draft} change={v => guideDraft.set({ ...draft, ...v })} />
    <Switch label="Auto-learn" on={draft.learn} onChange={learn => guideDraft.set({ ...draft, learn })} />
    <div class="act">
      <button class="pill main" disabled={busy || !!progress || (!text && !references.length) || references.length > 20} onClick={create}>Create guide</button>
      {references.length > 20 && <span class="sub">Choose up to 20 references.</span>}
    </div>
  </>;
}

function Editor({ guide, busy, done }: { guide: Guide; busy: boolean; done(id: string): void }) {
  const [g, set] = useState(guide), [confirm, ask] = useState(false), [saved, mark] = useState(false);
  const patch = (change: Partial<Guide>) => { set({ ...g, ...change }); mark(false); ask(false); };
  const save = async () => {
    const r = await guides.request({ action: "update", id: g.id, rules: g.rules, name: g.name.trim(),
      description: g.description, auto_learn: g.auto_learn });
    if (r?.guide) { set(r.guide); mark(true); }
  };
  const remove = async () => {
    const r = await guides.request({ action: "delete", id: g.id });
    if (!r) return;
    if (form.get().guide === g.id) setForm({ guide: "", learn: true });
    done(r.guides[0]?.id || "");
  };
  const count = g.learned_from_count || 0;
  return <>
    <div class="pr-title">
      <span class="pr-count">Learned from {count} {count === 1 ? "short" : "shorts"}</span>
      <Switch label="Auto-learn" on={g.auto_learn} onChange={auto_learn => patch({ auto_learn })} />
    </div>
    <Group title="Creative direction">
      <div class="pr-rule"><label for="guide-name">Name</label><input class="field" id="guide-name" value={g.name} maxLength={80} onInput={e => patch({ name: e.currentTarget.value })} /></div>
      <div class="pr-rule"><label for="guide-description">Brief</label>
        <textarea class="pr-text" id="guide-description" rows={2} maxLength={400} value={g.description} onInput={e => patch({ description: e.currentTarget.value })} />
      </div>
      {["Hook", "Pacing", "Captions", "Voice", "Audio"].map(label => {
        const key = label.toLowerCase();
        return <div class="pr-rule" key={key}>
          <label for={"guide-" + key}>{label}</label>
          <textarea class="pr-text" id={"guide-" + key} maxLength={300} rows={1} value={g.rules?.[key] || ""}
            onInput={e => patch({ rules: { ...g.rules, [key]: e.currentTarget.value } })} />
        </div>;
      })}
    </Group>
    <div class="pr-go">
      <button class="pill main" disabled={!g.name.trim() || busy} onClick={save}>Save changes</button>
      <button class="pill" disabled={busy} onClick={() => { setForm({ guide: g.id, learn: guide.auto_learn }); promoPick.set("new"); }}>Use guide</button>
      {saved && <span class="sub" role="status">Saved</span>}
      <span class="grow" />
      {confirm && <button class="linkish" onClick={() => ask(false)}>Cancel</button>}
      <button class="pill" disabled={busy} onClick={() => confirm ? remove() : ask(true)}>{confirm ? "Confirm delete" : "Delete guide"}</button>
    </div>
    <Group title="References">
      <div class="pr-refs">
        {g.references?.length ? g.references.map(ref => {
          const url = ref.url || "", label = ref.label || baseName(ref.path || "") || url;
          return /^https?:\/\//i.test(url) ? <a class="pr-chip" href={url} title={url} target="_blank" rel="noreferrer"><span>{label}</span></a>
            : <span class="pr-chip" title={ref.path}><span>{label}</span></span>;
        }) : <span class="sub">No references yet.</span>}
      </div>
    </Group>
    <Group title="Recent lessons">
      {g.recent_lessons?.length ? g.recent_lessons.map(line => <SettingsRow title={line} />)
        : <SettingsRow title="New lessons will appear here after a short is made." />}
    </Group>
  </>;
}

export function Guides() {
  const { items, busy, error, loading } = guides.use();
  const [selected, select] = useState<string | null>(form.get().guide || null);
  const current = selected === "" ? null : items.find(g => g.id === selected) || items[0];
  return <div class="pr-new">
    <div class="pr-title"><h2>Style guides</h2>
      {items.length > 0 && <div class="act">
        <select class="r-sel" aria-label="Style guide" value={current?.id || ""} onChange={e => select(e.currentTarget.value)}>
          {!current && <option value="">New guide</option>}
          {items.map(g => <option value={g.id}>{g.name}</option>)}
        </select>
        {current && <button class="pill" onClick={() => select("")}>New guide</button>}
      </div>}
    </div>
    {error && <p class="sub warn" role="alert">{error}</p>}
    {current ? <Editor key={current.id} guide={current} done={select} busy={busy} /> :
      loading ? <p class="sub">Loading guides…</p> : <CreateGuide done={select} busy={busy} />}
  </div>;
}
