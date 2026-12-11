import { highlight, langOf } from "./highlight";
import { withToken } from "../api";

const ESC_TEST = /[&<>"]/;
const ESC_RE = /[&<>"]/g;
const ESC_MAP: Record<string, string> = { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" };
export const esc = (s: string) => (ESC_TEST.test(s) ? s.replace(ESC_RE, (c) => ESC_MAP[c]) : s);

const LINK = /`[^`]+`|(!?)\[((?:\\.|[^\]\\])*)\]\((?:<([^>\n]+)>|([^)\s]+))\)/g;
const BULLET = /^\s*[-*•]\s+/;
const NUM_LIST = /^\s*\d+[.)]\s+/;
const BLOCK_START = /^(`{3,}|#{1,4}\s|\s*[-*•]\s+|\s*\d+[.)]\s+|\s*\||\s*>)/;
const BOLD_RE = /\*\*([^*]+)\*\*/g;
const ITALIC_RE = /(^|[^*\w])\*(?=[^\s*])([^*\n]*?[^\s*])\*(?![*\w])/g;
const STRIKE_RE = /~~(?=\S)([^~\n]*?\S)~~/g;
export const FENCE_OPEN = /^(`{3,})(.*)$/;
const QUOTE_RE = /^\s*>/;
const QUOTE_STRIP = /^\s*>\s?/;
const HEAD_RE = /^#{1,4}\s/;
const HEAD_STRIP = /^#{1,4}\s+/;
const TABLE_ROW_RE = /^\s*\|.*\|\s*$/;
const TABLE_SEP_RE = /^\s*\|[\s:|-]+\|\s*$/;
const CLOSE_RES: Record<number, RegExp> = Object.create(null);
export const closeFenceRe = (n: number) => CLOSE_RES[n] || (CLOSE_RES[n] = new RegExp(`^` + "`" + `{${n},}\\s*$`));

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

function bold(s: string): string {
  if (s.includes("*")) {
    if (s.includes("**")) s = s.replace(BOLD_RE, "<strong>$1</strong>");
    if (s.includes("*")) s = s.replace(ITALIC_RE, "$1<em>$2</em>");
  }
  if (s.includes("~~")) s = s.replace(STRIKE_RE, "<del>$1</del>");
  return s;
}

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
  if (!s.includes("`") && !s.includes("[")) return bold(esc(s));
  const atoms: string[] = [];
  let out = "", at = 0;
  LINK.lastIndex = 0;
  let m: RegExpExecArray | null;
  while ((m = LINK.exec(s)) !== null) {
    // Escaped source cannot contain these markers. Restore the formatted spans after emphasis.
    out += esc(s.slice(at, m.index)) + `<md:${atoms.length}>`;
    atoms.push(m[0][0] === "`" ? `<code>${esc(m[0].slice(1, -1))}</code>` : (m[1] ? picture : link)(m[2], (m[3] || m[4]).trim()));
    at = m.index + m[0].length;
  }
  return at === 0 ? bold(esc(s)) : bold(out + esc(s.slice(at))).replace(/<md:(\d+)>/g, (_, i) => atoms[Number(i)]);
}

type RawRange = { t: "code" | "quote" | "h" | "table" | "list" | "p"; start: number; end: number; tag?: string; ordered?: boolean; re?: RegExp };

function firstNonSpaceCode(s: string, k = 0, n = s.length): number {
  while (k < n) {
    const c = s.charCodeAt(k);
    if (c !== 32 && c !== 9 && c !== 11 && c !== 12 && c !== 160) return c;
    k++;
  }
  return -1;
}

function scanRawRanges(src: string): { clean: string; ranges: RawRange[] } {
  const clean = src.includes("\r") ? src.replace(/\r/g, "") : src;
  const ranges: RawRange[] = [];
  const n = clean.length;
  let pos = 0;
  const nextLineEnd = (from: number) => { const nl = clean.indexOf("\n", from); return nl < 0 ? n : nl; };
  while (pos < n) {
    let le = nextLineEnd(pos);
    const ch = firstNonSpaceCode(clean, pos, le);
    if (ch < 0) { pos = le + 1; continue; }
    const line = clean.slice(pos, le);
    const start = pos;
    let end = le;
    if (ch === 96) {
      const fm = FENCE_OPEN.exec(line.trim());
      if (fm) {
        const tag = fm[2].trim().split(/\s/)[0].toLowerCase().slice(0, 20), closeRe = closeFenceRe(fm[1].length);
        pos = le + 1;
        while (pos < n) {
          le = nextLineEnd(pos);
          end = le;
          if (closeRe.test(clean.slice(pos, le).trim())) { pos = le + 1; break; }
          pos = le + 1;
        }
        ranges.push({ t: "code", start, end, tag });
        continue;
      }
    }
    if (ch === 62) {
      pos = le + 1;
      while (pos < n && QUOTE_RE.test(clean.slice(pos, (le = nextLineEnd(pos))))) { end = le; pos = le + 1; }
      ranges.push({ t: "quote", start, end });
      continue;
    }
    if (line.charCodeAt(0) === 35 && HEAD_RE.test(line)) { ranges.push({ t: "h", start, end }); pos = le + 1; continue; }
    if (ch === 124 && le + 1 < n) {
      const nle = nextLineEnd(le + 1);
      if (TABLE_ROW_RE.test(line) && TABLE_SEP_RE.test(clean.slice(le + 1, nle))) {
        end = nle; pos = nle + 1;
        while (pos < n && TABLE_ROW_RE.test(clean.slice(pos, (le = nextLineEnd(pos))))) { end = le; pos = le + 1; }
        ranges.push({ t: "table", start, end });
        continue;
      }
    }
    if (ch === 45 || ch === 42 || ch === 8226 || (ch >= 48 && ch <= 57)) {
      const ordered = ch >= 48 && ch <= 57 ? NUM_LIST.test(line) : false;
      if (ordered || BULLET.test(line)) {
        const re = ordered ? NUM_LIST : BULLET;
        pos = le + 1;
        while (pos < n && re.test(clean.slice(pos, (le = nextLineEnd(pos))))) { end = le; pos = le + 1; }
        ranges.push({ t: "list", start, end, ordered, re });
        continue;
      }
    }
    pos = le + 1;
    while (pos < n) {
      le = nextLineEnd(pos);
      const nl = clean.slice(pos, le), nc = firstNonSpaceCode(nl);
      if (nc < 0) { pos = le + 1; break; }
      if ((nc === 96 || nc === 35 || nc === 45 || nc === 42 || nc === 8226 || nc === 124 || nc === 62 || (nc >= 48 && nc <= 57)) && BLOCK_START.test(nl)) break;
      end = le; pos = le + 1;
    }
    ranges.push({ t: "p", start, end });
  }
  return { clean, ranges };
}

export function splitMdBlocksWithEnds(src: string): { blocks: string[]; ends: number[] } {
  const { clean, ranges } = scanRawRanges(src);
  const blocks: string[] = new Array(ranges.length), ends: number[] = new Array(ranges.length);
  for (let i = 0; i < ranges.length; i++) { blocks[i] = clean.slice(ranges[i].start, ranges[i].end); ends[i] = ranges[i].end; }
  return { blocks, ends };
}

export const splitMdBlocks = (src: string) => splitMdBlocksWithEnds(src).blocks;

const cells = (l: string) => l.trim().replace(/^\||\|$/g, "").split("|").map((c) => c.trim());

export function parseSingleFence(src: string): { tag: string; body: string } | null {
  if (!src.startsWith("```") || src.includes("\r")) return null;
  const firstNl = src.indexOf("\n");
  if (firstNl < 3) return null;
  const fm = FENCE_OPEN.exec(src.slice(0, firstNl).trim());
  if (!fm) return null;
  const closeRe = closeFenceRe(fm[1].length), lastNl = src.lastIndexOf("\n");
  if (lastNl < firstNl || !closeRe.test(src.slice(lastNl + 1).trim())) return null;
  const body = lastNl === firstNl ? "" : src.slice(firstNl + 1, lastNl);
  if (body.includes("```")) {
    let p = 0;
    while (p < body.length) {
      const hit = body.indexOf("```", p);
      if (hit < 0) break;
      const ls = body.lastIndexOf("\n", hit) + 1, le = body.indexOf("\n", hit), end = le < 0 ? body.length : le;
      if (closeRe.test(body.slice(ls, end).trim())) return null;
      p = end + 1;
    }
  }
  return { tag: fm[2].trim().split(/\s/)[0].toLowerCase().slice(0, 20), body };
}

function renderMdDirect(src: string, depth: number): string {
  // Fast path: single-line heading or plain paragraph without inner newlines.
  if (!src.includes("\n") && !src.includes("\r")) {
    const ch = firstNonSpaceCode(src);
    if (ch < 0) return "";
    if (src.charCodeAt(0) === 35 && HEAD_RE.test(src)) return `<h3>${inline(src.replace(HEAD_STRIP, ""))}</h3>`;
    if (ch !== 96 && ch !== 62 && ch !== 45 && ch !== 42 && ch !== 8226 && ch !== 124 && !(ch >= 48 && ch <= 57 && NUM_LIST.test(src))) {
      return `<p>${inline(src)}</p>`;
    }
  }
  // Fast path: single fenced code block (common during streaming active code fences)
  const fence = parseSingleFence(src);
  if (fence) {
    const lang = langOf(fence.tag);
    return `<pre><code${fence.tag ? ` data-lang="${esc(fence.tag)}"` : ""}>${lang ? highlight(fence.body, lang) : esc(fence.body)}</code></pre>`;
  }
  const { clean, ranges } = scanRawRanges(src);
  let out = "";
  for (const r of ranges) {
    const raw = clean.slice(r.start, r.end);
    if (r.t === "code") {
      const nl1 = raw.indexOf("\n"), lines = nl1 < 0 ? [] : raw.slice(nl1 + 1).split("\n");
      const fm = FENCE_OPEN.exec((nl1 < 0 ? raw : raw.slice(0, nl1)).trim())!;
      if (lines.length && closeFenceRe(fm[1].length).test(lines[lines.length - 1].trim())) lines.pop();
      const lang = langOf(r.tag || ""), text = lines.join("\n");
      out += `<pre><code${r.tag ? ` data-lang="${esc(r.tag)}"` : ""}>${lang ? highlight(text, lang) : esc(text)}</code></pre>`;
    } else if (r.t === "quote") {
      const q = raw.split("\n").map((l) => l.replace(QUOTE_STRIP, ""));
      out += `<blockquote>${depth >= 12 ? `<p>${inline(q.join(" "))}</p>` : renderMdDirect(q.join("\n"), depth + 1)}</blockquote>`;
    } else if (r.t === "h") {
      out += `<h3>${inline(raw.replace(HEAD_STRIP, ""))}</h3>`;
    } else if (r.t === "table") {
      const rows = raw.split("\n");
      let tbl = '<div class="md-table"><table><thead><tr>';
      for (const c of cells(rows[0])) tbl += `<th scope="col">${inline(c)}</th>`;
      tbl += "</tr></thead><tbody>";
      for (let i = 2; i < rows.length; i++) {
        tbl += "<tr>";
        for (const c of cells(rows[i])) tbl += `<td>${inline(c)}</td>`;
        tbl += "</tr>";
      }
      out += tbl + "</tbody></table></div>";
    } else if (r.t === "list") {
      const tag = r.ordered ? "ol" : "ul";
      let lst = `<${tag}>`;
      for (const l of raw.split("\n")) lst += `<li>${inline(l.replace(r.re!, ""))}</li>`;
      out += lst + `</${tag}>`;
    } else {
      out += `<p>${inline(raw.includes("\n") ? raw.replace(/\n/g, " ") : raw)}</p>`;
    }
  }
  return out;
}

export function md(src: string, depth = 0, shows?: Record<string, string> | null): string {
  if (!shows) return renderMdDirect(src, depth);
  const was = pics;
  pics = typeof shows === "object" ? shows : null;
  try { return renderMdDirect(src, depth); } finally { pics = was; }
}

export const cap = (s: string) => (s ? String(s).charAt(0).toUpperCase() + String(s).slice(1) : s);
export const extOf = (name: string) => (/\.([A-Za-z0-9]{1,5})$/.exec(name || "")?.[1].toLowerCase() || "file");
