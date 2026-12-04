/* The cards under "Needs your decision" on Settings, Skills: two skills (or two notes) that cover the same thing. */
import type { ComponentChildren } from "preact";
import { ago } from "../util";
import { ScriptsMark } from "../ui/icons";
import { SK_OWNER, sk, skDecide, skFrom, skHeadline, skHome, skLabels, skSideInfo } from "./skills-data";

/* one side of a decision: whether it has scripts (first: code that would run on this computer), in use or new, its
   name, whose it is and where it came from, what it does, its folder */
export function Side(p: { tag: string; name: string; who?: string; desc?: string; where?: string; whereTitle?: string; scripts?: boolean; children?: ComponentChildren }) {
  return (
    <div class="sk-side">
      {p.scripts && <p class="sk-scripts" title="This skill carries programs an AI may run on this computer. Read them before you keep it.">{ScriptsMark}<span>Has scripts: runs on your Mac</span></p>}
      <em>{p.tag}</em><b>{p.name || "Untitled"}</b>
      {p.who && <p class="sk-who">{p.who}</p>}{p.desc && <p class="sk-desc">{p.desc}</p>}{p.where && <code title={p.whereTitle || p.where}>{p.where}</code>}
      {p.children}
    </div>
  );
}
const when = (made: any) => { const t = made ? Date.parse(made) : NaN; return isNaN(t) ? "" : ago(t / 1000); };

export function DecisionCard({ d, said }: { d: any; said?: string }) {
  const note = d.kind === "note", a = note ? null : skSideInfo(d, "a"), b = note ? null : skSideInfo(d, "b");
  const app = !note && a.owner === "app", labels = skLabels(d, a), rec = d.recommendation || null;
  const canMerge = !app && !!(rec && typeof rec.merged === "string" && rec.merged.trim());
  const from = note ? "" : skFrom(d.source), lines = d.lines || {};
  const who = (x: any, extra: string) => [SK_OWNER[x.owner] || x.owner, extra, x.licence ? "licence " + x.licence : ""].filter(Boolean).join(" · ");
  /* the suggestion, in the plain-words box Review uses */
  const pick = rec && rec.choice && labels[rec.choice] && !(app && rec.choice !== "keep") && (rec.choice !== "merge" || canMerge) ? rec.choice : "";
  return (
    <div class={"ask rv-item sk-dec enter" + (said ? " done" : "")} data-id={d.id}>
      <div class="meta">{[note ? "Note" : "Skill", when(d.made)].filter(Boolean).join("  ·  ")}</div>
      <h4>{skHeadline(d)}</h4>
      <div class="sk-sides">
        {note ? <><Side tag="First" name={d.a} desc={lines.a || ""} where={skHome(d.a_dir)} whereTitle={d.a_dir} /><Side tag="Second" name={d.b} desc={lines.b || ""} where={skHome(d.b_dir)} whereTitle={d.b_dir} /></>
          : <><Side tag="In use" name={d.a} who={who(a, a.origin === "project" ? "this project's" : "")} desc={a.description} where={a.source || skHome(d.a_dir)} whereTitle={[a.source, d.a_dir].filter(Boolean).join("\n")} scripts={a.scripts} />
            <Side tag="New" name={d.b} who={who(b, from ? "from " + from : "")} desc={b.description} where={b.source || skHome(d.source || d.b_dir)} whereTitle={[b.source, d.source || d.b_dir].filter(Boolean).join("\n")} scripts={b.scripts} /></>}
      </div>
      {!rec ? <div class="plain-words sk-rec none"><b>No suggestion yet</b><p>A cheap AI reads both and suggests one when one is connected (Settings, Connections). You can decide without it.</p><small class="sk-by"></small></div>
        : <div class={"plain-words sk-rec" + (pick ? "" : " none")}><b>{pick ? "Suggested: " + labels[pick] : "No clear pick"}</b>{rec.why && <p>{rec.why}</p>}<small class="sk-by">{rec.by ? "by " + rec.by : ""}</small></div>}
      {canMerge && <details class="moreinfo sk-merged"><summary>See the merged version</summary><pre>{rec.merged}</pre></details>}
      <div class="act">
        {["keep", "replace", "merge", "keep_both"].filter((c) => !(app && (c === "replace" || c === "merge")) && !(c === "merge" && !canMerge)).map((c) => (
          <button class={"pill" + (c === pick ? " main" : "")} disabled={sk.busy} title={c === pick ? "The suggestion" : undefined} onClick={() => skDecide(d, c)}>{labels[c]}</button>
        ))}
      </div>
      <p class="sub sk-own" hidden={!app}>This is one of Fridae's own skills, so it stays as it is: keep it, or keep both.</p>
      <p class="rv-err">{sk.cardErr.get(d.id) || ""}</p>
      <div class="rv-said">{said || ""}</div>
    </div>
  );
}
