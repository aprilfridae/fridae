/* Which Bots may use an app, and how far. Nobody has any by itself. */
import type { BotRow, May } from "./model";

const HOW: ["" | "look" | "act", string][] = [["", "No"], ["look", "Look"], ["act", "Look and act"]];
export function Who({ bots, may, asked, onPick }: { bots: BotRow[]; may: May; asked?: string; onPick(may: May): void }) {
  if (!bots.length) return <p class="sub">You have no Bots yet. Once you have, pick here which of them may use it.</p>;
  const pick = (id: string, how: "" | "look" | "act") => { const next = { ...may }; if (how) next[id] = how; else delete next[id]; onPick(next); };
  return <>
    <ul class="ba-who">{bots.map((b) => <li key={b.id}>
      <label for={"ba-may-" + b.id}><b>{b.name}</b>{b.id === asked ? <small>Asked for it</small> : b.project && !b.name.toLowerCase().startsWith(b.project.toLowerCase()) && <small>{b.project}</small>}</label>
      <select id={"ba-may-" + b.id} class="r-sel" value={may[b.id] || ""} onChange={(e) => pick(b.id, e.currentTarget.value as "" | "look" | "act")}>{HOW.map(([v, words]) => <option key={v} value={v}>{words}</option>)}</select>
    </li>)}</ul>
    <p class="ba-rule">{Object.values(may).includes("act") ? "It asks you in its chat each time before it sends, posts, shares, pays or deletes. Other changes, such as moving an event, it makes by itself." : "A Bot that may look can't change or send anything."}</p>
  </>;
}
