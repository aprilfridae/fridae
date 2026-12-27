import type { Ai } from "./store";

export const ALL_AIS: Ai[] = [
  ["claude", "Claude", "Claude Code", "Install Claude Code from claude.com/claude-code and sign in once."],
  ["gemini", "Gemini", "Google's Antigravity tool", "Install Antigravity's command-line tool (agy) from antigravity.google."],
  ["chatgpt", "ChatGPT", "OpenAI's Codex tool", "Install Codex from chatgpt.com/codex, then sign in to it here."],
  ["cursor", "Cursor", "the Cursor Agent tool", "Install the Cursor Agent command-line tool from cursor.com/cli."],
  ["opencode", "OpenCode", "OpenCode's command-line tool", "Install OpenCode from opencode.ai. fridae signs in to it on its own, below."],
];

/* Derive setup progress from this computer's capabilities, including older LAN peers. */
export function readyProviders(a: any): string[] {
  return Object.keys(a.installed || {}).filter(id => {
    if (id.includes(":") || !a.installed[id] || (Array.isArray(a.offered) && !a.offered.includes(id))) return false;
    if (id === "opencode") return !!a.opencode?.signed_in?.length && a.opencode.known !== false && a.opencode.checked !== false && a.opencode.login?.state !== "waiting";
    const s = a.sign_in?.[id];
    return s?.offered && !s.verify && !s.expired && s.state === "in" && s.login?.state !== "waiting";
  });
}

export function setupBusy(a: any): boolean {
  if (a?.install?.now || a?.install?.waiting?.length || a?.opencode?.login?.state === "waiting") return true;
  if (a?.installed?.opencode && a.opencode?.checked === false && (a.opencode.known === false || a.opencode.login?.state === "done")) return true;
  return Object.keys(a?.sign_in || {}).some(id => {
    const s = a.sign_in[id];
    return s?.login?.state === "waiting" || (a.installed?.[id.split(":")[0]] && s?.offered && s.checked === false && (s.state === "unknown" || s.login?.state === "done"));
  });
}

export function canRetrySignIn(s: any): boolean {
  return !!s?.offered && s.state === "unknown" && !!s.checked && !s.verify && s.login?.state !== "waiting";
}

const ORDER = ["claude", "chatgpt", "gemini", "opencode", "cursor"];

// Some CLIs can be installed and signed in here but cannot run local chats.
export function setupChoices(a: any, mine: Ai[]): Ai[] {
  const offered: string[] = Array.isArray(a?.offered) ? a.offered : mine.map(x => x[0]);
  const available = new Set([...offered, ...(a?.install?.can || [])]);
  const ids = [...ORDER, ...mine.map(x => x[0]).filter(id => !ORDER.includes(id))];
  return ids.filter(id => available.has(id))
    .map(id => mine.find(x => x[0] === id) || ALL_AIS.find(x => x[0] === id))
    .filter((x): x is Ai => !!x);
}

export function providerAction(a: any, id: string) {
  const install = a?.install;
  if (!a?.installed?.[id]) {
    if (install?.now === id) return "installing";
    if (install?.waiting?.includes(id)) return "queued";
    if (!install?.can?.includes(id)) return "manual";
    return install.done?.[id]?.ok === false ? "retry" : "install";
  }
  const oc = id === "opencode";
  const s = oc ? a.opencode : a.sign_in?.[id];
  if (s?.login?.state === "waiting") return "resume";
  if (s?.verify) return "verify";
  if (oc) {
    if (s?.pending) return "pending";
    if (s?.known === false && !s.checked) return "checking";
    if (s?.known !== false && s?.signed_in?.length && s.checked !== false) return "connected";
    if (s?.checked === false && s?.login?.state === "done") return "checking";
  } else {
    if (s?.state === "in" && !s.expired) return "connected";
    if (!s?.offered) return "manual";
    if (s.state === "unknown" && !s.checked && s.login?.state !== "failed") return "checking";
  }
  return "login";
}

export function firstDefault(ready: string[], current: string, chosen: string) {
  return [chosen, current, ...ready].find(id => ready.includes(id)) || "";
}
