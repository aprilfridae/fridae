/* A file's changes as the app sends them (/api/changes: its unified diff from the first "@@" on) made into lines to
   draw: each with its number in the old file and the new. */

export type Line = { t: " " | "-" | "+" | "@" | "\\"; text: string; old?: number; neu?: number };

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
