/* A small, safe markdown renderer: everything is escaped first. */
import { highlight, langOf } from "./highlight";
import { withToken } from "../api";
export const esc = (s: string) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
/* Links, as the AIs write them in markdown, `[title](address)` (a `[`, `]` or `\` in the title written with a `\`
   before it). Applied to the raw text, before anything is escaped; never inside `code`.
   - one of Fridae's own chats or projects, `fridae://chat/<id>` or `fridae://project/<id>`, as the app toolbox writes
     them: a chip that opens it (appTools.ts wires the press, and leaves plain the ones that lead nowhere the page
     knows). Any other `fridae:` link is its title in plain words.
   - a web page (`http:` or `https:`): a link that opens in the computer's browser (appTools.ts), never in this window.
   - a file or folder (`file://…`, or a path from the root such as `/Users/…` or `C:/…`): its title, a link that shows
     it in Finder or Explorer. The address is written for a link (a space is `%20`, and it may end in a line number,
     `#L12`), so the path the page keeps and shows on hover is decoded.
   Anything else is its title in plain words: the raw address never shows. An address with spaces in it comes in
   angle brackets, `[title](<C:/My Folder/x.rs>)`.
   A picture, `![what](address)`, is shown as the picture when the app copied it where the page can show it: the
   message's `pics` (the app's attach.rs pictures_in, by the address as written). Otherwise it is a link as above. */
const LINK = /`[^`]+`|(!?)\[((?:\\.|[^\]\\])*)\]\((?:<([^>\n]+)>|([^)\s]+))\)/g;
/* the pictures of the message being drawn: its address as written -> where the page shows it from */
let pics: Record<string, string> | null = null;
function picture(alt: string, url: string) {
  const src = pics && Object.prototype.hasOwnProperty.call(pics, url) ? withToken(pics[url]) : "";
  if (!src) return link(alt, url);
  const what = esc(alt.replace(/\\([[\]\\])/g, "$1"));
  return '<button type="button" class="md-pic" title="' + (what || "Picture") + '"><img loading="lazy" decoding="async" src="' + esc(src) + '" alt="' + what + '"></button>';
}
/* `file:///Users/a/My%20Folder/x.rs#L3` -> `/Users/a/My Folder/x.rs`; `file:///C:/x` -> `C:/x`; "" for anything else */
export function fileOf(url: string): string {
  let u = url;
  if (/^file:/i.test(u)) {
    /* a file on another computer (file://host/share, file:////host/share) is never a file here: opening it would
       reach out over the network */
    const h = /^file:\/\/([^/]*)/i.exec(u);
    if (h && h[1] && h[1].toLowerCase() !== "localhost") return "";
    u = u.replace(/^file:(\/\/[^/]*)?/i, "");
  }
  else if (!/^(\/|[A-Za-z]:[\\/])/.test(u) || /^\/\//.test(u)) return "";
  u = u.replace(/[?#].*$/, "");
  try { u = decodeURIComponent(u); } catch (e) { /* a stray % stays as it is */ }
  if (/^[\\/]{2}/.test(u)) return "";   /* a network share (//host/share, \\host\share, /\host) */
  if (/^\/[A-Za-z]:[\\/]/.test(u)) u = u.slice(1);
  /* only a path from the root counts: `file:relative/x` is nothing here */
  if (!/^(\/|[A-Za-z]:[\\/])/.test(u)) return "";
  return u.length > 1 ? u : "";
}
/* **bold**, *italics* and ~~struck out~~, on text already escaped. A star with a space on its inside (2 * 3 * 4) or
   inside a word stays a star. */
const bold = (s: string) => s.replace(/\*\*([^*]+)\*\*/g, "<strong>$1</strong>")
  .replace(/(^|[^*\w])\*(?=[^\s*])([^*\n]*?[^\s*])\*(?![*\w])/g, "$1<em>$2</em>")
  .replace(/~~(?=\S)([^~\n]*?\S)~~/g, "<del>$1</del>");
/* a link's title: its own `code` and **bold** kept */
const titled = (t: string) => esc(t).split(/(`[^`]+`)/).map((x, i) => (i % 2 ? "<code>" + x.slice(1, -1) + "</code>" : bold(x))).join("");
function link(title: string, url: string) {
  const t = titled(title.replace(/\\([[\]\\])/g, "$1")), m = /^fridae:\/\/(chat|project)\/([\w.~-]{1,120})$/.exec(url);
  if (m) return '<a class="chip app-link" data-' + m[1] + '="' + m[2] + '" href="fridae://' + m[1] + '/' + m[2] + '">' + t + "</a>";
  if (/^https?:\/\/[^\s"<>]+$/i.test(url)) return '<a class="ext-link" href="' + esc(url) + '" title="' + esc(url) + '">' + t + "</a>";
  const f = fileOf(url);
  if (f) return '<a class="file-link" href="#" data-path="' + esc(f) + '" title="' + esc(f) + '">' + t + "</a>";
  return t;
}
export function inline(s: string) {
  let out = "", at = 0;
  for (const m of s.matchAll(LINK)) {
    out += bold(esc(s.slice(at, m.index)));
    out += m[0][0] === "`" ? "<code>" + esc(m[0].slice(1, -1)) + "</code>" : (m[1] ? picture : link)(m[2], (m[3] || m[4]).trim());
    at = m.index! + m[0].length;
  }
  return out + bold(esc(s.slice(at)));
}
export function md(src: string, depth = 0, shows?: Record<string, string> | null) {
  if (shows !== undefined) {
    const was = pics; pics = shows && typeof shows === "object" ? shows : null;
    try { return md(src, depth); } finally { pics = was; }
  }
  const lines = src.replace(/\r/g, "").split("\n"); let out = "", i = 0;
  while (i < lines.length) {
    const line = lines[i];
    /* a fenced code block, coloured when its language is known; its tag (```rust) is shown small in its corner. The
       tag sits on the code, not the <pre>: Knowledge.tsx finds code blocks by a bare <pre>. */
    const fm = line.trim().match(/^(`{3,})(.*)$/);
    if (fm) {
      const fence = fm[1], tag = fm[2].trim().split(/\s/)[0].toLowerCase().slice(0, 20), code: string[] = []; i++;
      const closeRe = new RegExp("^`{" + fence.length + ",}\\s*$");
      while (i < lines.length && !closeRe.test(lines[i].trim())) code.push(lines[i++]);
      i++;
      const lang = langOf(tag), text = code.join("\n");
      out += "<pre><code" + (tag ? ' data-lang="' + esc(tag) + '"' : "") + ">" + (lang ? highlight(text, lang) : esc(text)) + "</code></pre>";
      continue;
    }
    /* a quote: its lines without their > are markdown of their own (bounded recursion depth) */
    if (/^\s*>/.test(line)) {
      const q: string[] = [];
      while (i < lines.length && /^\s*>/.test(lines[i])) q.push(lines[i++].replace(/^\s*>\s?/, ""));
      out += "<blockquote>" + (depth >= 12 ? "<p>" + inline(q.join(" ")) + "</p>" : md(q.join("\n"), depth + 1)) + "</blockquote>"; continue;
    }
    if (/^#{1,4}\s/.test(line)) { out += "<h3>" + inline(line.replace(/^#{1,4}\s+/, "")) + "</h3>"; i++; continue; }
    if (/^\s*\|.*\|\s*$/.test(line) && i + 1 < lines.length && /^\s*\|[\s:|-]+\|\s*$/.test(lines[i + 1])) {
      const cells = (l: string) => l.trim().replace(/^\||\|$/g, "").split("|").map((c) => c.trim());
      let t = "<table><tr>" + cells(line).map((c) => "<th>" + inline(c) + "</th>").join("") + "</tr>"; i += 2;
      while (i < lines.length && /^\s*\|.*\|\s*$/.test(lines[i])) t += "<tr>" + cells(lines[i++]).map((c) => "<td>" + inline(c) + "</td>").join("") + "</tr>";
      out += t + "</table>"; continue;
    }
    const bullet = /^\s*[-*•]\s+/, num = /^\s*\d+[.)]\s+/;
    if (bullet.test(line) || num.test(line)) {
      const ordered = num.test(line), re = ordered ? num : bullet; let items = "";
      while (i < lines.length && re.test(lines[i])) items += "<li>" + inline(lines[i++].replace(re, "")) + "</li>";
      out += (ordered ? "<ol>" : "<ul>") + items + (ordered ? "</ol>" : "</ul>"); continue;
    }
    if (!line.trim()) { i++; continue; }
    const para = [line]; i++;
    while (i < lines.length && lines[i].trim() && !/^(`{3,}|#{1,4}\s|\s*[-*•]\s+|\s*\d+[.)]\s+|\s*\||\s*>)/.test(lines[i])) para.push(lines[i++]);
    out += "<p>" + inline(para.join(" ")) + "</p>";
  }
  return out;
}
/* Splits markdown into top-level blocks matching md()'s own block rules (fences, blockquotes, headings, tables, lists, paragraphs). */
export function splitMdBlocks(src: string): string[] {
  const lines = src.replace(/\r/g, "").split("\n");
  const blocks: string[] = [];
  let i = 0;
  while (i < lines.length) {
    const line = lines[i];
    const fm = line.trim().match(/^(`{3,})(.*)$/);
    if (fm) {
      const start = i++;
      const closeRe = new RegExp("^`{" + fm[1].length + ",}\\s*$");
      while (i < lines.length && !closeRe.test(lines[i].trim())) i++;
      if (i < lines.length) i++;
      blocks.push(lines.slice(start, i).join("\n"));
      continue;
    }
    if (/^\s*>/.test(line)) {
      const start = i;
      while (i < lines.length && /^\s*>/.test(lines[i])) i++;
      blocks.push(lines.slice(start, i).join("\n"));
      continue;
    }
    if (/^#{1,4}\s/.test(line)) {
      blocks.push(line);
      i++;
      continue;
    }
    if (/^\s*\|.*\|\s*$/.test(line) && i + 1 < lines.length && /^\s*\|[\s:|-]+\|\s*$/.test(lines[i + 1])) {
      const start = i;
      i += 2;
      while (i < lines.length && /^\s*\|.*\|\s*$/.test(lines[i])) i++;
      blocks.push(lines.slice(start, i).join("\n"));
      continue;
    }
    const bullet = /^\s*[-*•]\s+/, num = /^\s*\d+[.)]\s+/;
    if (bullet.test(line) || num.test(line)) {
      const re = num.test(line) ? num : bullet;
      const start = i;
      while (i < lines.length && re.test(lines[i])) i++;
      blocks.push(lines.slice(start, i).join("\n"));
      continue;
    }
    if (!line.trim()) { i++; continue; }
    const start = i++;
    while (i < lines.length && lines[i].trim() && !/^(`{3,}|#{1,4}\s|\s*[-*•]\s+|\s*\d+[.)]\s+|\s*\||\s*>)/.test(lines[i])) i++;
    blocks.push(lines.slice(start, i).join("\n"));
  }
  return blocks;
}
/* sentence case for words that arrive in lower case */
export function cap(s: string) { return s ? String(s).charAt(0).toUpperCase() + String(s).slice(1) : s; }
export const extOf = (name: string) => { const m = /\.([A-Za-z0-9]{1,5})$/.exec(name || ""); return m ? m[1].toLowerCase() : "file"; };
