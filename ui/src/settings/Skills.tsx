/* Settings, Skills: import and tidy up, the decisions waiting for you (two skills or notes that cover the same thing,
   and vault files that clash with yours), and your library. */
import { useEffect, useState } from "preact/hooks";
import { Group } from "../ui/Group";
import { SettingsRow } from "../ui/SettingsRow";
import { Lens, Pin } from "../ui/icons";
import { DecisionCard } from "./Cards";
import { shown } from "./state";
import { SK_APPLIES, SK_OWNER, changed, sk, skAcceptAll, skCheckNotes, skImport, skOpen, skPinned, skSortedClose, skSortedShown } from "./skills-data";

/* Your skills opens by default so Settings > Skills immediately shows your library; fold preference persists. */
function Library() {
  const [open, setOpen] = useState(() => { try { return localStorage.getItem("skills-shown") !== "0"; } catch (e) { return true; } });
  const [filter, setFilter] = useState("");
  const fold = () => { try { localStorage.setItem("skills-shown", open ? "0" : "1"); } catch (e) {} setOpen(!open); };
  const all: any[] = sk.data ? (sk.data.skills || []).slice().sort((x: any, y: any) => (+skPinned(y) - +skPinned(x)) || (x.name || x.id || "").localeCompare(y.name || y.id || "")) : [];
  const words = filter.trim().toLowerCase().split(/\s+/).filter(Boolean);
  const hay = (s: any) => [s.name, s.id, s.description, SK_OWNER[s.owner], s.owner, SK_APPLIES[s.applies], skPinned(s) ? "pinned" : "", (s.examples || []).join(" ")].join(" ").toLowerCase();
  const list = words.length ? all.filter((s) => { const h = hay(s); return words.every((w) => h.includes(w)); }) : all;
  return (
    <Group id="set-your-skills" find="library pinned" titleCls="sk-h" title={<>Your skills <span id="sk-n">{sk.data ? (list.length === all.length ? String(all.length) : list.length + " of " + all.length) : ""}</span></>}
      act={<button class="pill sm" id="sk-fold" aria-expanded={open} aria-controls="sk-body" onClick={fold}>{open ? "Hide" : "Show"}</button>} boxId="sk-body" boxHidden={!open}>
      <div class="sk-search-wrap">
        <span class="sk-search-ico" aria-hidden="true">{Lens}</span>
        <input type="search" id="sk-filter" value={filter} onInput={(e) => setFilter((e.target as HTMLInputElement).value)} placeholder="Search skills by name, scope, or keyword…" autocomplete="off" spellcheck={false} aria-label="Filter your skills" />
      </div>
      <div class="sk-grid" id="sk-list">
        {!sk.data ? <p class="sub">Loading...</p>
          : !list.length ? <p class="sub">{all.length ? "No skill matches “" + words.join(" ") + "”." : "No skills yet."}</p>
          : list.map((s) => {
            const meta = [SK_OWNER[s.owner] || s.owner, SK_APPLIES[s.applies] || ""].filter(Boolean).join(" · ");
            return (
              <div class="sk-card" key={s.id || s.name}>
                <div class="sk-card-top">
                  <b>{s.name || s.id}</b>
                  {skPinned(s) && <span class="sk-pin" title="Pinned in every AI's instructions">{Pin}</span>}
                  {meta && <span class="sk-badge">{meta}</span>}
                </div>
                {s.description ? <small title={s.description}>{s.description}</small> : null}
              </div>
            );
          })}
      </div>
    </Group>
  );
}
/* Needs your decision holds the decision cards and the clash cards: shown when either has a card, counting both.
   The open cards first (the first 20 clashes unless Show all was pressed), then the ones just decided, one line each. */
function Decisions() {
  const open = skOpen();
  const cards = open.length + sk.done.size, n = open.length;
  return (
    <section class="st-sec" id="sk-dec-wrap" hidden={!cards}>
      <div class="st-sec-head"><h2 class="sk-h">Needs your decision <span id="sk-dec-n">{n ? String(n) : ""}</span></h2><div class="st-sec-act">
        <button class="pill sm" id="sk-all" hidden={open.length < 2} disabled={sk.busy} title={open.some((d) => d.recommendation && d.recommendation.choice) ? "Take every suggestion; those without one stay here" : "No suggestions yet"} onClick={skAcceptAll}>Accept all recommendations</button></div></div>
      <p class="sub sk-err" id="sk-all-err" role="status">{sk.allErr}</p>
      <div class="rv-list sk-decs" id="sk-decs">
        {open.map((d) => <DecisionCard key={d.id} d={d} />)}
        {[...sk.done].map(([id, x]) => <DecisionCard key={id} d={x.d} said={x.said} />)}
      </div>
    </section>
  );
}
/* the one-time line saying how the skills and notes were sorted into categories, until it is closed */
function Sorted() {
  /* told to the app only once the Skills page is really in front (it is drawn, hidden, before that) */
  useEffect(() => { if (sk.sorted && shown("skills")) skSortedShown(); });
  if (!sk.sorted) return null;
  return <div class="notice sk-sorted" id="sk-sorted" role="status"><span style={{ flex: 1 }}>{sk.sorted}</span><button class="pill sm" onClick={skSortedClose}>Got it</button></div>;
}
/* what the move into Knowledge could not move, with where it still is: listed for as long as it stays there */
function LeftBehind() {
  if (!sk.left.length) return null;
  const n = sk.left.length;
  return (
    <div class="notice sk-left" id="sk-left" role="status">
      <div style={{ flex: 1 }}>
        <p>{n === 1 ? "1 item could not be moved into Knowledge and is still where it was." : n + " items could not be moved into Knowledge and are still where they were."} Fridae tries again each time it starts; nothing was lost.</p>
        <ul class="sk-left-list">{sk.left.map((x) => <li key={x.path}><code>{x.path}</code>{x.reason ? <span class="sub"> · {x.reason}</span> : null}</li>)}</ul>
      </div>
    </div>
  );
}
export function Skills() {
  changed.use();
  return (
    <>
      <Sorted />
      <LeftBehind />
      <Group id="set-import" title="Import and tidy up">
        <SettingsRow id="set-sk-import" title="Import skills" desc="Scan Claude Code, Codex, Cursor, OpenCode, and Gemini folders for new skills."
          ctl={<button class="pill sm" id="sk-import" disabled={sk.importing} onClick={skImport}>Import now</button>}>
          <p class="sr-status" id="sk-import-note" role="status">{sk.importNote}</p>
        </SettingsRow>
        <SettingsRow id="set-sk-notes" title="Check notes" desc="Find duplicate or conflicting notes across your library."
          ctl={<button class="pill sm" id="sk-notes" disabled={sk.checking} onClick={skCheckNotes}>Check now</button>} after={<p class="sub sk-err" id="sk-err" role="status">{sk.err}</p>}>
          <p class="sr-status" id="sk-notes-note" role="status">{sk.notesNote}</p>
        </SettingsRow>
      </Group>
      <Decisions />
      <Library />
    </>
  );
}
