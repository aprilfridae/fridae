/* What a request or a chat has used (money, tokens) is shown in Stats and nowhere else. These draw the real components
   with the amounts a Bot's server sends, and read everything a user could: text, tooltips and labels. */
import assert from "node:assert/strict";
import test from "node:test";
import { h, render } from "preact";
import { ContextTop } from "../src/chat/Context";
import { setChatHost } from "../src/chat/host";
import { Jobs } from "../src/manager/Jobs";
import { managers, onManagerEvent } from "../src/manager/model";

/* Just enough of a page for Preact to draw on. */
class El {
  nodeType: number; childNodes: El[] = []; parentNode: El | null = null; attrs: Record<string, string> = {}; style: any = { setProperty() {}, removeProperty() {} }; data = "";
  constructor(public localName: string, text?: string) { this.nodeType = text === undefined ? 1 : 3; if (text !== undefined) this.data = text; }
  namespaceURI = "http://www.w3.org/1999/xhtml";
  get firstChild() { return this.childNodes[0] || null; }
  get nextSibling() { const all = this.parentNode?.childNodes || []; return all[all.indexOf(this) + 1] || null; }
  get attributes() { return Object.entries(this.attrs).map(([name, value]) => ({ name, value })); }
  setAttribute(k: string, v: any) { this.attrs[k] = String(v); }
  removeAttribute(k: string) { delete this.attrs[k]; }
  addEventListener() {} removeEventListener() {}
  insertBefore(el: El, at: El | null) { el.remove(); const i = at ? this.childNodes.indexOf(at) : -1; this.childNodes.splice(i < 0 ? this.childNodes.length : i, 0, el); el.parentNode = this; return el; }
  appendChild(el: El) { return this.insertBefore(el, null); }
  removeChild(el: El) { this.childNodes = this.childNodes.filter((x) => x !== el); el.parentNode = null; return el; }
  remove() { this.parentNode?.removeChild(this); }
  querySelector() { return null; } querySelectorAll() { return []; } closest() { return null; } animate() {} focus() {}
  dataset: Record<string, string> = {}; offsetHeight = 0; offsetWidth = 0; offsetLeft = 0; offsetTop = 0; scrollHeight = 0; scrollTop = 0;
  getBoundingClientRect() { return { top: 0, bottom: 0, left: 0, right: 0, width: 0, height: 0 }; }
  contains(el: El): boolean { return el === this || this.childNodes.some((x) => x.contains(el)); }
}
Object.assign(document, {
  createElement: (n: string) => new El(n), createElementNS: (_: string, n: string) => new El(n), createTextNode: (t: string) => new El("#text", t),
});
Object.assign(globalThis, { ResizeObserver: class { observe() {} disconnect() {} }, requestAnimationFrame: (f: any) => setTimeout(f, 0), cancelAnimationFrame: clearTimeout });
const SAID = ["title", "aria-label", "aria-description", "alt", "placeholder"];
const words = (el: El): string => el.nodeType === 3 ? el.data
  : [...SAID.map((k) => el.attrs[k] ?? (el as any)[k === "aria-label" ? "ariaLabel" : k]).filter((x) => typeof x === "string"), ...el.childNodes.map(words)].filter(Boolean).join("\n");
const draw = async (what: any) => {
  const root = new El("div");
  render(what, root as any);
  await new Promise((r) => setTimeout(r, 60));
  const said = words(root);
  render(null, root as any);
  return said;
};
const USAGE = /\$|\breported\b|\bestimated\b|unpriced|price|API value|\bcost|no usage yet|\btokens over\b|\bRequest\b/i;

const total = (reported: number, estimated = 0, unknown = 0) => ({ turns: 3, reported, estimated, unknown });
const bill = (t: any) => ({ request: "r1", total: t, attempts: [t, t], starts: 2 });
/** A Bot's reply as its server sends it. */
const reply = (jobs: any[], requests = [{ id: "r1", at: 1_798_000_000, total: total(8.34), starts: 2, routine: "", run: "" }]) => ({
  project: "/p/a", id: "", on: true, by: "fridae", chat: "c-lead", name: "A Bot", bot: { name: "A Bot", state: "ready" }, ready: true, used: true, made: true, status: "", limits: { usd: 20, attempts: 0, minutes: 0 }, request: "r1", requests, jobs, asks: [],
});
const show = (jobs: any[], requests?: any[]) => {
  managers.set({});
  onManagerEvent({ project: "/p/a", manager: reply(jobs, requests) });
  return draw(h(Jobs, { chat: "c-lead" }));
};
const job = (id: string, title: string, state: string, t: any, more = {}) => ({ id, title, chat: "c-" + id, state, note: "", after: [], at: 1, cost: bill(t), ...more });

test("running jobs show their state and not what they or the request have used", async () => {
  const said = await show([
    job("j1", "Tide chart", "working", total(8.34)),
    job("j2", "Ferry times", "needs", total(0, 1.25), { note: "Which harbour?" }),
    job("j3", "Harbour map", "waiting", total(0, 0, 3)),
    job("j4", "Ticket page", "done", total(2, 0.5, 1)),
  ]);
  for (const kept of ["Jobs", "1 needs you · 1 working · 1 waiting", "Tide chart", "Ferry times", "Which harbour?", "Harbour map", "1 done"]) assert.ok(said.includes(kept), `${kept} stays:\n${said}`);
  assert.doesNotMatch(said, USAGE);
});

test("finished, failed and stopped jobs do not show it either", async () => {
  const done = await show([job("j1", "Tide chart", "done", total(8.34)), job("j2", "Ferry times", "done", total(0, 0.001))]);
  for (const kept of ["All done", "Tide chart", "Ferry times"]) assert.ok(done.includes(kept), `${kept} stays:\n${done}`);
  assert.doesNotMatch(done, USAGE);
  const over = await show([job("j1", "Tide chart", "failed", total(8.34)), job("j2", "Ferry times", "stopped", total(3))]);
  for (const kept of ["Tide chart", "Ferry times", "1 failed", "1 stopped"]) assert.ok(over.includes(kept), `${kept} stays:\n${over}`);
  assert.doesNotMatch(over, USAGE);
});

test("usage alone does not open an empty Jobs panel", async () => assert.equal(await show([]), ""));

test("the chat's context ring tells how full it is and not what the chat has used", async () => {
  setChatHost({ isHelper: () => false });
  const asked: string[] = [];
  globalThis.fetch = (async (url: any) => { asked.push(String(url)); return Response.json({ turns: 4, costed: 4, unreported: 0, input: 51000, output: 9000, cache_read: 700000, total: 760000, cost: 8.34 }); }) as any;
  const p = { id: "c1", started: true, ctx: { used: 50000, max: 200000, threshold: null, cache_until: null, at: 1 } };
  await draw(h(ContextTop, { p }));
  const said = await draw(h(ContextTop, { p }));
  for (const kept of ["Context: 25% used", "50,000 of 200,000 tokens", "Compact"]) assert.ok(said.includes(kept), `${kept} stays:\n${said}`);
  assert.doesNotMatch(said, /\$|This chat so far|760k|API prices|report/);
  assert.deepEqual(asked, [], "and does not ask for it");
});
