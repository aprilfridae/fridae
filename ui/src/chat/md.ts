import { highlight, langOf } from "./highlight";
import { withToken } from "../api";

export const esc = (s: string) =>
  s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

const LINK = /`[^`]+`|(!?)\[((?:\\.|[^\]\\])*)\]\((?:<([^>\n]+)>|([^)\s]+))\)/g;
const BULLET = /^\s*[-*•]\s+/;
const NUM_LIST = /^\s*\d+[.)]\s+/;
const BLOCK_START = /^(`{3,}|#{1,4}\s|\s*[-*•]\s+|\s*\d+[.)]\s+|\s*\||\s*>)/;

let pics: Record<string, string> | null = null;

function picture(alt: string, url: string) {
  const src = pics && Object.prototype.hasOwnProperty.call(pics, url) ? withToken(pics[url]) : "";
  if (!src) return link(alt, url);
  const what = esc(alt.replace(/\\([[\]\\])/g, "$1"));
  return `<button type="button" class="md-pic" title="${what || "Picture"}"><img loading="lazy" decoding="async" src="${esc(src)}" alt="${what}"></button>`;
}

export function fileOf(url: string): string {
  let u = url;
  if (/^file:/i.test(u)) {
    const h = /^file:\/\/([^/]*)/i.exec(u);
    if (h?.[1] && h[1].toLowerCase() !== "localhost") return "";
    u = u.replace(/^file:(\/\/[^/]*)?/i, "");
  } else if (!/^(\/|[A-Za-z]:[\\/])/.test(u) || /^\/\//.test(u)) return "";
  u = u.replace(/[?#].*$/, "");
  try { u = decodeURIComponent(u); } catch {}
  if (/^[\\/]{2}/.test(u)) return "";
  if (/^\/[A-Za-z]:[\\/]/.test(u)) u = u.slice(1);
  return /^(\/|[A-Za-z]:[\\/])/.test(u) && u.length > 1 ? u : "";
}

const bold = (s: string) =>
  s.replace(/\*\*([^*]+)\*\*/g, "<strong>$1</strong>")
    .replace(/(^|[^*\w])\*(?=[^\s*])([^*\n]*?[^\s*])\*(?![*\w])/g, "$1<em>$2</em>")
    .replace(/~~(?=\S)([^~\n]*?\S)~~/g, "<del>$1</del>");

const titled = (t: string) =>
  esc(t).split(/(`[^`]+`)/).map((x, i) => (i % 2 ? `<code>${x.slice(1, -1)}</code>` : bold(x))).join("");

function link(title: string, url: string) {
  const t = titled(title.replace(/\\([[\]\\])/g, "$1"));
  const m = /^fridae:\/\/(chat|project)\/([\w.~-]{1,120})$/.exec(url);
  if (m) return `<a class="chip app-link" data-${m[1]}="${m[2]}" href="fridae://${m[1]}/${m[2]}">${t}</a>`;
  if (/^https?:\/\/[^\s"<>]+$/i.test(url)) return `<a class="ext-link" href="${esc(url)}" title="${esc(url)}">${t}</a>`;
  const f = fileOf(url);
  return f ? `<a class="file-link" href="#" data-path="${esc(f)}" title="${esc(f)}">${t}</a>` : t;
}

export function inline(s: string) {
  let out = "", at = 0;
  for (const m of s.matchAll(LINK)) {
    out += bold(esc(s.slice(at, m.index)));
    out += m[0][0] === "`" ? `<code>${esc(m[0].slice(1, -1))}</code>` : (m[1] ? picture : link)(m[2], (m[3] || m[4]).trim());
    at = m.index! + m[0].length;
  }
  return out + bold(esc(s.slice(at)));
}

type Block =
  | { t: "code"; raw: string[]; tag: string; code: string[] }
  | { t: "quote"; raw: string[] }
  | { t: "h"; raw: string[] }
  | { t: "table"; raw: string[] }
  | { t: "list"; raw: string[]; ordered: boolean; re: RegExp }
  | { t: "p"; raw: string[] };

function scanBlocks(src: string): Block[] {
  const lines = src.replace(/\r/g, "").split("\n");
  const blocks: Block[] = [];
  let i = 0;
  while (i < lines.length) {
    const line = lines[i];
    const fm = line.trim().match(/^(`{3,})(.*)$/);
    if (fm) {
      const start = i++, tag = fm[2].trim().split(/\s/)[0].toLowerCase().slice(0, 20);
      const closeRe = new RegExp(`^` + "`" + `{${fm[1].length},}\\s*$`), code: string[] = [];
      while (i < lines.length && !closeRe.test(lines[i].trim())) code.push(lines[i++]);
      if (i < lines.length) i++;
      blocks.push({ t: "code", raw: lines.slice(start, i), tag, code });
      continue;
    }
    if (/^\s*>/.test(line)) {
      const start = i;
      while (i < lines.length && /^\s*>/.test(lines[i])) i++;
      blocks.push({ t: "quote", raw: lines.slice(start, i) });
      continue;
    }
    if (/^#{1,4}\s/.test(line)) { blocks.push({ t: "h", raw: [lines[i++]] }); continue; }
    if (/^\s*\|.*\|\s*$/.test(line) && i + 1 < lines.length && /^\s*\|[\s:|-]+\|\s*$/.test(lines[i + 1])) {
      const start = i;
      i += 2;
      while (i < lines.length && /^\s*\|.*\|\s*$/.test(lines[i])) i++;
      blocks.push({ t: "table", raw: lines.slice(start, i) });
      continue;
    }
    if (BULLET.test(line) || NUM_LIST.test(line)) {
      const ordered = NUM_LIST.test(line), re = ordered ? NUM_LIST : BULLET, start = i;
      while (i < lines.length && re.test(lines[i])) i++;
      blocks.push({ t: "list", raw: lines.slice(start, i), ordered, re });
      continue;
    }
    if (!line.trim()) { i++; continue; }
    const start = i++;
    while (i < lines.length && lines[i].trim() && !BLOCK_START.test(lines[i])) i++;
    blocks.push({ t: "p", raw: lines.slice(start, i) });
  }
  return blocks;
}

export const splitMdBlocks = (src: string) => scanBlocks(src).map((b) => b.raw.join("\n"));

export function md(src: string, depth = 0, shows?: Record<string, string> | null): string {
  if (shows !== undefined) {
    const was = pics;
    pics = shows && typeof shows === "object" ? shows : null;
    try { return md(src, depth); } finally { pics = was; }
  }
  const cells = (l: string) => l.trim().replace(/^\||\|$/g, "").split("|").map((c) => c.trim());
  let out = "";
  for (const b of scanBlocks(src)) {
    if (b.t === "code") {
      const lang = langOf(b.tag), text = b.code.join("\n");
      out += `<pre><code${b.tag ? ` data-lang="${esc(b.tag)}"` : ""}>${lang ? highlight(text, lang) : esc(text)}</code></pre>`;
    } else if (b.t === "quote") {
      const q = b.raw.map((l) => l.replace(/^\s*>\s?/, ""));
      out += `<blockquote>${depth >= 12 ? `<p>${inline(q.join(" "))}</p>` : md(q.join("\n"), depth + 1)}</blockquote>`;
    } else if (b.t === "h") {
      out += `<h3>${inline(b.raw[0].replace(/^#{1,4}\s+/, ""))}</h3>`;
    } else if (b.t === "table") {
      const head = cells(b.raw[0]).map((c) => `<th>${inline(c)}</th>`).join("");
      const rows = b.raw.slice(2).map((l) => `<tr>${cells(l).map((c) => `<td>${inline(c)}</td>`).join("")}</tr>`).join("");
      out += `<table><tr>${head}</tr>${rows}</table>`;
    } else if (b.t === "list") {
      const tag = b.ordered ? "ol" : "ul";
      out += `<${tag}>${b.raw.map((l) => `<li>${inline(l.replace(b.re, ""))}</li>`).join("")}</${tag}>`;
    } else {
      out += `<p>${inline(b.raw.join(" "))}</p>`;
    }
  }
  return out;
}

export const cap = (s: string) => (s ? String(s).charAt(0).toUpperCase() + String(s).slice(1) : s);
export const extOf = (name: string) => (/\.([A-Za-z0-9]{1,5})$/.exec(name || "")?.[1].toLowerCase() || "file");
