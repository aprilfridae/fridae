/* Mermaid code blocks in settled replies, drawn as diagrams. The renderer is pele (ui/vendor/pele), fetched as its own
   chunk the first time a reply holds a diagram. A reply that is still streaming keeps its code as code. */
import "./diagram.css";
import { zoom } from "../review/Lightbox";
import { relayout } from "./Timeline";
import { still } from "./PullBar";
import { copyText } from "./compose";

type Pele = typeof import("pele");
type Drawn = { node: SVGSVGElement; w: number; h: number } | { err: string };

const SVG = "http://www.w3.org/2000/svg", MOST = 48;
let lib: Pele | null = null, loading: Promise<Pele | null> | null = null, ids = 0, lastUrl = "";
const load = () => loading || (loading = import("pele").then((m) => (lib = m), () => { loading = null; return null; }));

// Re-rendering a reply rebuilds its HTML, so what was drawn, which view the user chose and what has already faded in
// are kept by the diagram's source text: the second paint is synchronous and the block keeps its height.
const drawn = new Map<string, Drawn>(), asCode = new Set<string>(), shown = new Set<string>();

const ICON = (d: string) => `<svg width="16" height="16" viewBox="0 0 16 16" fill="currentColor" aria-hidden="true"><path d="${d}"/></svg>`;
const I_CODE = ICON("M5.6 3.4 6.7 4.5 3.2 8l3.5 3.5-1.1 1.1L1 8ZM10.4 3.4 15 8l-4.6 4.6-1.1-1.1L12.8 8 9.3 4.5Z");
const I_DIAGRAM = ICON("M2.5 2h4a1 1 0 0 1 1 1v2a1 1 0 0 1-1 1H5.25v5.25H8.5V11a1 1 0 0 1 1-1h4a1 1 0 0 1 1 1v2a1 1 0 0 1-1 1h-4a1 1 0 0 1-1-1v-.25H4.75a1 1 0 0 1-1-1V6H2.5a1 1 0 0 1-1-1V3a1 1 0 0 1 1-1Z");
const I_COPY = ICON("M6.5 1.5h6A1.5 1.5 0 0 1 14 3v7.5a1.5 1.5 0 0 1-1.5 1.5h-6A1.5 1.5 0 0 1 5 10.5V3a1.5 1.5 0 0 1 1.5-1.5ZM2 5.5A1.5 1.5 0 0 1 3.5 4v8.5h7A1.5 1.5 0 0 1 9 14H3.5A1.5 1.5 0 0 1 2 12.5Z");
const I_DONE = ICON("M6.4 12.6 2.4 8.6l1.2-1.2 2.8 2.8 6-6 1.2 1.2Z");

// The diagram's colours and faces, set on .dg in diagram.css from the app's own theme tokens. Written into the copy
// the lightbox shows, which is a picture and cannot read the page's variables.
const VARS = ["bg", "fg", "muted", "line", "surface", "surface-alt", "border", "accent", "critical", "font", "font-mono", "radius",
  "series-1", "series-2", "series-3", "series-4", "series-5", "series-6", "series-7", "series-8"].map((v) => "--pele-" + v);

const DROP = new Set(["script", "foreignobject", "image", "style", "iframe", "object", "embed", "use", "animate", "set", "animatetransform", "animatemotion"]);
function scrub(el: Element) {
  for (const a of Array.from(el.attributes)) {
    const n = a.name.toLowerCase();
    if (n.startsWith("on") || n === "href" || n === "xlink:href" || n === "src" || n === "srcset"
      || (n === "style" && /url\s*\(\s*(?!["']?#)|expression\s*\(|javascript:/i.test(a.value))) el.removeAttribute(a.name);
  }
}
// pele escapes the diagram's text itself; this is the second lock: nothing that runs, loads or links gets into the page.
function clean(svg: string): SVGSVGElement | null {
  const doc = new DOMParser().parseFromString(svg, "image/svg+xml"), top = doc.documentElement;
  if (!top || top.localName !== "svg" || doc.getElementsByTagName("parsererror").length) return null;
  for (const el of Array.from(top.querySelectorAll("*"))) {
    const tag = el.localName.toLowerCase();
    if (DROP.has(tag)) { el.remove(); continue; }
    if (tag === "a") { const g = doc.createElementNS(SVG, "g"); g.append(...Array.from(el.childNodes)); el.replaceWith(g); continue; }
    scrub(el);
  }
  scrub(top);
  return document.importNode(top, true) as unknown as SVGSVGElement;
}

function said(e: any): string {
  const line = e && typeof e.line === "number" && e.line > 0 ? ` on line ${e.line}` : "";
  if (e?.code === "syntax") return `Couldn't draw this diagram: its code has a mistake${line}.`;
  if (e?.code === "unsupported-diagram") return "Couldn't draw this diagram: it isn't a kind of diagram Mermaid has.";
  if (e?.code === "limit") return "Couldn't draw this diagram: it is too large.";
  const why = String(e?.message || "").split("\n")[0].trim().slice(0, 140);
  return "Couldn't draw this diagram" + (why ? `: ${why.replace(/[.:]$/, "")}${line}.` : ".");
}

// The room a diagram has, in steps of 40px so a slightly different column reuses what was drawn.
const roomOf = (fig: HTMLElement) => Math.max(240, Math.round(((fig.clientWidth || 700) - 32) / 40) * 40);
const keyOf = (fig: HTMLElement, src: string) => roomOf(fig) + "\n" + src;

function draw(key: string, src: string, room: number): Drawn {
  const hit = drawn.get(key);
  if (hit) { drawn.delete(key); drawn.set(key, hit); return hit; }
  let out: Drawn;
  try {
    const face = getComputedStyle(document.documentElement).getPropertyValue("--sans").trim() || "sans-serif";
    const opts = { links: false, images: false, fontSize: 13, fontFamily: face, idPrefix: `dg${++ids}-`, maxWidth: room, autoDirection: false };
    let r = lib!.render(src, opts);
    // A sideways flowchart far wider than the column would shrink until its words are too small to read: laid out
    // top to bottom it keeps them at full size. Only when it has to shrink by a fifth or more.
    if (r.width > room * 1.25) {
      const tall = lib!.render(src, { ...opts, autoDirection: true, directionBreakpoint: room + 1 });
      if (tall.width < r.width) r = tall;
    }
    const node = clean(r.svg);
    out = node ? { node, w: r.width, h: r.height } : { err: "Couldn't draw this diagram." };
  } catch (e) { out = { err: said(e) }; }
  drawn.set(key, out);
  if (drawn.size > MOST) drawn.delete(drawn.keys().next().value as string);
  if (shown.size > 400) shown.clear();
  if (asCode.size > 400) asCode.clear();
  return out;
}

// The diagram on its own ground with the colours resolved, as a picture for the lightbox.
function large(fig: HTMLElement, d: { node: SVGSVGElement; w: number; h: number }): string {
  const svg = d.node.cloneNode(true) as SVGSVGElement, cs = getComputedStyle(fig), pad = 28;
  for (const v of VARS) { const val = cs.getPropertyValue(v).trim(); if (val) svg.style.setProperty(v, val); }
  const w = d.w + pad * 2, h = d.h + pad * 2, k = Math.max(1, Math.min(3, 1500 / w, 1100 / h));
  svg.setAttribute("viewBox", `${-pad} ${-pad} ${w} ${h}`);
  svg.setAttribute("width", String(Math.round(w * k)));
  svg.setAttribute("height", String(Math.round(h * k)));
  svg.style.removeProperty("max-width"); svg.style.removeProperty("height");
  const ground = document.createElementNS(SVG, "rect");
  ground.setAttribute("x", String(-pad)); ground.setAttribute("y", String(-pad)); ground.setAttribute("width", String(w)); ground.setAttribute("height", String(h));
  ground.setAttribute("fill", cs.getPropertyValue("--pele-bg").trim() || "#111");
  svg.insertBefore(ground, svg.firstChild);
  if (lastUrl) URL.revokeObjectURL(lastUrl);
  return (lastUrl = URL.createObjectURL(new Blob([new XMLSerializer().serializeToString(svg)], { type: "image/svg+xml" })));
}

function button(cls: string, label: string, icon: string) {
  const b = document.createElement("button");
  b.type = "button"; b.className = "icon " + cls; b.title = label; b.setAttribute("aria-label", label); b.innerHTML = icon;
  return b;
}

function frame(pre: HTMLElement, src: string): HTMLElement {
  const fig = document.createElement("div"), bar = document.createElement("div"), pic = document.createElement("button"), err = document.createElement("p");
  fig.className = "dg wait"; fig.dataset.view = "code";
  bar.className = "dg-bar";
  const flip = button("dg-flip", "Show the code", I_CODE), copy = button("dg-copy", "Copy the diagram's code", I_COPY);
  bar.append(flip, copy);
  pic.type = "button"; pic.className = "dg-pic"; pic.title = "Open larger"; pic.setAttribute("aria-label", "Diagram. Open larger.");
  err.className = "dg-err"; err.setAttribute("role", "note");
  pre.replaceWith(fig);
  fig.append(bar, pic, pre, err);
  const view = (code: boolean) => {
    fig.dataset.view = code ? "code" : "diagram";
    flip.innerHTML = code ? I_DIAGRAM : I_CODE;
    flip.title = code ? "Show the diagram" : "Show the code"; flip.setAttribute("aria-label", flip.title);
  };
  (fig as any).dgView = view;
  flip.onclick = () => { const code = fig.dataset.view !== "code"; if (code) asCode.add(src); else asCode.delete(src); view(code); relayout(); };
  let back = 0;
  copy.onclick = async () => {
    if (!(await copyText(src))) return;
    copy.innerHTML = I_DONE; copy.title = "Copied"; clearTimeout(back);
    back = window.setTimeout(() => { copy.innerHTML = I_COPY; copy.title = "Copy the diagram's code"; }, 1400);
  };
  pic.onclick = () => { const d = drawn.get((fig as any).dgKey); if (d && !("err" in d)) zoom(large(fig, d), undefined, pic); };
  return fig;
}

function fail(fig: HTMLElement, why: string) {
  fig.classList.remove("wait"); fig.classList.add("bad");
  fig.dataset.view = "code";
  (fig.querySelector(".dg-err") as HTMLElement).textContent = why;
}

function paint(fig: HTMLElement, src: string) {
  const key = ((fig as any).dgKey = keyOf(fig, src)), d = draw(key, src, roomOf(fig));
  if ("err" in d) return fail(fig, d.err);
  fig.classList.remove("wait");
  (fig.querySelector(".dg-pic") as HTMLElement).replaceChildren(d.node.cloneNode(true));
  (fig as any).dgView(asCode.has(src));
  if (!shown.has(src)) { shown.add(src); if (!still()) fig.classList.add("in"); }
}

/// Turns each Mermaid code block under `root` into its diagram, with the code one press away. Never throws.
export function wireDiagrams(root: HTMLElement | null) {
  if (!root) return;
  try {
    const codes = root.querySelectorAll<HTMLElement>('pre > code[data-lang="mermaid"]');
    for (const code of Array.from(codes)) {
      const pre = code.parentElement as HTMLElement, src = (code.textContent || "").trim();
      if (!src || pre.parentElement?.classList.contains("dg")) continue;
      const fig = frame(pre, src);
      if (lib) { paint(fig, src); continue; }
      // The first diagram waits for the renderer: its code holds the place meanwhile.
      void load().then((m) => {
        if (!fig.isConnected) return;
        try { if (m) paint(fig, src); else fail(fig, "The diagram could not be loaded. Its code is above."); } catch {}
        relayout();
      });
    }
  } catch {}
}
