import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dipRound } from "../src/sidebar/NavDip.tsx";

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

test("the dip stands round the button in front, with its walls on whole pixels", () => {
  const walls = (mid: number, w: number) => { const d = dipRound(mid, w); return [d.x + 8, d.x + d.w - 8]; };
  assert.deepEqual(walls(39.875, 59.75), [18.5, 61.5]);                // four buttons in the usual sidebar
  for (const [mid, w] of [[39.875, 59.75], [99.6, 59.75], [22.3, 24.6], [160.2, 40]]) {
    const [left, right] = walls(mid, w);
    assert.ok(left % 1 === 0.5 && right % 1 === 0.5, "whole pixels");  // a 1px line drawn from its middle
    assert.ok(right - left >= 24 && Math.abs((left + right) / 2 - mid) <= 1, "round its button");
  }
  assert.equal(dipRound(12, 20).x, 0.5);                               // never past the window's edge
});
