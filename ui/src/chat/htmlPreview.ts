/* Inline HTML in completed replies. Adapted from T3 Code's HtmlRenderFrame and
   BrowserDocumentFrame (MIT, see THIRD_PARTY.md). */
import "./htmlPreview.css";
import { previewDocument, standaloneHtml, viewportLayout } from "./htmlDocument";
import { copyText } from "./compose";
import { relayout } from "./Timeline";

const limit = 4 * 1024 * 1024;

function mount(anchor: HTMLElement, pre: HTMLPreElement, title: string, url?: string) {
  const card = document.createElement("dialog");
  card.className = "html-preview";
  card.setAttribute("aria-label", title);
  card.open = true;
  const bar = document.createElement("div");
  bar.className = "html-bar";
  const label = document.createElement("span");
  label.textContent = title;
  bar.append(label);
  function action(name: string, run: () => void) {
    const b = document.createElement("button");
    b.className = "pill sm";
    b.type = "button";
    b.textContent = name;
    b.onclick = run;
    bar.append(b);
    return b;
  }

  const frame = document.createElement("iframe");
  frame.title = title;
  frame.sandbox.add("allow-scripts");
  frame.referrerPolicy = "no-referrer";
  frame.allow = "microphone 'none'; camera 'none'; geolocation 'none'; display-capture 'none'";
  frame.loading = "lazy";
  const toggle = action("Code", () => {
    frame.hidden = !frame.hidden;
    pre.hidden = !frame.hidden;
    toggle.textContent = frame.hidden ? "Preview" : "Code";
    relayout();
  });
  const copy = action("Copy", async () => {
    copy.textContent = await copyText(pre.textContent || "") ? "Copied" : "Copy failed";
    setTimeout(() => { copy.textContent = "Copy"; }, 1300);
  });
  const expand = action("Expand", () => {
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
    const height = Math.min(640, Math.max(96, Math.ceil(h))) + "px";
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
      const code = document.createElement("code");
      code.textContent = source;
      pre.append(code);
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
    const pre = document.createElement("pre");
    pre.textContent = text;
    root.replaceChildren(pre);
    cleanups.push(mount(pre, pre, "HTML preview"));
  } else {
    for (const pre of root.querySelectorAll<HTMLPreElement>("pre[data-preview]")) {
      cleanups.push(mount(pre, pre, "HTML preview"));
    }
    for (const link of root.querySelectorAll<HTMLAnchorElement>(".file-card a.output-download[download]")) {
      if (!/\.html?$/i.test(link.download) || link.origin !== location.origin || !/^\/(m\/[^/]+\/)?att\//.test(link.pathname)) continue;
      cleanups.push(mount(link.closest<HTMLElement>(".file-card")!, document.createElement("pre"), link.download, link.href));
    }
  }
  if (cleanups.length) return () => cleanups.forEach(dispose => dispose());
}
