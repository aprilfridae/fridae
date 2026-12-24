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

test("in a Mac window the forward arrow ends as far from the edge as the close button starts", () => {
  const px = (file: string, find: RegExp) => {
    const at = readFileSync(file, "utf8").match(find)?.[1];
    assert.ok(at, `${file} no longer has ${find}`);
    return Number(at);
  };
  const close = px("app-rs/src/window.rs", /const X: f64 = ([\d.]+);/);
  const beside = px("ui/src/sidebar/sidebar.css", /\.side-top\.mac > \.sh-nav \{[^}]*padding-right: ([\d.]+)px/);
  const button = px("ui/src/sidebar/sidebar.css", /\.sh-btn \{[^}]*\bwidth: ([\d.]+)px/);
  const arrow = px("ui/src/sidebar/SideHead.tsx", /const Arrow = .*stroke\(([\d.]+), 16, 1\.5,/);
  const tip = ((12.5 + 1.5 / 2) / 16) * arrow; // where its point is on the 16 by 16 drawing, with half its line
  assert.ok(Math.abs(beside + (button - arrow) / 2 + arrow - tip - close) < 0.5);
});
