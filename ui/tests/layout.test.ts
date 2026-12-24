import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

/** The rules at the top of a stylesheet as [what they are for, what is in them]. */
function rules(css: string): [string, string][] {
  const out: [string, string][] = [], text = css.replace(/\/\*[\s\S]*?\*\//g, "");
  for (let i = 0, open = text.indexOf("{"); open >= 0; open = text.indexOf("{", i)) {
    let end = open + 1;
    for (let deep = 1; deep; end++) deep += text[end] === "{" ? 1 : text[end] === "}" ? -1 : 0;
    out.push([text.slice(i, open).trim(), text.slice(open + 1, end - 1)]);
    i = end;
  }
  return out;
}

test("the desktop layout never reaches a phone or a narrow window: all of it is behind html.desk", () => {
  const open: string[] = [];
  const look = ([what, inside]: [string, string]) => {
    if (what.startsWith("@")) rules(inside).forEach(look);
    else if (!/^(:root|html|:where\(html)[^ ,]*\.desk\b[^ ,]*$/.test(what)) open.push(what);
  };
  const all = rules(readFileSync("ui/src/layout.css", "utf8"));
  assert.ok(all.length > 4);
  all.forEach(look);
  assert.deepEqual(open, []);
});

test("the page asks before its first paint what CompactNav asks afterwards", () => {
  const first = readFileSync("ui/index.html", "utf8").match(/classList\.toggle\("desk", (.*)\);<\/script>/)?.[1];
  const later = readFileSync("ui/src/sidebar/CompactNav.tsx", "utf8").match(/const roomy = \(\) => ([\s\S]*?);\n/)?.[1];
  const same = (s?: string) => s?.replace("document.body.offsetWidth", "innerWidth").replace(/\s+/g, " ");
  assert.ok(first);
  assert.equal(same(later), same(first));
});
