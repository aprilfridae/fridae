const esc = (s: string) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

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
type Lang = { kw: Set<string>; ty: Set<string>; caps?: boolean; calls?: boolean; rules: [string | null, RegExp][]; defs?: Set<string>; starBlock?: boolean };

const R = (src: string, flags = "") => new RegExp(src, "y" + flags);
const SLASH_BLOCK = R("/\\*[\\s\\S]*?(?:\\*/|$)"), SLASH_LINE = R("//[^\\n]*");
const DQ = R('"(?:\\\\[\\s\\S]|[^"\\\\\\n])*(?:"|$)', "m"), SQ = R("'(?:\\\\[\\s\\S]|[^'\\\\\\n])*(?:'|$)", "m");
const BT = R("`(?:\\\\[\\s\\S]|[^`\\\\])*(?:`|$)");
const NUM = R("(?:0[xX][\\da-fA-F_]+|0[bB][01_]+|0[oO][0-7_]+|(?:\\d[\\d_]*\\.?[\\d_]*|\\.\\d[\\d_]*)(?:[eE][+-]?\\d+)?)\\w*");
const WORD = R("[A-Za-z_$][\\w$]*"), SPACE = R("\\s+");

const JS_KW = "break case catch class const continue debugger default delete do else export extends finally for function if import in instanceof let new return super switch this throw try typeof var void while with yield async await of static get set from as null undefined true false NaN Infinity";
const JS_TY = "Array Promise Object String Number Boolean Map Set WeakMap Date Error RegExp JSON Math Symbol BigInt console window document globalThis process require module exports";
const JS_RULES: [string | null, RegExp][] = [["hl-c", SLASH_BLOCK], ["hl-c", SLASH_LINE], ["hl-s", DQ], ["hl-s", SQ], ["hl-s", BT], ["hl-n", NUM]];

const LANG: Record<string, Lang> = Object.assign(Object.create(null), {
  rust: {
    kw: words("as async await break const continue crate dyn else enum extern false fn for if impl in let loop match mod move mut pub ref return self Self static struct super trait true type unsafe use where while yield macro_rules union"),
    ty: words("i8 i16 i32 i64 i128 isize u8 u16 u32 u64 u128 usize f32 f64 bool char str"),
    caps: true, defs: words("fn"), starBlock: true,
    rules: [
      ["hl-c", SLASH_BLOCK], ["hl-c", SLASH_LINE],
      ["hl-s", R('b?r(#*)"[\\s\\S]*?(?:"\\1|$)')], ["hl-s", R('b?"(?:\\\\[\\s\\S]|[^"\\\\])*(?:"|$)')],
      ["hl-s", R("b?'(?:\\\\(?:x[\\da-fA-F]{2}|u\\{[\\da-fA-F]{1,6}\\}|.)|[^'\\\\\\n])'")],
      ["hl-t", R("'[A-Za-z_]\\w*\\b(?!')")], ["hl-n", NUM],
      ["hl-f", R("[A-Za-z_]\\w*!(?=\\s*[([{])")], ["hl-t", R("#!?\\[[^\\]\\n]*\\]?")],
    ],
  },
  ts: {
    kw: words(JS_KW + " interface type enum implements namespace declare readonly private protected public abstract keyof infer is satisfies asserts unique override"),
    ty: words(JS_TY + " string number boolean any unknown never void object bigint symbol Record Partial Readonly Pick Omit ReturnType"),
    caps: true, defs: words("function"), starBlock: true,
    rules: [...JS_RULES, ["hl-f", R("@[A-Za-z_$][\\w$.]*")]],
  },
  js: { kw: words(JS_KW), ty: words(JS_TY), caps: true, defs: words("function"), starBlock: true, rules: JS_RULES },
  python: {
    kw: words("False None True and as assert async await break class continue def del elif else except finally for from global if import in is lambda nonlocal not or pass raise return try while with yield match case self cls"),
    ty: words("int float str bytes bool list dict set tuple object type print len range open isinstance issubclass super enumerate zip map filter sorted reversed min max sum any all abs round repr Exception ValueError TypeError KeyError IndexError RuntimeError OSError"),
    caps: true, defs: words("def"),
    rules: [
      ["hl-c", R("#[^\\n]*")],
      ["hl-s", R("[rRbBuUfF]{0,2}(?:\"\"\"[\\s\\S]*?(?:\"\"\"|$)|'''[\\s\\S]*?(?:'''|$))")],
      ["hl-s", R("[rRbBuUfF]{0,2}(?:\"(?:\\\\[\\s\\S]|[^\"\\\\\\n])*(?:\"|$)|'(?:\\\\[\\s\\S]|[^'\\\\\\n])*(?:'|$))", "m")],
      ["hl-n", NUM], ["hl-f", R("@[A-Za-z_][\\w.]*")],
    ],
  },
  luau: {
    kw: words("and break do else elseif end false for function if in local nil not or repeat return then true until while continue export type typeof self"),
    ty: words("number boolean any never unknown game workspace script plugin shared Instance Vector3 Vector2 CFrame Color3 UDim UDim2 Enum BrickColor Ray TweenInfo NumberRange NumberSequence ColorSequence Region3 RaycastParams task math string table coroutine debug os utf8 bit32 buffer print warn error assert pcall xpcall require ipairs pairs next select tostring tonumber setmetatable getmetatable rawget rawset rawequal unpack"),
    caps: true, calls: true, defs: words("function"),
    rules: [
      ["hl-c", R("--\\[(=*)\\[[\\s\\S]*?(?:\\]\\1\\]|$)")], ["hl-c", R("--[^\\n]*")],
      ["hl-s", R("\\[(=*)\\[[\\s\\S]*?(?:\\]\\1\\]|$)")], ["hl-s", DQ], ["hl-s", SQ], ["hl-s", BT], ["hl-n", NUM],
    ],
  },
  json: {
    kw: words("true false null"), ty: new Set(),
    rules: [
      ["hl-c", SLASH_BLOCK], ["hl-c", SLASH_LINE],
      ["hl-t", R('"(?:\\\\.|[^"\\\\\\n])*"(?=\\s*:)')], ["hl-s", DQ], ["hl-n", R("-?\\d+(?:\\.\\d+)?(?:[eE][+-]?\\d+)?\\b")],
    ],
  },
  css: {
    kw: words("important inherit initial unset revert none auto"), ty: new Set(), starBlock: true,
    rules: [
      ["hl-c", SLASH_BLOCK], ["hl-s", DQ], ["hl-s", SQ],
      ["hl-k", R("@[\\w-]+")], ["hl-k", R("!important\\b")],
      ["hl-n", R("#[\\da-fA-F]{3,8}\\b(?![\\w-])")], ["hl-t", R("--[\\w-]+")],
      ["hl-t", R("[A-Za-z-][\\w-]*(?=\\s*:(?![^;{}\\n]{0,120}\\{)(?!:))")],
      ["hl-n", R("-?(?:\\d+\\.?\\d*|\\.\\d+)(?:%|[a-zA-Z]+)?")],
      ["hl-f", R("[A-Za-z-][\\w-]*(?=\\()")], [null, R("[.#&:]+[A-Za-z_-][\\w-]*")],
    ],
  },
  sh: {
    kw: words("if then else elif fi for while until do done case esac in function return export local readonly declare unset shift exit break continue select time source alias set"),
    ty: new Set(),
    rules: [
      ["hl-c", R("(?:^|(?<=[\\s;|&(]))#[^\\n]*", "m")],
      ["hl-s", R("'[^']*(?:'|$)")], ["hl-s", R('"(?:\\\\[\\s\\S]|[^"\\\\])*(?:"|$)')],
      ["hl-t", R("\\$(?:\\{[^}\\n]*\\}?|[A-Za-z_]\\w*|[0-9#?@*$!-])")], ["hl-n", R("\\b\\d+\\b")],
      ["hl-f", R("(?:(?<=^|[|;&(`]|&&|\\|\\||\\$\\()[ \\t]*|(?<=^[ \\t]{0,32}(?:sudo|exec|time|nohup)[ \\t]{1,32})|(?<=^[ \\t]{0,32}[$%][ \\t]{0,32}))[A-Za-z_./~][\\w./~+-]*", "m")],
    ],
  },
});

function classify(lang: Lang, w: string, rest: string, prev: string): string | null {
  if (lang.kw.has(w)) return "hl-k";
  if (lang.defs?.has(prev)) return "hl-f";
  const call = /^\s*(?:\(|::<|<[\w\s,<>&']*>\s*\()/.test(rest);
  if (lang.calls && call && !lang.ty.has(w)) return "hl-f";
  if (lang.ty.has(w) || (lang.caps && /^[A-Z][a-z0-9]\w*$|^[A-Z]$/.test(w))) return "hl-t";
  return call ? "hl-f" : null;
}

const span = (cls: string | null, s: string) => (cls ? `<span class="${cls}">${esc(s)}</span>` : esc(s));

function midComment(code: string, lang: Lang): number {
  if (!lang.starBlock || code.includes("\n")) return 0;
  const close = code.indexOf("*/"), open = code.indexOf("/*");
  if (close >= 0 && (open < 0 || open > close)) return close + 2;
  return /^\s*\*(?!=)(?:\s|\*|$)/.test(code) && open < 0 ? code.length : 0;
}

export function highlight(code: string, lang: string): string {
  const L = LANG[lang] || LANG[langOf(lang)];
  code = String(code ?? "");
  if (!L || code.length > 50_000) return esc(code);
  let out = "", i = midComment(code, L), plain = "", prev = "";
  if (i) out += span("hl-c", code.slice(0, i));
  const flush = () => { if (plain) { out += esc(plain); plain = ""; } };
  outer: while (i < code.length) {
    for (const [cls, re] of L.rules) {
      re.lastIndex = i;
      const m = re.exec(code);
      if (m?.[0].length) {
        const lead = /^\s*/.exec(m[0])![0], tok = m[0].slice(lead.length);
        plain += lead; flush();
        out += span(cls === "hl-f" && L.kw.has(tok) ? "hl-k" : cls, tok);
        i += m[0].length; prev = "";
        continue outer;
      }
    }
    SPACE.lastIndex = i;
    const sp = SPACE.exec(code);
    if (sp) { plain += sp[0]; i += sp[0].length; continue; }
    WORD.lastIndex = i;
    const w = WORD.exec(code);
    if (w) {
      const cls = classify(L, w[0], code.slice(i + w[0].length, i + w[0].length + 40), prev);
      if (cls) { flush(); out += span(cls, w[0]); } else plain += w[0];
      i += w[0].length; prev = w[0];
      continue;
    }
    plain += code[i++];
    if (!/\s/.test(code[i - 1])) prev = "";
  }
  flush();
  return out;
}
