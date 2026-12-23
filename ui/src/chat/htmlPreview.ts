/* Inline HTML in completed replies. Adapted from T3 Code's HtmlRenderFrame and
   BrowserDocumentFrame (MIT, see THIRD_PARTY.md). */
import "./htmlPreview.css";
import { previewDocument, standaloneHtml, viewportLayout } from "./htmlDocument";
import { clamp } from "../util";
import { relayout } from "./Timeline";
import { barButton, copyButton, make } from "../ui/dom";

const limit = 4 * 1024 * 1024;

function mount(anchor: HTMLElement, pre: HTMLPreElement, title: string, url?: string) {
  const card = make("dialog", "html-preview");
  card.setAttribute("aria-label", title);
  card.open = true;
  const bar = make("div", "html-bar"), frame = make("iframe");
  bar.append(make("span", "", title));
  frame.title = title;
  frame.sandbox.add("allow-scripts");
  frame.referrerPolicy = "no-referrer";
  frame.allow = "microphone 'none'; camera 'none'; geolocation 'none'; display-capture 'none'";
  frame.loading = "lazy";
  const toggle = barButton(bar, "Code", () => {
    frame.hidden = !frame.hidden;
    pre.hidden = !frame.hidden;
    toggle.textContent = frame.hidden ? "Preview" : "Code";
    relayout();
  });
  const copy = copyButton(bar, () => pre.textContent || "");
  const expand = barButton(bar, "Expand", () => {
    card.close();
    if (expanded) card.open = true;
    else card.showModal();
    expanded = !expanded;
    expand.textContent = expanded ? "Reduce" : "Expand";
    expand.focus({ preventScroll: true });
    relayout();
  });
  let expanded = false, fixed = false;
  card.oncancel = e => { e.preventDefault(); if (expanded) expand.click(); };
  toggle.disabled = copy.disabled = expand.disabled = true;
  if (url) anchor.after(card);
  else anchor.replaceWith(card);
  pre.hidden = true;
  card.append(bar, frame, pre);

  const view = frame.ownerDocument.defaultView || window;
  const controller = new AbortController();
  const { signal } = controller;
  let blob = "";
  const release = () => { if (blob) URL.revokeObjectURL(blob); blob = ""; };
  const theme = () => {
    const style = getComputedStyle(document.documentElement);
    const colors = Object.fromEntries(["--bg", "--panel", "--raised", "--text", "--dim", "--line", "--accent"]
      .map(k => [k, style.getPropertyValue(k)]));
    frame.contentWindow?.postMessage({ type: "preview-theme", colors, scheme: style.colorScheme }, "*");
  };
  view.addEventListener("themechange", theme, { signal });
  view.addEventListener("message", e => {
    if (e.source !== frame.contentWindow || e.origin !== "null") return;
    if (e.data?.type === "preview-escape" && expanded) expand.click();
    if (fixed || expanded || e.data?.type !== "preview-height") return;
    const h = e.data.height;
    if (!Number.isFinite(h) || h <= 0) return;
    const height = clamp(Math.ceil(h), 96, 640) + "px";
    if (frame.style.height === height) return;
    frame.style.height = height;
    relayout();
  }, { signal });

  async function load() {
    if (url) {
      const res = await fetch(url, { mode: "same-origin", redirect: "error", signal });
      if (!res.ok || Number(res.headers.get("content-length")) > limit) throw Error();
      const source = await res.text();
      if (signal.aborted) return;
      pre.append(make("code", "", source));
    }
    const source = pre.textContent || "";
    if (source.length > limit || !source.trim()) throw Error();
    fixed = viewportLayout(source);
    if (fixed) frame.style.height = "min(58vh, 480px)";
    blob = URL.createObjectURL(new Blob([previewDocument(source)], { type: "text/html;charset=utf-8" }));
    frame.onload = () => { release(); theme(); };
    frame.src = blob;
    toggle.disabled = copy.disabled = expand.disabled = false;
  }
  void load().catch(() => {
    if (signal.aborted) return;
    if (!url) card.replaceWith(pre);
    else card.remove();
    pre.hidden = false;
    dispose();
    relayout();
  });

  function dispose() {
    controller.abort();
    frame.onload = null;
    release();
  }
  return dispose;
}

export function wireHtmlPreviews(root: HTMLElement, text: string) {
  const cleanups: (() => void)[] = [];
  if (standaloneHtml(text)) {
    const pre = make("pre", "", text);
    root.replaceChildren(pre);
    cleanups.push(mount(pre, pre, "HTML preview"));
  } else {
    for (const pre of root.querySelectorAll<HTMLPreElement>("pre[data-preview]")) {
      cleanups.push(mount(pre, pre, "HTML preview"));
    }
    for (const link of root.querySelectorAll<HTMLAnchorElement>(".file-card a.output-download[download]")) {
      if (!/\.html?$/i.test(link.download) || link.origin !== location.origin || !/^\/(m\/[^/]+\/)?att\//.test(link.pathname)) continue;
      cleanups.push(mount(link.closest<HTMLElement>(".file-card")!, make("pre"), link.download, link.href));
    }
  }
  if (cleanups.length) return () => cleanups.forEach(dispose => dispose());
}
