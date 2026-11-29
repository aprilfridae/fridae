/* A file's changes as the app sends them (/api/changes: its unified diff from the first "@@" on) made into lines to
   draw: each with its number in the old file and the new, in one column (stacked) or side by side (split). */

export type Line = { t: " " | "-" | "+" | "@" | "\\"; text: string; old?: number; neu?: number };
export type Pair = { l: Line | null; r: Line | null; hunk?: string };

export function parse(diff: string): Line[] {
  const out: Line[] = [];
  let o = 0, n = 0;
  for (const raw of (diff || "").split("\n")) {
    const h = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@ ?(.*)$/.exec(raw);
    if (h) { o = +h[1]; n = +h[2]; out.push({ t: "@", text: h[3] || "" }); continue; }
    const c = raw[0];
    if (c === "+") out.push({ t: "+", text: raw.slice(1), neu: n++ });
    else if (c === "-") out.push({ t: "-", text: raw.slice(1), old: o++ });
    else if (c === "\\") out.push({ t: "\\", text: raw.slice(1).trim() });
    else if (c === " " ) out.push({ t: " ", text: raw.slice(1), old: o++, neu: n++ });
    else if (raw === "" && out.length) continue;   /* the end of the text */
  }
  return out;
}

/* side by side: a run of removed lines beside the run of added lines that follows it, row by row */
export function pairs(lines: Line[]): Pair[] {
  const out: Pair[] = [];
  for (let i = 0; i < lines.length; ) {
    const ln = lines[i];
    if (ln.t === "@") { out.push({ l: null, r: null, hunk: ln.text }); i++; continue; }
    if (ln.t === " " || ln.t === "\\") { out.push({ l: ln, r: ln }); i++; continue; }
    const del: Line[] = [], add: Line[] = [];
    while (i < lines.length && lines[i].t === "-") del.push(lines[i++]);
    while (i < lines.length && lines[i].t === "+") add.push(lines[i++]);
    for (let k = 0; k < Math.max(del.length, add.length); k++) out.push({ l: del[k] || null, r: add[k] || null });
  }
  return out;
}
