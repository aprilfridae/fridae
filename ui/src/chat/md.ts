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
  return `<button type="button" class="md-pic" title="${what || "Picture"}"><img loading="eager" decoding="async" src="${esc(src)}" alt="${what}"></button>`;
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
  const download = pics && Object.prototype.hasOwnProperty.call(pics, url) ? withToken(pics[url]) : "";
  if (download && download.includes("/att/")) {
    let name = url.replace(/^attachment:/, "");
    try { name = decodeURIComponent(name); } catch {}
    name = name.split(/[\\/]/).pop() || "file";
    return fileCard(name, download);
  }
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

function codeBlock(tag: string, text: string, closed: boolean) {
  const lang = langOf(tag);
  const preview = closed && /^(html?|html-preview)$/.test(tag) ? " data-preview" : "";
  return `<pre${preview}><code${tag ? ` data-lang="${esc(tag)}"` : ""}>${lang ? highlight(text, lang) : esc(text)}</code></pre>`;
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
  if (fence) return codeBlock(fence.tag, fence.body, true);
  const { clean, ranges } = scanRawRanges(src);
  let out = "";
  for (const r of ranges) {
    const raw = clean.slice(r.start, r.end);
    if (r.t === "code") {
      const nl1 = raw.indexOf("\n"), lines = nl1 < 0 ? [] : raw.slice(nl1 + 1).split("\n");
      const fm = FENCE_OPEN.exec((nl1 < 0 ? raw : raw.slice(0, nl1)).trim())!;
      const closed = !!lines.length && closeFenceRe(fm[1].length).test(lines[lines.length - 1].trim());
      if (closed) lines.pop();
      out += codeBlock(r.tag || "", lines.join("\n"), closed);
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

const types: [RegExp, string, string][] = [
  [/^(wav|mp3|flac|ogg|opus|m4a|aac|aiff?|weba)$/, "", "M7 5.6Q7 3 9.3 4.3L20 10.7Q22 12 20 13.3L9.3 19.7Q7 21 7 18.4Z"],
  [/^(mp4|mov|mkv|webm|avi|m4v)$/, "", "M5 5H14Q17 5 17 8V16Q17 19 14 19H5Q2 19 2 16V8Q2 5 5 5M18.5 9L22 6.8V17.2L18.5 15Z"],
  [/^(png|jpe?g|gif|webp|svg|bmp|heic|avif)$/, "", "M5 3H19Q22 3 22 6V18Q22 21 19 21H5Q2 21 2 18V6Q2 3 5 3M5 17H19L14 10L10 15L8 13ZM9 8A2 2 0 1 0 5 8A2 2 0 1 0 9 8"],
  [/^flp$/, "FL Studio project", "M3 3H5V7H3ZM1 8H7V12H1ZM3 13H5V21H3ZM11 3H13V13H11ZM9 14H15V18H9ZM11 19H13V21H11ZM19 3H21V5H19ZM17 6H23V10H17ZM19 11H21V21H19Z"],
  [/^(zip|rar|tar|gz|xz|7z|bz2)$/, "Archive", "M4 3H20Q22 3 22 5V8H2V5Q2 3 4 3M3 10H21V18Q21 21 18 21H6Q3 21 3 18ZM9 12V14H15V12Z"],
  [/^(xlsx?|ods|csv|numbers)$/, "Spreadsheet", "M4 3H20Q22 3 22 5V19Q22 21 20 21H4Q2 21 2 19V5Q2 3 4 3M5 9H9V12H5ZM11 9H19V12H11ZM5 15H9V18H5ZM11 15H19V18H11Z"],
  [/^(pptx?|key|odp)$/, "Presentation", "M2 3H22V6H21V17H13V20H17V22H7V20H11V17H3V6H2ZM10 8V15L16 11.5Z"],
  [/^(gltf|glb|obj|stl|fbx|blend)$/, "3D model", "M12 1L22 6.5L12 12L2 6.5ZM2 8.5L11 13.5V23L2 18ZM22 8.5L13 13.5V23L22 18Z"],
  [/^(tsx?|jsx?|lua|luau|py|rs|css|html|json|cpp|c|go|java|sh|rb)$/, "", "M6 5L8 7L3.5 12L8 17L6 19L0 12ZM18 5L24 12L18 19L16 17L20.5 12L16 7ZM13 3H16L11 21H8Z"],
  [/^(docx?|odt|pdf|txt|rtf|md)$/, "Document", "M6 2H13V9H20V20Q20 22 18 22H6Q4 22 4 20V4Q4 2 6 2M15 2L20 7H15ZM7 12H17V14H7ZM7 16H14V18H7Z"],
];
const icon = (path: string) => `<svg aria-hidden="true" viewBox="0 0 24 24" fill="currentColor" fill-rule="evenodd"><path d="${path}"/></svg>`;

/// A voice message's player: the same audio card, without a file name to show. Only pass URLs resolved by withToken.
export function voiceCard(url: string) {
  const play = icon("M7 5.6Q7 3 9.3 4.3L20 10.7Q22 12 20 13.3L9.3 19.7Q7 21 7 18.4Z");
  return `<span class="file-card voice-card" data-audio title="Voice message"><button type="button" class="fc-tile fc-play" aria-label="Play Voice message">${play}</button><span class="fc-body"><span class="fc-name">Voice message</span><span class="fc-info">Press to play</span><span class="fc-wave" hidden></span></span><a class="output-download" download="Voice message.wav" href="${esc(url)}" hidden aria-hidden="true" tabindex="-1"></a></span>`;
}

// Shared by Markdown output and Preact rows. Only pass URLs resolved by withToken.
export function fileCard(label: string, url = "", bytes?: number) {
  const name = esc(label.split(/[\\/]/).pop() || "file");
  const ext = extOf(name), type = types.find(([pattern]) => pattern.test(ext));
  const audio = !!url && type === types[0];
  let info = ext === "file" ? "File" : ext === "pdf" ? "PDF" : type?.[1] || ext.toUpperCase();
  if (bytes != null) info += " · " + (bytes < 1024 ? bytes + " B" : bytes < 1048576 ? Math.ceil(bytes/1024) + " KB" : +(bytes/1048576).toFixed(1) + " MB");
  const glyph = icon(!url && type === types[0] ? "M9 5L21 2V17A4 3 0 1 1 19 14.4V7L11 9V19A4 3 0 1 1 9 16.4Z" : type?.[2] || "M6 2H13V9H20V20Q20 22 18 22H6Q4 22 4 20V4Q4 2 6 2M15 2L20 7H15Z");
  const tile = audio ? `<button type="button" class="fc-tile fc-play" aria-label="Play ${name}">${glyph}</button>` : `<span class="fc-tile">${glyph}</span>`;
  const action = url ? `<a class="output-download" download="${name}" href="${esc(url)}" title="Download ${name}" aria-label="Download ${name}">${icon("M10 2H14V10H19L12 17L5 10H10ZM3 15H6V19H18V15H21V20Q21 22 19 22H5Q3 22 3 20Z")}</a>` : "";
  return `<span class="file-card"${audio ? " data-audio" : ""} title="${name}">${tile}<span class="fc-body"><span class="fc-name">${name}</span><span class="fc-info">${info}</span>${audio ? '<span class="fc-wave" hidden></span>' : ""}</span>${action}</span>`;
}
