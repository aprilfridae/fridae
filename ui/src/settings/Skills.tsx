import { Fold } from "./Fold";
/* Settings, Skills: import/tidy actions, overlapping skill/note decision cards, and searchable skills library. */
import type { ComponentChildren } from "preact";
import { useEffect, useLayoutEffect, useState } from "preact/hooks";
import { useStore } from "../store";
import { ago } from "../util";
import { Group } from "../ui/Group";
import { SettingsRow } from "../ui/SettingsRow";
import { SearchBar } from "../sidebar/SearchBar";
import { Pin, ScriptsMark } from "../ui/icons";
import { shown } from "./state";
import { SK_APPLIES, SK_OWNER, changed, sk, skAcceptAll, skCheckNotes, skDecide, skFrom, skHeadline, skHome, skImport, skLabels, skOpen, skPinned, skSideInfo, skSortedClose, skSortedShown } from "./skills-data";

function Side(p: { tag: string; name: string; who?: string; desc?: string; where?: string; whereTitle?: string; scripts?: boolean; children?: ComponentChildren }) {
  return (
    <div class="sk-side">
      {p.scripts && <p class="sk-scripts" title="This skill carries programs an AI may run on this computer. Read them before you keep it.">{ScriptsMark}<span>Includes scripts that can run on this computer</span></p>}
      <em>{p.tag}</em><b>{p.name || "Untitled"}</b>
      {p.who && <p class="sk-who">{p.who}</p>}{p.desc && <p class="sk-desc">{p.desc}</p>}{p.where && <code title={p.whereTitle || p.where}>{p.where}</code>}
      {p.children}
    </div>
  );
}
const when = (made: any) => { const t = made ? Date.parse(made) : NaN; return isNaN(t) ? "" : ago(t / 1000); };

function DecisionCard({ d, said }: { d: any; said?: string }) {
  const note = d.kind === "note", a = note ? null : skSideInfo(d, "a"), b = note ? null : skSideInfo(d, "b");
  const app = !note && a.owner === "app", labels = skLabels(d, a), rec = d.recommendation || null;
  const canMerge = !app && typeof rec?.merged === "string" && !!rec.merged.trim();
  const from = note ? "" : skFrom(d.source), lines = d.lines || {};
  const who = (x: any, extra: string) => [SK_OWNER[x.owner] || x.owner, extra, x.licence ? "licence " + x.licence : ""].filter(Boolean).join(" · ");
  const pick = rec?.choice && labels[rec.choice] && !(app && rec.choice !== "keep") && (rec.choice !== "merge" || canMerge) ? rec.choice : "";
  return (
    <div class={"ask rv-item sk-dec enter" + (said ? " done" : "")} data-id={d.id}>
      <div class="meta">{[note ? "Note" : "Skill", when(d.made)].filter(Boolean).join("  ·  ")}</div>
      <h4>{skHeadline(d)}</h4>
      <div class="sk-sides">
        {note ? <><Side tag="First" name={d.a} desc={lines.a || ""} where={skHome(d.a_dir)} whereTitle={d.a_dir} /><Side tag="Second" name={d.b} desc={lines.b || ""} where={skHome(d.b_dir)} whereTitle={d.b_dir} /></>
          : <><Side tag="In use" name={d.a} who={who(a, a.origin === "project" ? "this project's" : "")} desc={a.description} where={a.source || skHome(d.a_dir)} whereTitle={[a.source, d.a_dir].filter(Boolean).join("\n")} scripts={a.scripts} />
            <Side tag="New" name={d.b} who={who(b, from ? "from " + from : "")} desc={b.description} where={b.source || skHome(d.source || d.b_dir)} whereTitle={[b.source, d.source || d.b_dir].filter(Boolean).join("\n")} scripts={b.scripts} /></>}
      </div>
      {!rec ? <div class="plain-words sk-rec none"><b>No suggestion yet</b><p>Connect an AI in Settings › AIs for suggestions, or choose a version yourself.</p><small class="sk-by"></small></div>
        : <div class={"plain-words sk-rec" + (pick ? "" : " none")}><b>{pick ? "Suggested: " + labels[pick] : "No clear pick"}</b>{rec.why && <p>{rec.why}</p>}<small class="sk-by">{rec.by ? "by " + rec.by : ""}</small></div>}
      {canMerge && <details class="moreinfo sk-merged"><summary>See the merged version</summary><pre>{rec.merged}</pre></details>}
      <div class="act">
        {["keep", "replace", "merge", "keep_both"].filter((c) => !(app && (c === "replace" || c === "merge")) && !(c === "merge" && !canMerge)).map((c) => (
          <button class={"pill" + (c === pick ? " main" : "")} disabled={sk.busy} title={c === pick ? "The suggestion" : undefined} onClick={() => skDecide(d, c)}>{labels[c]}</button>
        ))}
      </div>
      <p class="sub sk-own" hidden={!app}>This is one of fridae's own skills, so it stays as it is: keep it, or keep both.</p>
      <p class="rv-err">{sk.cardErr.get(d.id) || ""}</p>
      <div class="rv-said">{said || ""}</div>
    </div>
  );
}

function Library() {
  const [open, setOpen] = useState(() => { try { return localStorage.getItem("skills-shown") !== "0"; } catch { return true; } });
  const [filter, setFilter] = useState("");
  const navigation = useStore(s => s.settings);
  // Reveal search results for this visit. Only Show/Hide changes the user's preference.
  useLayoutEffect(() => {
    if (navigation.target === "set-your-skills") setOpen(true);
  }, [navigation]);
  const fold = () => { try { localStorage.setItem("skills-shown", open ? "0" : "1"); } catch {} setOpen(!open); };
  const all: any[] = sk.data ? (sk.data.skills || []).slice().sort((x: any, y: any) => (+skPinned(y) - +skPinned(x)) || (x.name || x.id || "").localeCompare(y.name || y.id || "")) : [];
  const words = filter.trim().toLowerCase().split(/\s+/).filter(Boolean);
  const hay = (s: any) => [s.name, s.id, s.description, SK_OWNER[s.owner], s.owner, SK_APPLIES[s.applies], skPinned(s) ? "pinned" : "", (s.examples || []).join(" ")].join(" ").toLowerCase();
  const list = words.length ? all.filter((s) => { const h = hay(s); return words.every((w) => h.includes(w)); }) : all;
  return (
    <Group id="set-your-skills" find="library pinned" titleCls="sk-h" title={<>Your skills <span id="sk-n">{sk.data ? (list.length === all.length ? String(all.length) : `${list.length} of ${all.length}`) : ""}</span></>}
      act={<button class="pill sm" id="sk-fold" aria-expanded={open} aria-controls="sk-body" onClick={fold}>{open ? "Hide" : "Show"}</button>} boxId="sk-body" boxHidden={!open}>
      <div class="sb-morph sk-search-wrap">
        <SearchBar id="sk-filter" label="Filter your skills" placeholder="Search skills" value={filter} onValue={setFilter} />
      </div>
      <div id="sk-list">
        {!sk.data ? <p class="sub">Loading...</p>
          : !list.length ? <p class="sub">{all.length ? `No skill matches “${words.join(" ")}”.` : "No skills yet."}</p>
          : list.map((s) => {
            const meta = [SK_OWNER[s.owner] || s.owner, SK_APPLIES[s.applies] || ""].filter(Boolean).join(" · ");
            return (
              <Fold key={s.id || s.name} cls="sf-skill" hint={meta}
                title={<>{s.name || s.id}{skPinned(s) && <span class="sk-pin" role="img" aria-label="Pinned" title="Pinned in every AI’s instructions">{Pin}</span>}</>}>
                <p>{s.description || s.name || s.id}</p>
              </Fold>);
          })}
      </div>
    </Group>
  );
}

function Decisions() {
  const open = skOpen(), n = open.length;
  return (
    <section class="st-sec" id="sk-dec-wrap" hidden={!(n + sk.done.size)}>
      <div class="st-sec-head"><h2 class="sk-h">Needs your decision <span id="sk-dec-n">{n ? String(n) : ""}</span></h2><div class="st-sec-act">
        <button class="pill sm" id="sk-all" hidden={n < 2} disabled={sk.busy} title={open.some((d) => d.recommendation?.choice) ? "Take every suggestion; those without one stay here" : "No suggestions yet"} onClick={skAcceptAll}>Accept all recommendations</button></div></div>
      <p class="sub sk-err" id="sk-all-err" role="status">{sk.allErr}</p>
      <div class="rv-list sk-decs" id="sk-decs">
        {open.map((d) => <DecisionCard key={d.id} d={d} />)}
        {[...sk.done].map(([id, x]) => <DecisionCard key={id} d={x.d} said={x.said} />)}
      </div>
    </section>
  );
}

export function Skills() {
  changed.use();
  useEffect(() => { if (sk.sorted && shown("skills")) skSortedShown(); });
  return (
    <>
      {sk.sorted && <div class="notice sk-sorted" id="sk-sorted" role="status"><span style={{ flex: 1 }}>{sk.sorted}</span><button class="pill sm" onClick={skSortedClose}>Got it</button></div>}
      {sk.left.length > 0 && (
        <div class="notice sk-left" id="sk-left" role="status">
          <div style={{ flex: 1 }}>
            <p>{sk.left.length === 1 ? "1 item could not be moved into Knowledge and is still where it was." : `${sk.left.length} items could not be moved into Knowledge and are still where they were.`} fridae tries again each time it starts; nothing was lost.</p>
            <ul class="sk-left-list">{sk.left.map((x) => <li key={x.path}><code>{x.path}</code>{x.reason ? <span class="sub"> · {x.reason}</span> : null}</li>)}</ul>
          </div>
        </div>
      )}
      <Decisions />
      <Library />
      <div class="sg">
        <Fold title="Import skills and check notes" id="set-import">
          <div class="sg">
            <SettingsRow id="set-sk-import" title="Import skills" desc="Scan Claude Code, Codex, Cursor, OpenCode, and Gemini folders for new skills."
              ctl={<button class="pill sm" id="sk-import" disabled={sk.importing} onClick={skImport}>Import now</button>}>
              <p class="sr-status" id="sk-import-note" role="status">{sk.importNote}</p>
            </SettingsRow>
            <SettingsRow id="set-sk-notes" title="Check notes" desc="Find duplicate or conflicting notes across your library."
              ctl={<button class="pill sm" id="sk-notes" disabled={sk.checking} onClick={skCheckNotes}>Check now</button>} after={<p class="sub sk-err" id="sk-err" role="status">{sk.err}</p>}>
              <p class="sr-status" id="sk-notes-note" role="status">{sk.notesNote}</p>
            </SettingsRow>
          </div>
        </Fold>
      </div>
    </>
  );
}
