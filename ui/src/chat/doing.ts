/* What a working chat is doing, in plain words: for the line under the conversation, the message box and the sidebar.
   `now` is the one thing going on, `last` the end of what the step before printed, and `sum` what the turn has done so
   far, in a few words. It is never a list of steps: that fills the page and says less. */
import { tlOf, type Row } from "./chatStore";

export type Step = { t: string; d: string; say?: string; call: string; out: string; over?: boolean; bad?: boolean; app?: boolean };
export type Doing = { key: string; now: string; last: string; tip: string };

const fileOf = (path: string) => path.trim().replace(/[\\/]+$/, "").split(/[\\/]/).pop() || path;
const short = (s: string, most = 64) => { const t = s.replace(/\s+/g, " ").trim(); return t.length > most ? t.slice(0, most - 1).trimEnd() + "…" : t; };
const quoted = (s: string) => `“${short(s, 40)}”`;
export const siteOf = (url: string) => { try { return new URL(url).hostname.replace(/^www\./, "") || url; } catch { return short(url, 40); } };

/** The program a command runs and what it is told to do ("cargo test"), without where it runs or what it sets first. */
export function commandOf(line: string): string {
  const parts = line.trim().split(/\n|&&|\|\||;/).map((x) => x.trim()).filter(Boolean);
  const main = parts.find((x) => !/^(cd|export|set|source|\.|echo|sleep|mkdir|#)(\s|$)/.test(x) && !/^\w+=\S*$/.test(x)) || parts[0] || "";
  const words = main.split(/\s+/).filter((w, i, all) => !(/^\w+=/.test(w) && all.slice(0, i).every((x) => /^\w+=/.test(x))));
  const name = fileOf((words[0] || "").replace(/^["'(]+|["')]+$/g, "")), what = words[1] || "";
  return /^[a-z][\w:-]*$/i.test(what) ? `${name} ${what}` : name;
}

const READ = /^Reading a (file|script)$/, CHANGE = /^(Editing|Writing) a (file|script)$/, RUN = /^Running a command$/;
const LOOK = /^(Searching files|Looking for files|Searching scripts|Finding a script|Searching the web|Reading a web page)$/;

/** One step in plain words. The AI's own are the best there are; else its kind and what it is about. */
export function stepWords(s: Step): string {
  const t = String(s.t || "").trim(), d = String(s.d || "").trim(), say = String(s.say || "").trim();
  if (say) return short(say, 90);
  if (!d) return t || "Working";
  if (READ.test(t)) return "Reading " + fileOf(d);
  if (CHANGE.test(t)) return `${t.split(" ")[0]} ${fileOf(d)}`;
  if (RUN.test(t)) return "Running " + (commandOf(d) || "a command");
  if (t === "Reading a web page") return "Reading " + siteOf(d);
  if (/^(Searching files|Searching scripts)$/.test(t)) return `Searching the files for ${quoted(d)}`;
  if (t === "Searching the web") return `Searching the web for ${quoted(d)}`;
  if (t === "Looking for files") return `Looking for files: ${short(d, 40)}`;
  return `${t}: ${short(d, 48)}`;
}

const lastLine = (out: string) => String(out || "").split(/\r?\n/).map((l) => l.trim()).filter(Boolean).pop() || "";

export function doingOf(p: any): Doing {
  const plain = (now: string): Doing => ({ key: now, now, last: "", tip: now });
  let row = p?.turn as Row | null;
  // a message was just steered in: the step that runs is in the row above it
  if (row && p.id && !row.parts.length) row = turnRows(p).at(-2) || row;
  const last = row?.parts[row.parts.length - 1], above = row !== p?.turn;
  if (p?.now && p.now === p.startLabel) return plain(p.now);
  if (p?.asking) return plain("Waiting for your answer");
  if (last?.k === "steps" && (last.live || above) && last.list.length) {
    const all = last.list as Step[], end = all[all.length - 1];
    const tip = [stepWords(end), end.d].filter((x, i, xs) => x && xs.indexOf(x) === i).join("\n");
    // Steps may run side by side: the newest one still going is what it is doing now.
    // (An older app says nothing of a step that printed nothing: one from before the last known end is over too.)
    const from = p.saysEnd ? 0 : all.map((s) => !!s.over).lastIndexOf(true) + 1;
    const open = all.filter((s, i) => i >= from && s.call && !s.over && !s.app);
    if (open.length || !end.call || end.app) {
      const s = open[open.length - 1] || end;
      // (an AI that never says when a step is over would have them add up)
      const more = p.saysEnd || all.some((x) => x.over) ? open.length - 1 : 0;
      return { key: s.call || "n" + all.length, now: stepWords(s) + (more > 0 ? `, and ${more} more` : ""), last: "", tip };
    }
    return { key: "over" + end.call, now: end.bad ? "Looking into an error" : "Going over the result", last: short(lastLine(end.out), 90), tip };
  }
  // `p.now` can still name the step before: what came after it is what counts
  if (last && !above && (last.k === "prose" || last.k === "thinking" || last.k === "appgroup" || (last.k === "apptool" && last.status !== "running"))) return plain("Thinking");
  const now = p?.now;
  return plain(now && now !== "Working" && now !== "Writing" ? now : "Thinking");
}

const many = (n: number, one: string, more: string) => `${n} ${n === 1 ? one : more}`;
/** What the turn has done so far: "changed 3 files · read 12 · ran 5 commands". */
export function sumOf(rows: readonly Row[]): string {
  const read = new Set<string>(), changed = new Set<string>();
  let ran = 0, looked = 0;
  for (const r of rows) for (const pt of r.parts || []) if (pt.k === "steps") for (const s of pt.list as Step[]) {
    if (READ.test(s.t)) read.add(s.d || s.call);
    else if (CHANGE.test(s.t)) { if (!s.bad) changed.add(s.d || s.call); }
    else if (RUN.test(s.t)) ran++;
    else if (LOOK.test(s.t)) looked++;
  }
  const out: string[] = [];
  if (changed.size) out.push("changed " + many(changed.size, "file", "files"));
  if (read.size) out.push("read " + (changed.size ? String(read.size) : many(read.size, "file", "files")));
  if (ran) out.push("ran " + many(ran, "command", "commands"));
  if (looked) out.push(many(looked, "search", "searches"));
  return out.join(" · ");
}
/** The rows of the turn that runs now: a message steered into it splits it in two on the page. */
export function turnRows(p: any): Row[] {
  const out: Row[] = [], rows = tlOf(p).rows;
  for (let i = rows.length - 1; i >= 0; i--) {
    if (rows[i].k === "you" ? typeof rows[i].n === "number" : rows[i].k === "turn" && rows[i] !== p.turn && rows[i].over) break;
    if (rows[i].k === "turn") out.unshift(rows[i]);
  }
  return out;
}

/** When what it does now began, by this page's clock; 0 when the page came in the middle of it. */
export function sinceOf(p: any, d: Doing): number {
  const was = p.doing as { turn: number; key: string; at: number } | undefined;
  if (was && was.turn === p.since && was.key === d.key) return was.at;
  const at = was && was.turn === p.since ? Date.now() : Date.now() - (p.since || 0) < 4000 ? p.since : 0;
  p.doing = { turn: p.since, key: d.key, at };
  return at;
}
