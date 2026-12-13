// Standalone assistant documents only. Keep inline examples in normal prose escaped.
export const standaloneHtml = (s: string) =>
  /^\s*(?:<!doctype\s+html[^>]*>\s*)?<html(?:\s|>)/i.test(s) && /<\/html>\s*$/i.test(s);

// A page laid out against its viewport needs a stable viewport. Feeding its
// measured height back to it would add the page margins on every resize.
export const viewportLayout = (source: string) =>
  /\d(?:[dls]?vh|vmin|vmax)\b|position\s*:\s*fixed\b|(?:min-)?height\s*:\s*100%/i.test(source);

// A blob has its own base URL. Never give the frame the signed attachment URL
// or the app's own document URL. Only the parent fetches attachments.
export function previewDocument(source: string) {
  return `<!doctype html><meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; base-uri 'none'; form-action 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; font-src data:; media-src data: blob:; connect-src 'none'; frame-src 'none'; object-src 'none'; worker-src 'none'">
<meta name="referrer" content="no-referrer">
<style>:where(html){font:15px/1.5 system-ui;color:var(--text);background:var(--bg)}:where(body){margin:16px}</style>
<script>
(() => {
  let last = 0;
  function measure() {
    const b = document.body;
    if (!b) return;
    const rect = b.getBoundingClientRect();
    const h = rect.height ? Math.ceil(rect.bottom + (parseFloat(getComputedStyle(b).marginBottom) || 0)) : 400;
    if (h !== last) parent.postMessage({type:"preview-height",height:last=h}, "*");
  }
  addEventListener("message", e => {
    if (e.source !== parent || e.data?.type !== "preview-theme") return;
    const root = document.documentElement.style;
    root.colorScheme = e.data.scheme;
    for (const [k,v] of Object.entries(e.data.colors)) root.setProperty(k,v);
    measure();
  });
  addEventListener("DOMContentLoaded", () => {
    if (document.body) new ResizeObserver(measure).observe(document.body);
    measure();
  });
  addEventListener("load", measure);
  addEventListener("keydown", e => {
    if (e.key === "Escape" && !e.defaultPrevented) {
      e.preventDefault();
      parent.postMessage({type:"preview-escape"}, "*");
    }
  });
  addEventListener("click", e => {
    const link = e.target.closest?.("a[href]");
    if (link && !link.getAttribute("href").startsWith("#")) e.preventDefault();
  }, true);
})();
</script>` + source.replace(/^\s*<!doctype\s+html[^>]*>/i, "");
}
