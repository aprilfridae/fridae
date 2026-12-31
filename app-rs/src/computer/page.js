/* What the computer knows of a page. It runs in a world of its own beside the page's scripts: they can neither see it nor
   change what it answers, and it leaves nothing in the page. One copy stays with each document, so a ref means the same
   element for as long as that document is there. */
globalThis.fridae ??= (() => {
  const seen = new WeakMap(), byId = new Map();
  let last = 0;
  const flat = (s) => (s || "").replace(/[\s\u00a0]+/g, " ").trim();
  const cut = (s, n) => (s.length > n ? s.slice(0, n - 1) + "…" : s);
  const idOf = (el) => { let id = seen.get(el); if (!id) { id = ++last; seen.set(el, id); byId.set(id, new WeakRef(el)); } return id; };
  const at = (id) => { const el = byId.get(id)?.deref(); return el && el.isConnected ? el : null; };
  const kids = (el) => el.shadowRoot ? el.shadowRoot.childNodes : el.tagName === "SLOT" && el.assignedNodes().length ? el.assignedNodes() : el.childNodes;
  const up = (n) => n.assignedSlot || n.parentElement || (n.getRootNode() instanceof ShadowRoot ? n.getRootNode().host : null);

  const drawn = (el) => {
    if (el.checkVisibility && !el.checkVisibility({ checkOpacity: false, checkVisibilityCSS: true })) return false;
    if (el.getAttribute("aria-hidden") === "true" && !el.matches("input,textarea,select,button,a[href]")) return false;
    return true;
  };
  const sized = (el) => [...el.getClientRects()].some((r) => r.width > 1 && r.height > 1);

  const ROLES = new Set(["button", "link", "checkbox", "radio", "switch", "tab", "menuitem", "menuitemcheckbox", "menuitemradio", "option", "combobox", "textbox", "searchbox", "slider", "spinbutton", "treeitem"]);
  const SECRET = /pass(word|code|phrase)?|secret|cvc|cvv|card.?num|security.?code|one.?time|\botp\b|\bpin\b/i;
  const kindOf = (el) => {
    const t = el.tagName, role = el.getAttribute("role");
    if (t === "INPUT") {
      const k = (el.type || "text").toLowerCase();
      if (k === "hidden") return "";
      return { checkbox: "checkbox", radio: "radio", submit: "button", button: "button", reset: "button", image: "button", file: "file", range: "slider" }[k] || (k === "text" ? "textbox" : k + " box");
    }
    if (t === "TEXTAREA") return "textbox";
    if (t === "SELECT") return "select";
    if (role && ROLES.has(role)) return role;
    if (t === "BUTTON" || t === "SUMMARY") return "button";
    if (t === "A" && el.hasAttribute("href")) return "link";
    if (el.isContentEditable && !el.parentElement?.isContentEditable) return "textbox";
    if (el.hasAttribute("onclick") || (el.tabIndex >= 0 && el.hasAttribute("tabindex") && t !== "BODY" && t !== "IFRAME")) return "clickable";
    return "";
  };
  const labelled = (el) => (el.getAttribute("aria-labelledby") || "").split(/\s+/).map((id) => id && el.getRootNode().getElementById?.(id)?.innerText).filter(Boolean).join(" ");
  const nameOf = (el) => {
    const own = el.matches("input,textarea,select");
    const label = own && el.labels ? [...el.labels].map((l) => l.innerText).join(" ") : "";
    const pic = () => [...el.querySelectorAll("img[alt],svg title,[aria-label]")].map((x) => x.getAttribute("alt") || x.getAttribute("aria-label") || x.textContent).join(" ");
    const said = own && /^(submit|button|reset)$/.test(el.type) ? el.value || el.type : "";
    return cut(flat(el.getAttribute("aria-label")) || flat(labelled(el)) || flat(label) || flat(said) || (own ? "" : flat(el.innerText)) || flat(el.getAttribute("placeholder")) || flat(el.getAttribute("title")) || flat(el.getAttribute("alt")) || flat(pic()) || flat(el.getAttribute("name")), 120);
  };
  const secret = (el) => el.type === "password" || (el.matches("input") && SECRET.test([el.autocomplete, el.name, el.id, el.placeholder, el.getAttribute("aria-label")].join(" ")));
  const stateOf = (el, kind) => {
    const out = [];
    if (kind === "select") {
      out.push(`= ${JSON.stringify(cut(flat(el.selectedOptions[0]?.label), 60))}`);
      const all = [...el.options].map((o) => cut(flat(o.label), 40));
      out.push(`options: ${all.slice(0, 25).join(" | ")}${all.length > 25 ? ` | … ${all.length - 25} more` : ""}`);
    } else if (/box$/.test(kind) && kind !== "checkbox") {
      const v = "value" in el ? el.value : el.innerText;
      if (v) out.push(secret(el) ? "(filled in, hidden)" : `= ${JSON.stringify(cut(flat(v), 120))}`);
    }
    if (el.checked === true || el.getAttribute("aria-checked") === "true") out.push("checked");
    if (el.getAttribute("aria-selected") === "true") out.push("selected");
    const open = el.getAttribute("aria-expanded");
    if (open) out.push(open === "true" ? "open" : "closed");
    if (el.disabled || el.getAttribute("aria-disabled") === "true") out.push("disabled");
    if (el.required) out.push("required");
    if (el.matches(":invalid") && el.value) out.push("not valid: " + cut(flat(el.validationMessage), 80));
    if (el.getRootNode().activeElement === el) out.push("focused");
    return out.join(", ");
  };

  /* The page as lines: its words in order, and what can be pressed or filled in with a ref in front. A new document counts on
     from `after`, so that a ref of an earlier page never means something else on this one. */
  function read(tag, after) {
    last ||= after;
    const lines = [], frames = [];
    let words = "";
    const flush = () => { const t = flat(words); words = ""; if (t) lines.push(t); };
    const walk = (n) => {
      if (n.nodeType === 3) { words += n.data; return; }
      if (n.nodeType !== 1) return;
      const t = n.tagName;
      if (/^(SCRIPT|STYLE|NOSCRIPT|TEMPLATE|HEAD|META|LINK)$/.test(t) || !drawn(n)) return;
      if (t === "IFRAME" || t === "FRAME") { if (sized(n)) { flush(); frames.push(lines.length); lines.push({ frame: idOf(n) }); } return; }
      if (t === "BR") { flush(); return; }
      const kind = kindOf(n);
      if (kind && (sized(n) || (n.matches("input") && n.labels?.length))) {
        // (a row that can be pressed and holds buttons of its own is read through, not swallowed)
        const whole = kind !== "clickable" || !n.querySelector("a[href],button,input,select,textarea,[role=button]");
        flush();
        const say = `[${tag}${idOf(n)}] ${kind}${whole ? ` ${JSON.stringify(nameOf(n))}` : ""}`;
        const more = stateOf(n, kind);
        lines.push(more ? `${say} ${more}` : say);
        if (whole) return;
      }
      const block = !/^inline/.test(getComputedStyle(n).display) && t !== "SLOT";
      if (block) flush();
      const h = /^H([1-6])$/.exec(t);
      if (h) { const s = flat(n.innerText); if (s && !n.querySelector("a[href],button")) { lines.push("#".repeat(+h[1]) + " " + s); return; } }
      if (t === "IMG") { const a = flat(n.alt); if (a) lines.push(`(picture: ${cut(a, 100)})`); }
      for (const k of kids(n)) walk(k);
      if (t === "TD" || t === "TH") words += " · "; else if (block) flush();
    };
    if (document.body) walk(document.body);
    flush();
    const tidy = lines.map((l) => (typeof l === "string" ? l.replace(/( · )+$/, "") : l)).filter((l, i, all) => l && l !== all[i - 1]);
    return { lines: tidy, last };
  }

  /* Brings an element into view and says where to press it, or why it can't be. */
  function aim(id) {
    let el = at(id);
    if (!el) return { gone: true };
    if (el.matches("input[type=checkbox],input[type=radio]") && !sized(el) && el.labels?.length) el = el.labels[0];
    if (el.disabled || el.getAttribute("aria-disabled") === "true") return { why: "it is disabled" };
    const off = (r) => r.top < 0 || r.left < 0 || r.bottom > innerHeight || r.right > innerWidth;
    if (off(el.getBoundingClientRect())) el.scrollIntoView({ block: "center", inline: "center", behavior: "instant" });
    const r = [...el.getClientRects()].filter((q) => q.width > 1 && q.height > 1).sort((a, b) => b.width * b.height - a.width * a.height)[0];
    if (!r) return { why: "it is not visible" };
    const clamp = (v, lo, hi) => Math.min(Math.max(v, lo), hi);
    const x = clamp(r.left + r.width / 2, 1, innerWidth - 2), y = clamp(r.top + r.height / 2, 1, innerHeight - 2);
    let hit = document.elementFromPoint(x, y);
    while (hit?.shadowRoot) { const in_ = hit.shadowRoot.elementFromPoint(x, y); if (!in_ || in_ === hit) break; hit = in_; }
    let n = hit;
    while (n && n !== el) n = up(n);
    const label = hit?.closest?.("label");
    if (hit && !n && !el.contains(hit) && !(label && label.control === el)) return { why: `${JSON.stringify(cut(nameOf(hit) || hit.tagName.toLowerCase(), 60))} is in front of it` };
    return { x, y, link: el.closest?.("a[target=_blank]") ? true : undefined };
  }

  /* Ready for typing: focused, with what is in it selected so that it is replaced. */
  function hold(id, keep) {
    const el = at(id);
    if (!el) return { gone: true };
    if (el.disabled || el.readOnly) return { why: "it can't be changed" };
    const kind = kindOf(el);
    if (kind === "select") return { select: true };
    if (kind === "file") return { why: "it takes a file: use give_file" };
    if (/^(checkbox|radio|switch|button|link)$/.test(kind)) return { why: `it is a ${kind}: click it` };
    el.scrollIntoView({ block: "center", behavior: "instant" });
    el.focus();
    if (!keep) {
      if (el.select && el.type !== "number" && !/^(date|time|month|week|datetime-local|color)$/.test(el.type)) el.select();
      else if (el.select) { try { el.select(); } catch {} }
      else { const s = getSelection(), r = document.createRange(); r.selectNodeContents(el); s.removeAllRanges(); s.addRange(r); }
    }
    const set = /^(date|time|month|week|datetime-local|color|range)$/.test(el.type);
    return { ok: true, set, secret: secret(el), one: el.maxLength === 1 };
  }
  const change = (el, v) => {
    const p = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(el), "value");
    p?.set ? p.set.call(el, v) : (el.value = v);
    el.dispatchEvent(new Event("input", { bubbles: true }));
    el.dispatchEvent(new Event("change", { bubbles: true }));
  };
  function put(id, v) { const el = at(id); if (!el) return { gone: true }; change(el, v); return { ok: el.value === v }; }
  function choose(id, want) {
    const el = at(id);
    if (!el) return { gone: true };
    const w = flat(want).toLowerCase(), all = [...el.options];
    const o = all.find((x) => flat(x.label).toLowerCase() === w) || all.find((x) => x.value.toLowerCase() === w) || all.find((x) => flat(x.label).toLowerCase().includes(w));
    if (!o) return { why: `it has no option ${JSON.stringify(cut(want, 60))}` };
    if (o.disabled) return { why: "that option is disabled" };
    el.focus();
    change(el, o.value);
    return { ok: true };
  }
  /* the box for a file behind a ref: itself, or the one its label belongs to */
  const fileBox = (id) => { const el = at(id), box = el?.matches("input") ? el : el?.closest("label")?.control || el?.querySelector?.("input[type=file]"); return box?.type === "file" ? box : undefined; };
  const holds = (id) => { const el = at(id); return el ? { is: "value" in el ? el.value : el.innerText } : { gone: true }; };

  /* The boxes of a sign-in form in this document: who, the password, a code. */
  function signIn() {
    const all = [];
    const go = (root) => { for (const el of root.querySelectorAll("*")) { if (el.matches("input")) all.push(el); if (el.shadowRoot) go(el.shadowRoot); } };
    go(document);
    const free = all.filter((el) => drawn(el) && sized(el) && !el.disabled && !el.readOnly);
    const about = (el) => [el.autocomplete, el.name, el.id, el.placeholder, el.getAttribute("aria-label"), ...[...(el.labels || [])].map((l) => l.innerText)].join(" ");
    const texty = (el) => /^(text|email|tel|number|search|)$/.test(el.type);
    const pass = free.filter((el) => el.type === "password" && !/new-password/.test(el.autocomplete));
    const isCode = (el) => texty(el) && (/one-time-code/.test(el.autocomplete) || /\b(otp|totp|2fa|mfa|tfa|authenticat\w*|verification|one.?time|passcode|security code|auth.?code|\d.?digit)\b/i.test(about(el).replace(/[_-]/g, " ")));
    const code = free.filter(isCode);
    const isWho = (el) => texty(el) && el.type !== "search" && !isCode(el);
    /* without a password beside it, a name or address is only a sign-in's when its form or its page says so: a newsletter
       and an order form ask for the same */
    const SIGN = /sign[\s_-]?(in|on)|log[\s_-]?(in|on)\b|\bauth|\bsso\b|anmeld|einlogg|connexion|connecter|iniciar sesi|accedi|entrar|inloggen|zaloguj|войти|ログイン|サインイン|登录|登入|로그인/i;
    const signs = (el) => SIGN.test([location.pathname, document.title, el.form ? el.form.innerText : "", ...[...document.querySelectorAll("h1,h2")].map((h) => h.innerText)].join(" "));
    const named = free.filter((el) => isWho(el) && (el.type === "email" || /user|e-?mail|login|account|phone|identifier/i.test(about(el))) && (pass.length || signs(el)));
    const before = pass[0] && free.filter((el) => isWho(el) && el.compareDocumentPosition(pass[0]) & 4).pop();
    const who = (pass[0] && named.filter((el) => el.form === pass[0].form)[0]) || named[0] || before || null;
    return { who: who && idOf(who), pass: pass.length ? idOf(pass[0]) : null, several: pass.length > 1, code: code.map(idOf), done: who ? who.value : "" };
  }

  /* Resolves once the document has been still for a moment, or after `most`. */
  const still = (quiet, most) => new Promise((ok) => {
    const t0 = Date.now();
    let t = Date.now();
    const w = new MutationObserver(() => { t = Date.now(); });
    w.observe(document, { subtree: true, childList: true, attributes: true, characterData: true });
    const look = setInterval(() => {
      const now = Date.now();
      if ((document.readyState === "complete" && now - t >= quiet) || now - t0 >= most) { clearInterval(look); w.disconnect(); ok({ ready: document.readyState }); }
    }, 40);
  });
  const has = (text) => !!document.body && flat(document.body.innerText).toLowerCase().includes(flat(text).toLowerCase());
  const scroll = (id, dx, dy) => {
    const from = id ? at(id) : document.scrollingElement;
    if (!from) return { gone: true };
    let el = from;
    while (el && el !== document.scrollingElement && !(el.scrollHeight > el.clientHeight + 4 && /auto|scroll/.test(getComputedStyle(el).overflowY))) el = up(el);
    el ||= document.scrollingElement;
    el.scrollBy({ left: dx * el.clientWidth * 0.85, top: dy * el.clientHeight * 0.85, behavior: "instant" });
    return { at: Math.round(el.scrollTop), of: Math.round(el.scrollHeight - el.clientHeight) };
  };
  return { read, aim, hold, put, choose, holds, fileBox, signIn, still, has, scroll, frameOf: (id) => at(id) };
})();
