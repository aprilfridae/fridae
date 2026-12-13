import { test } from "node:test";
import assert from "node:assert/strict";
import { md } from "../src/chat/md";
import { previewDocument, standaloneHtml, viewportLayout } from "../src/chat/htmlDocument";

test("only completed HTML fences opt into a preview, with source still escaped", () => {
  const snippet = "\x60\x60\x60html\n<button>Count</button>";
  assert.doesNotMatch(md(snippet), /data-preview/);
  assert.doesNotMatch(md(snippet.replace("html", "xml") + "\n\x60\x60\x60"), /data-preview/);
  const html = md("Result\n\n" + snippet + "\n\x60\x60\x60");
  assert.match(html, /data-preview/);
  assert.doesNotMatch(html, /<button>/);
  assert.match(md(snippet + "\n\x60\x60\x60"), /data-preview/);
});

test("standalone documents exclude mixed prose and unfinished documents", () => {
  assert.ok(standaloneHtml(" <!DOCTYPE html>\n<html lang='en'><body>Test</body></html>"));
  assert.ok(!standaloneHtml("see <html>text</html>"));
  assert.ok(!standaloneHtml("<html>text"));
});

test("the restrictive policy precedes any document script", () => {
  const s = previewDocument("<!doctype html><script>run()</script>");
  assert.match(s, /default-src 'none'/);
  assert.ok(s.indexOf("Content-Security-Policy") < s.indexOf("run()"));
  assert.equal(s.match(/<!doctype html>/gi)?.length, 1);
});

test("viewport-dependent layouts have a stable frame height", () => {
  for (const style of ["height:100vh", "min-height: 100dvh", "position: fixed", "height:100%"]) {
    assert.ok(viewportLayout("<style>body{" + style + "}</style>"));
  }
  assert.ok(!viewportLayout('<div style="height:200px"></div>'));
});
