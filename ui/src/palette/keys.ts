/* Keyboard shortcut definitions, platform formatting, and event matching (T3 Code defaults, MIT; THIRD_PARTY.md). */
export const MAC = /mac|iphone|ipad|ipod/i.test(navigator.platform || navigator.userAgent);

export type Cmd = "palette" | "searchAll" | "find" | "newChat" | "newProject" | "changes" | "prevChat" | "nextChat" | "projects" | "lastProject" | "back" | "forward" | "settings" | "usage" | "routines" | "keys" | "overview" | "jump";
export type Shortcut = { cmd: Cmd; keys: string; what: string };

export const SHORTCUTS: Shortcut[] = [
  { cmd: "palette", keys: "mod+k", what: "Go to anything: chats, projects, settings and actions" },
  { cmd: "searchAll", keys: "mod+shift+f", what: "Search every chat" },
  { cmd: "find", keys: "mod+f", what: "Find in this chat, or a note on Overview" },
  { cmd: "changes", keys: "mod+d", what: "Show what this chat changed" },
  { cmd: "newChat", keys: "mod+n", what: "New chat" },
  { cmd: "newProject", keys: "mod+shift+n", what: "New project" },
  { cmd: "lastProject", keys: "ctrl+tab", what: "Go back and forth between your last two projects" },
  { cmd: "projects", keys: "mod+p", what: "Switch project" },
  { cmd: "back", keys: "mod+[", what: "Back" },
  { cmd: "forward", keys: "mod+]", what: "Forward" },
  { cmd: "prevChat", keys: "mod+shift+[", what: "Previous chat" },
  { cmd: "nextChat", keys: "mod+shift+]", what: "Next chat" },
  { cmd: "jump", keys: "mod+1…9", what: "Go to this project's first to ninth chat" },
  { cmd: "overview", keys: "mod+shift+o", what: "Overview" },
  { cmd: "usage", keys: "mod+u", what: "Stats" },
  { cmd: "routines", keys: "mod+j", what: "Scheduled jobs" },
  { cmd: "settings", keys: "mod+,", what: "Settings" },
  { cmd: "keys", keys: "mod+/", what: "Keyboard shortcuts" },
];

export const OLDER: { keys: string; what: string }[] = [
  { keys: "mod+enter", what: "Steer or queue (opposite of default while busy)" },
  { keys: "alt+enter", what: "Interrupt a busy chat and send" },
  { keys: "mod+shift+enter", what: "Steer the oldest queued message" },
  { keys: "alt+↑", what: "Edit the newest queued message" },
  { keys: "mod+=", what: "Bigger text" }, { keys: "mod+-", what: "Smaller text" }, { keys: "mod+0", what: "Text back to normal size" },
  { keys: "esc", what: "Close what is open" }, { keys: "esc esc", what: "Stop the turn" },
];

export function label(keys: string): string {
  const parts = keys.split("+"), key = parts.pop()!, has = (m: string) => parts.includes(m);
  if (keys.includes(" ")) return keys.split(" ").map(label).join(" ");
  const k = key === "esc" ? (MAC ? "esc" : "Esc") : key === "tab" ? "Tab" : key === "," ? "," : key.length === 1 ? key.toUpperCase() : key;
  if (MAC) return (has("ctrl") ? "⌃" : "") + (has("alt") ? "⌥" : "") + (has("shift") ? "⇧" : "") + (has("mod") ? "⌘" : "") + k;
  return [has("mod") || has("ctrl") ? "Ctrl" : "", has("alt") ? "Alt" : "", has("shift") ? "Shift" : "", k].filter(Boolean).join("+");
}
export const labelOf = (cmd: Cmd) => { const s = SHORTCUTS.find((x) => x.cmd === cmd); return s ? label(s.keys) : ""; };

const CODE_MAP: Record<string, string> = { BracketLeft: "[", BracketRight: "]", Comma: ",", Slash: "/", Period: "." };
function keyOf(e: KeyboardEvent): string {
  const c = e.code || "";
  if (/^Key[A-Z]$/.test(c)) return c.slice(3).toLowerCase();
  if (/^Digit[0-9]$/.test(c)) return c.slice(5);
  return CODE_MAP[c] || e.key.toLowerCase();
}

export function match(e: KeyboardEvent): { cmd: Cmd; n?: number } | null {
  if (e.isComposing) return null;
  // Control on a Mac too: Cmd+Tab belongs to the system.
  if (e.key === "Tab") return e.ctrlKey && !e.metaKey && !e.altKey ? { cmd: "lastProject" } : null;
  const mod = MAC ? e.metaKey : e.ctrlKey, other = MAC ? e.ctrlKey : e.metaKey;
  if (!mod || other || e.altKey) return null;
  const k = keyOf(e);
  if (!e.shiftKey && /^[1-9]$/.test(k)) return { cmd: "jump", n: +k };
  for (const s of SHORTCUTS) {
    if (s.cmd === "jump") continue;
    const parts = s.keys.split("+");
    if (parts[parts.length - 1] === k && parts.includes("shift") === e.shiftKey) return { cmd: s.cmd };
  }
  return null;
}
