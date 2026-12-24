const ESC_TEST = /[&<>"]/;
const ESC_RE = /[&<>"]/g;
const ESC_MAP: Record<string, string> = { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" };
export const esc = (s: string) => (ESC_TEST.test(s) ? s.replace(ESC_RE, (c) => ESC_MAP[c]) : s);

const LANGS: Record<string, string> = Object.assign(Object.create(null), {
  luau: "luau", lua: "luau", rbxl: "", roblox: "luau",
  rust: "rust", rs: "rust",
  ts: "ts", tsx: "ts", mts: "ts", cts: "ts", typescript: "ts",
  js: "js", jsx: "js", mjs: "js", cjs: "js", javascript: "js", node: "js",
  py: "python", pyw: "python", pyi: "python", python: "python", python3: "python", py3: "python",
  json: "json", jsonc: "json", json5: "json", geojson: "json", webmanifest: "json",
  css: "css", scss: "css", less: "css",
  sh: "sh", bash: "sh", zsh: "sh", shell: "sh", console: "sh", shellsession: "sh", fish: "sh", ksh: "sh", command: "sh",
  bashrc: "sh", zshrc: "sh", profile: "sh", zprofile: "sh", bash_profile: "sh", envrc: "sh",
});

export function langOf(pathOrFence: string): string {
  const s = String(pathOrFence || "").trim().toLowerCase().replace(/^[`~]+/, "").split(/[\s{,]/)[0];
  if (!s) return "";
  if (Object.prototype.hasOwnProperty.call(LANGS, s)) return LANGS[s];
  const name = s.replace(/[?#].*$/, "").split(/[\\/]/).pop() || "";
  const dot = name.lastIndexOf(".");
  if (dot >= 0) {
    const ext = name.slice(dot + 1);
    if (Object.prototype.hasOwnProperty.call(LANGS, ext)) return LANGS[ext];
  }
  return "";
}

const words = (s: string) => new Set(s.split(" "));
type Rule = [string | null, RegExp, string];
type Lang = {
  kw: Set<string>;
  ty: Set<string>;
  caps?: boolean;
  calls?: boolean;
  rules: Rule[];
  defs?: Set<string>;
  starBlock?: boolean;
  rustMacro?: boolean;
  byChar?: ([string | null, RegExp][] | null)[];
};

const R = (src: string, flags = "") => new RegExp(src, "y" + flags);
const SLASH_BLOCK = R("/\\*[\\s\\S]*?(?:\\*/|$)"), SLASH_LINE = R("//[^\\n]*");
const DQ = R('"(?:\\\\[\\s\\S]|[^"\\\\\\n])*(?:"|$)', "m"), SQ = R("'(?:\\\\[\\s\\S]|[^'\\\\\\n])*(?:'|$)", "m");
const BT = R("`(?:\\\\[\\s\\S]|[^`\\\\])*(?:`|$)");
const NUM = R("(?:0[xX][\\da-fA-F_]+|0[bB][01_]+|0[oO][0-7_]+|(?:\\d[\\d_]*\\.?[\\d_]*|\\.\\d[\\d_]*)(?:[eE][+-]?\\d+)?)\\w*");
const SPACE = R("\\s+");
const GENERIC_CALL_RE = /^\s*<[\w\s,<>&']*>\s*\(/;
const CAPS_RE = /^[A-Z][a-z0-9]\w*$|^[A-Z]$/;
const LEAD_SPACE_RE = /^\s*/;

const DIGITS = "0123456789";
const ALPHA = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
const NUM_CH = DIGITS + ".";

const JS_KW = "break case catch class const continue debugger default delete do else export extends finally for function if import in instanceof let new return super switch this throw try typeof var void while with yield async await of static get set from as null undefined true false NaN Infinity";
const JS_TY = "Array Promise Object String Number Boolean Map Set WeakMap Date Error RegExp JSON Math Symbol BigInt console window document globalThis process require module exports";
const JS_RULES: Rule[] = [
  ["hl-c", SLASH_BLOCK, "/"], ["hl-c", SLASH_LINE, "/"],
  ["hl-s", DQ, '"'], ["hl-s", SQ, "'"], ["hl-s", BT, "`"], ["hl-n", NUM, NUM_CH],
];

const LANG: Record<string, Lang> = Object.assign(Object.create(null), {
  rust: {
    kw: words("as async await break const continue crate dyn else enum extern false fn for if impl in let loop match mod move mut pub ref return self Self static struct super trait true type unsafe use where while yield macro_rules union"),
    ty: words("i8 i16 i32 i64 i128 isize u8 u16 u32 u64 u128 usize f32 f64 bool char str"),
    caps: true, defs: words("fn"), starBlock: true, rustMacro: true,
    rules: [
      ["hl-c", SLASH_BLOCK, "/"], ["hl-c", SLASH_LINE, "/"],
      ["hl-s", R('b?r(#*)"[\\s\\S]*?(?:"\\1|$)'), "br"],
      ["hl-s", R('b?"(?:\\\\[\\s\\S]|[^"\\\\])*(?:"|$)'), 'b"'],
      ["hl-s", R("b?'(?:\\\\(?:x[\\da-fA-F]{2}|u\\{[\\da-fA-F]{1,6}\\}|.)|[^'\\\\\\n])'"), "b'"],
      ["hl-t", R("'[A-Za-z_]\\w*\\b(?!')"), "'"],
      ["hl-n", NUM, NUM_CH],
      ["hl-t", R("#!?\\[[^\\]\\n]*\\]?"), "#"],
    ],
  },
  ts: {
    kw: words(JS_KW + " interface type enum implements namespace declare readonly private protected public abstract keyof infer is satisfies asserts unique override"),
    ty: words(JS_TY + " string number boolean any unknown never void object bigint symbol Record Partial Readonly Pick Omit ReturnType"),
    caps: true, defs: words("function"), starBlock: true,
    rules: [...JS_RULES, ["hl-f", R("@[A-Za-z_$][\\w$.]*"), "@"]],
  },
  js: { kw: words(JS_KW), ty: words(JS_TY), caps: true, defs: words("function"), starBlock: true, rules: JS_RULES },
  python: {
    kw: words("False None True and as assert async await break class continue def del elif else except finally for from global if import in is lambda nonlocal not or pass raise return try while with yield match case self cls"),
    ty: words("int float str bytes bool list dict set tuple object type print len range open isinstance issubclass super enumerate zip map filter sorted reversed min max sum any all abs round repr Exception ValueError TypeError KeyError IndexError RuntimeError OSError"),
    caps: true, defs: words("def"),
    rules: [
      ["hl-c", R("#[^\\n]*"), "#"],
      ["hl-s", R("[rRbBuUfF]{0,2}(?:\"\"\"[\\s\\S]*?(?:\"\"\"|$)|'''[\\s\\S]*?(?:'''|$))"), "rRbBuUfF\"'"],
      ["hl-s", R("[rRbBuUfF]{0,2}(?:\"(?:\\\\[\\s\\S]|[^\"\\\\\\n])*(?:\"|$)|'(?:\\\\[\\s\\S]|[^'\\\\\\n])*(?:'|$))", "m"), "rRbBuUfF\"'"],
      ["hl-n", NUM, NUM_CH], ["hl-f", R("@[A-Za-z_][\\w.]*"), "@"],
    ],
  },
  luau: {
    kw: words("and break do else elseif end false for function if in local nil not or repeat return then true until while continue export type typeof self"),
    ty: words("number boolean any never unknown game workspace script plugin shared Instance Vector3 Vector2 CFrame Color3 UDim UDim2 Enum BrickColor Ray TweenInfo NumberRange NumberSequence ColorSequence Region3 RaycastParams task math string table coroutine debug os utf8 bit32 buffer print warn error assert pcall xpcall require ipairs pairs next select tostring tonumber setmetatable getmetatable rawget rawset rawequal unpack"),
    caps: true, calls: true, defs: words("function"),
    rules: [
      ["hl-c", R("--\\[(=*)\\[[\\s\\S]*?(?:\\]\\1\\]|$)"), "-"], ["hl-c", R("--[^\\n]*"), "-"],
      ["hl-s", R("\\[(=*)\\[[\\s\\S]*?(?:\\]\\1\\]|$)"), "["],
      ["hl-s", DQ, '"'], ["hl-s", SQ, "'"], ["hl-s", BT, "`"], ["hl-n", NUM, NUM_CH],
    ],
  },
  json: {
    kw: words("true false null"), ty: new Set(),
    rules: [
      ["hl-c", SLASH_BLOCK, "/"], ["hl-c", SLASH_LINE, "/"],
      ["hl-t", R('"(?:\\\\.|[^"\\\\\\n])*"(?=\\s*:)'), '"'], ["hl-s", DQ, '"'],
      ["hl-n", R("-?\\d+(?:\\.\\d+)?(?:[eE][+-]?\\d+)?\\b"), "-" + DIGITS],
    ],
  },
  css: {
    kw: words("important inherit initial unset revert none auto"), ty: new Set(), starBlock: true,
    rules: [
      ["hl-c", SLASH_BLOCK, "/"], ["hl-s", DQ, '"'], ["hl-s", SQ, "'"],
      ["hl-k", R("@[\\w-]+"), "@"], ["hl-k", R("!important\\b"), "!"],
      ["hl-n", R("#[\\da-fA-F]{3,8}\\b(?![\\w-])"), "#"], ["hl-t", R("--[\\w-]+"), "-"],
      ["hl-t", R("[A-Za-z-][\\w-]*(?=\\s*:(?![^;{}\\n]{0,120}\\{)(?!:))"), ALPHA + "-"],
      ["hl-n", R("-?(?:\\d+\\.?\\d*|\\.\\d+)(?:%|[a-zA-Z]+)?"), "-" + NUM_CH],
      ["hl-f", R("[A-Za-z-][\\w-]*(?=\\()"), ALPHA + "-"], [null, R("[.#&:]+[A-Za-z_-][\\w-]*"), ".#&:"],
    ],
  },
  sh: {
    kw: words("if then else elif fi for while until do done case esac in function return export local readonly declare unset shift exit break continue select time source alias set"),
    ty: new Set(),
    rules: [
      ["hl-c", R("(?:^|(?<=[\\s;|&(]))#[^\\n]*", "m"), "#"],
      ["hl-s", R("'[^']*(?:'|$)"), "'"], ["hl-s", R('"(?:\\\\[\\s\\S]|[^"\\\\])*(?:"|$)'), '"'],
      ["hl-t", R("\\$(?:\\{[^}\\n]*\\}?|[A-Za-z_]\\w*|[0-9#?@*$!-])"), "$"],
      ["hl-n", R("\\b\\d+\\b"), DIGITS],
      ["hl-f", R("(?:(?<=^|[|;&(`]|&&|\\|\\||\\$\\()[ \\t]*|(?<=^[ \\t]{0,32}(?:sudo|exec|time|nohup)[ \\t]{1,32})|(?<=^[ \\t]{0,32}[$%][ \\t]{0,32}))[A-Za-z_./~][\\w./~+-]*", "m"), " \t" + ALPHA + "_./~"],
    ],
  },
});

for (const key in LANG) {
  const L = LANG[key];
  const table: ([string | null, RegExp][] | null)[] = new Array(128).fill(null);
  for (const [cls, re, chars] of L.rules) {
    for (let k = 0; k < chars.length; k++) {
      const cc = chars.charCodeAt(k);
      if (cc < 128) (table[cc] || (table[cc] = [])).push([cls, re]);
    }
  }
  L.byChar = table;
}

const isAsciiSpace = (c: number) => c === 32 || c === 9 || c === 10 || c === 13 || c === 12 || c === 11;
const isWordStart = (c: number) => (c >= 65 && c <= 90) || (c >= 97 && c <= 122) || c === 95 || c === 36;
const isWordChar = (c: number) => (c >= 65 && c <= 90) || (c >= 97 && c <= 122) || (c >= 48 && c <= 57) || c === 95 || c === 36;
const isRustWordChar = (c: number) => (c >= 65 && c <= 90) || (c >= 97 && c <= 122) || (c >= 48 && c <= 57) || c === 95;

function isCallAhead(code: string, from: number): boolean {
  const limit = Math.min(code.length, from + 40);
  let p = from;
  while (p < limit && isAsciiSpace(code.charCodeAt(p))) p++;
  if (p >= limit) return false;
  const c = code.charCodeAt(p);
  if (c === 40) return true; // (
  if (c === 58) return p + 2 < limit && code.charCodeAt(p + 1) === 58 && code.charCodeAt(p + 2) === 60; // ::<
  if (c === 60) return GENERIC_CALL_RE.test(code.slice(from, limit));
  return false;
}

function classify(lang: Lang, w: string, code: string, endIdx: number, prev: string): string | null {
  if (lang.kw.has(w)) return "hl-k";
  if (lang.defs?.has(prev)) return "hl-f";
  if (lang.calls) {
    const call = isCallAhead(code, endIdx);
    if (call && !lang.ty.has(w)) return "hl-f";
    if (lang.ty.has(w)) return "hl-t";
    if (lang.caps) {
      const c0 = w.charCodeAt(0);
      if (c0 >= 65 && c0 <= 90 && CAPS_RE.test(w)) return "hl-t";
    }
    return call ? "hl-f" : null;
  }
  if (lang.ty.has(w)) return "hl-t";
  if (lang.caps) {
    const c0 = w.charCodeAt(0);
    if (c0 >= 65 && c0 <= 90 && CAPS_RE.test(w)) return "hl-t";
  }
  return isCallAhead(code, endIdx) ? "hl-f" : null;
}

const span = (cls: string | null, s: string) => (cls ? `<span class="${cls}">${esc(s)}</span>` : esc(s));

function midComment(code: string, lang: Lang): number {
  if (!lang.starBlock || code.includes("\n")) return 0;
  const close = code.indexOf("*/"), open = code.indexOf("/*");
  if (close >= 0 && (open < 0 || open > close)) return close + 2;
  return /^\s*\*(?!=)(?:\s|\*|$)/.test(code) && open < 0 ? code.length : 0;
}

// Safe checkpoint: end of a line after a token that cannot look ahead across \n.
// Safe boundary chars right before whitespace-to-\n: ; { } ( ) ] , or after a comment/newline.
const isSafeBoundaryChar = (c: number) =>
  c === 59 || c === 123 || c === 125 || c === 40 || c === 41 || c === 93 || c === 44 || c === 10;

export type StreamHlDomState = { lang: string; pos: number; childCount: number; prefix: string };

type StreamHlCache = { lang: string; cpPos: number; cpPrefix: string; cpOut: string };
const HL_LRU = new Map<string, string>();
const HL_LRU_MAX = 256;
let streamCache: StreamHlCache | null = null;
let lastHlLang = "", lastHlCode = "", lastHlOut = "";

function scanTokens(
  L: Lang,
  resolved: string,
  code: string,
  i: number,
  emitPlain: (s: string) => void,
  emitSpan: (cls: string, s: string, asciiIdent?: boolean) => void,
  onCheckpoint: (safePos: number) => void,
) {
  let plain = "", prev = "", canCheckpoint = false;
  const byChar = L.byChar!, len = code.length, rustMacro = !!L.rustMacro;
  const safeStr = resolved !== "json" && resolved !== "sh", safeColon = resolved === "python";

  outer: while (i < len) {
    const ch = code.charCodeAt(i);
    const rules = ch < 128 ? byChar[ch] : null;
    if (rules) {
      for (let r = 0; r < rules.length; r++) {
        const [cls, re] = rules[r];
        re.lastIndex = i;
        const m = re.exec(code);
        if (m?.[0].length) {
          const m0 = m[0], c0 = m0.charCodeAt(0);
          let tok = m0;
          if (c0 === 32 || c0 === 9 || c0 === 10 || c0 === 13) {
            const lead = LEAD_SPACE_RE.exec(m0)![0];
            plain += lead;
            tok = m0.slice(lead.length);
          }
          if (cls) {
            if (plain) { emitPlain(plain); plain = ""; }
            emitSpan(cls === "hl-f" && L.kw.has(tok) ? "hl-k" : cls, tok, false);
          } else {
            plain += tok;
          }
          i += m0.length; prev = "";
          canCheckpoint = cls === "hl-c" || cls === "hl-n" || (safeStr && cls === "hl-s" && i < len);
          continue outer;
        }
      }
    }
    if (isAsciiSpace(ch)) {
      let j = i + 1, lastNl = ch === 10 ? i : -1;
      while (j < len && isAsciiSpace(code.charCodeAt(j))) {
        if (code.charCodeAt(j) === 10) lastNl = j;
        j++;
      }
      if (lastNl >= 0 && canCheckpoint && prev === "" && !byChar[32]) {
        plain += code.slice(i, lastNl + 1);
        if (plain) { emitPlain(plain); plain = ""; }
        onCheckpoint(lastNl + 1);
        if (lastNl + 1 < j) plain += code.slice(lastNl + 1, j);
      } else {
        plain += code.slice(i, j);
      }
      i = j;
      continue;
    }
    if (ch > 127) {
      SPACE.lastIndex = i;
      const sp = SPACE.exec(code);
      if (sp) { plain += sp[0]; i += sp[0].length; continue; }
    }
    if (isWordStart(ch)) {
      let j = i + 1;
      while (j < len && isWordChar(code.charCodeAt(j))) j++;
      if (rustMacro && ch !== 36) {
        let mj = i + 1;
        while (mj < j && isRustWordChar(code.charCodeAt(mj))) mj++;
        if (mj === j && j < len && code.charCodeAt(j) === 33) {
          let p = j + 1;
          while (p < len && isAsciiSpace(code.charCodeAt(p))) p++;
          const nc = p < len ? code.charCodeAt(p) : 0;
          if (nc === 40 || nc === 91 || nc === 123) {
            const tok = code.slice(i, j + 1);
            if (plain) { emitPlain(plain); plain = ""; }
            emitSpan(L.kw.has(tok) ? "hl-k" : "hl-f", tok, true);
            i = j + 1; prev = ""; canCheckpoint = false;
            continue;
          }
        }
      }
      const w = code.slice(i, j);
      const cls = classify(L, w, code, j, prev);
      if (cls) { if (plain) { emitPlain(plain); plain = ""; } emitSpan(cls, w, true); } else plain += w;
      i = j; prev = w; canCheckpoint = false;
      continue;
    }
    let pEnd = i + 1, lastSafePunct = isSafeBoundaryChar(ch) || (safeColon && ch === 58);
    while (pEnd < len) {
      const pc = code.charCodeAt(pEnd);
      if (pc > 127 || isAsciiSpace(pc) || isWordStart(pc) || byChar[pc]) break;
      lastSafePunct = isSafeBoundaryChar(pc) || (safeColon && pc === 58);
      pEnd++;
    }
    plain += code.slice(i, pEnd);
    i = pEnd; prev = ""; canCheckpoint = lastSafePunct;
  }
  if (plain) emitPlain(plain);
}

/** Highlight code directly into an existing `<code>` element with line checkpoint reuse. */
export function highlightStreamInto(codeEl: HTMLElement, code: string, lang: string, cp: StreamHlDomState): void {
  const resolved = lang ? (LANG[lang] ? lang : langOf(lang)) : "";
  const L = resolved ? LANG[resolved] : undefined;
  code = String(code ?? "");
  if (!L || code.length > 50_000) {
    if (cp.lang === "" && codeEl.childNodes.length === 1 && code.length >= cp.pos && code.startsWith(cp.prefix)) {
      if (code.length > cp.pos) {
        codeEl.childNodes[0].textContent = code;
        cp.pos = code.length;
        cp.prefix = code;
      }
      return;
    }
    codeEl.textContent = code;
    cp.lang = "";
    cp.pos = code.length;
    cp.childCount = code ? 1 : 0;
    cp.prefix = code;
    return;
  }

  let startPos = 0, lastSafePos = 0, prevPos = cp.pos;
  if (cp.lang === resolved && cp.pos > 0 && code.length >= cp.pos && code.startsWith(cp.prefix)) {
    if (cp.childCount === 0) codeEl.textContent = "";
    else while (codeEl.childNodes.length > cp.childCount) codeEl.lastChild!.remove();
    startPos = cp.pos;
    lastSafePos = cp.pos;
  } else {
    codeEl.textContent = "";
    cp.lang = resolved;
    cp.pos = 0;
    cp.childCount = 0;
    cp.prefix = "";
    prevPos = 0;
    startPos = midComment(code, L);
    if (startPos) {
      const sp = document.createElement("span");
      sp.className = "hl-c";
      sp.appendChild(document.createTextNode(code.slice(0, startPos)));
      codeEl.appendChild(sp);
    }
  }

  scanTokens(
    L,
    resolved,
    code,
    startPos,
    (s) => { codeEl.appendChild(document.createTextNode(s)); },
    (cls, s) => {
      const sp = document.createElement("span");
      sp.className = cls;
      sp.appendChild(document.createTextNode(s));
      codeEl.appendChild(sp);
    },
    (safePos) => {
      lastSafePos = safePos;
      cp.pos = safePos;
      cp.childCount = codeEl.childNodes.length;
    },
  );
  if (lastSafePos > prevPos) cp.prefix = code.slice(0, lastSafePos);
}

export function highlight(code: string, lang: string): string {
  const resolved = LANG[lang] ? lang : langOf(lang);
  const L = LANG[resolved];
  code = String(code ?? "");
  if (!L || code.length > 50_000) return esc(code);

  if (resolved === lastHlLang && code === lastHlCode) return lastHlOut;

  let out = "", startPos = 0, lastSafePos = 0, lastSafeOut = "", usedStream = false;
  if (
    streamCache &&
    streamCache.lang === resolved &&
    streamCache.cpPos > 0 &&
    code.length >= streamCache.cpPos &&
    code.startsWith(streamCache.cpPrefix)
  ) {
    startPos = streamCache.cpPos;
    out = streamCache.cpOut;
    lastSafePos = startPos;
    lastSafeOut = out;
    usedStream = true;
  } else {
    const lruKey = resolved + "\0" + code;
    const cached = HL_LRU.get(lruKey);
    if (cached !== undefined) {
      lastHlLang = resolved; lastHlCode = code; lastHlOut = cached;
      return cached;
    }
    startPos = midComment(code, L);
    if (startPos) out += span("hl-c", code.slice(0, startPos));
  }

  scanTokens(
    L,
    resolved,
    code,
    startPos,
    (s) => { out += esc(s); },
    (cls, s, asciiIdent) => { out += `<span class="${cls}">${asciiIdent ? s : esc(s)}</span>`; },
    (safePos) => { lastSafePos = safePos; lastSafeOut = out; },
  );

  if (lastSafePos > 0) {
    if (!streamCache || streamCache.lang !== resolved || streamCache.cpPos !== lastSafePos || !code.startsWith(streamCache.cpPrefix)) {
      streamCache = { lang: resolved, cpPos: lastSafePos, cpPrefix: code.slice(0, lastSafePos), cpOut: lastSafeOut };
    }
  }
  if (!usedStream) {
    if (HL_LRU.size >= HL_LRU_MAX) HL_LRU.clear();
    HL_LRU.set(resolved + "\0" + code, out);
  }
  lastHlLang = resolved; lastHlCode = code; lastHlOut = out;
  return out;
}
