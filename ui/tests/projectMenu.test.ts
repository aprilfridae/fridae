import { test } from "node:test";
import assert from "node:assert/strict";
import { h, render } from "preact";
import { ProjectBar } from "../src/sidebar/ProjectBar.tsx";
import { ALL_PROJECTS, openSidebarTray, setProjectScope } from "../src/sidebar/scope.ts";
import { store } from "../src/store.ts";

/** As much of a page as Preact needs to draw the real menu. */
class Node {
  nodeType = 1; childNodes: Node[] = []; attributes: any[] = []; style: any = {}; parentNode: Node | null = null; data = ""; at: Record<string, string> = {};
  constructor(public localName = "", public namespaceURI = "http://www.w3.org/1999/xhtml") {}
  get ownerDocument() { return page; }
  get firstChild() { return this.childNodes[0] || null; }
  get nextSibling() { const all = this.parentNode?.childNodes || []; return all[all.indexOf(this) + 1] || null; }
  insertBefore(n: Node, before: Node | null) {
    n.remove(); n.parentNode = this;
    this.childNodes.splice(before ? this.childNodes.indexOf(before) : this.childNodes.length, 0, n);
    return n;
  }
  remove() { const all = this.parentNode?.childNodes; if (all) all.splice(all.indexOf(this), 1); this.parentNode = null; }
  setAttribute(k: string, v: unknown) { this.at[k] = String(v); }
  removeAttribute(k: string) { delete this.at[k]; }
  closest() { return null; }
  addEventListener() {}
  removeEventListener() {}
  contains() { return true; }
  querySelector() { return null; }
  get text(): string { return this.data + this.childNodes.map((c) => c.text).join(""); }
  all(is: (n: Node) => boolean): Node[] { return this.childNodes.flatMap((c) => [...(is(c) ? [c] : []), ...c.all(is)]); }
}
const page = {
  createElementNS: (ns: string, name: string) => new Node(name, ns),
  createTextNode: (text: string) => Object.assign(new Node(), { nodeType: 3, data: String(text) }),
};
const deaf = { addEventListener() {}, removeEventListener() {} };
Object.assign(document, page, deaf);
Object.assign(window, deaf);
Object.assign(globalThis, { requestAnimationFrame: () => 0, cancelAnimationFrame: () => {}, innerHeight: 844, matchMedia: () => ({ matches: true, ...deaf }), IntersectionObserver: class { observe() {} disconnect() {} }, ResizeObserver: class { observe() {} disconnect() {} } });

const projects = [{ path: "/work/tide", name: "Tidewater" }, { path: "/work/isles", name: "Lantern Isles" }];
const cls = (n: Node) => (n.at.class || "").split(" ");
const icons = (n: Node) => n.all((c) => c.localName === "svg").length;

function menu(scope: string) {
  store.set({ projects, review: { "/work/isles": { key: "isles", needs: [{ id: "a", title: "Try the shop menu" }] } } as any });
  setProjectScope(scope);
  openSidebarTray("projects");
  const root = new Node("div");
  render(h(ProjectBar, null), root as any);
  try {
    const all = root.all((n) => n.at.id === "t3-all-projs")[0];
    const rows = root.all((n) => cls(n).includes("pm-row-wrap")).map((row) => {
      const main = row.all((n) => cls(n).includes("pm-row"))[0];
      const [, name, ...beside] = main.childNodes.filter((n) => n.nodeType === 1);
      return { name: name.text, beside: beside.map((n) => n.text || "a mark"), highlighted: cls(row).includes("on"), selected: main.at["aria-selected"] };
    });
    return { all, rows };
  } finally { render(null, root as any); }
}

test("the current project is highlighted in the switcher, with no tick and no count of what waits in it", () => {
  assert.deepEqual(menu("lantern isles").rows, [
    { name: "Tidewater", beside: [], highlighted: false, selected: "false" },
    { name: "Lantern Isles", beside: [], highlighted: true, selected: "true" },
  ]);
});

test("All projects is highlighted when it is picked, with no tick either", () => {
  const { all } = menu(ALL_PROJECTS);
  assert.ok(cls(all).includes("on"));
  assert.equal(icons(all), 1, "only its folder");
});

function phoneBar(up?: (search: any) => any) {
  const root = new Node("div"), named = ["ph-drop", "sb-tray-wrap", "sb-bar", "tools"];
  render(h(ProjectBar, { up }), root as any);
  try {
    return {
      order: root.all((n) => cls(n).some((c) => named.includes(c))).map((n) => cls(n)[0]),
      asks: root.all((n) => n.at.id === "t3-new-chat").length,
      picks: root.all((n) => cls(n).includes("nc-proj-pill")).map((n) => n.text.replace(/^[A-Z]{2}(?=[A-Z])/, "")),
    };
  } finally { render(null, root as any); }
}

test("on a phone the projects drop down over the screen instead of growing out of the search, and New chat is the bar's own button", () => {
  store.set({ projects } as any); setProjectScope(ALL_PROJECTS); openSidebarTray("projects");
  assert.deepEqual(phoneBar(), { order: ["sb-bar", "sb-tray-wrap"], asks: 1, picks: [] });
  assert.deepEqual(phoneBar((search) => search), { order: ["ph-drop", "sb-bar"], asks: 0, picks: [] });
});

test("New chat can ask for a project in places without the search, such as the map", () => {
  store.set({ projects } as any); setProjectScope(ALL_PROJECTS); openSidebarTray("newchat");
  assert.deepEqual(phoneBar(() => h("div", { class: "tools" })), { order: ["ph-drop", "tools"], asks: 0, picks: ["Tidewater", "Lantern Isles"] });
});
