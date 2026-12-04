/* The app's keyboard shortcuts, in one list: the palette shows each one's keys beside it, and Keyboard shortcuts (in
   the palette, or Command+/) lists them all. The keys follow T3 Code's defaults where it has the same command (MIT; see
   THIRD_PARTY.md: packages/shared/src/keybindings.ts), so hands that know one know the other. "mod" is Command on a Mac
   and Ctrl elsewhere; every modifier must be as written (Command+Shift+F is not Command+F). */

export const MAC = /mac|iphone|ipad|ipod/i.test(navigator.platform || navigator.userAgent);

export type Cmd = "palette" | "searchAll" | "find" | "newChat" | "newProject" | "changes" | "prevChat" | "nextChat" | "settings" | "usage" | "routines" | "keys" | "overview" | "jump";
export type Shortcut = { cmd: Cmd; keys: string; what: string };

/* in the order Keyboard shortcuts lists them */
export const SHORTCUTS: Shortcut[] = [
  { cmd: "palette", keys: "mod+k", what: "Go to anything: chats, projects, settings and actions" },
  { cmd: "searchAll", keys: "mod+shift+f", what: "Search every chat" },
  { cmd: "find", keys: "mod+f", what: "Find in this chat, or a note on Overview" },
  { cmd: "changes", keys: "mod+d", what: "Show what this chat changed" },
  { cmd: "newChat", keys: "mod+n", what: "New chat" },
  { cmd: "newProject", keys: "mod+shift+n", what: "New project" },
  { cmd: "prevChat", keys: "mod+shift+[", what: "Previous chat" },
  { cmd: "nextChat", keys: "mod+shift+]", what: "Next chat" },
  { cmd: "jump", keys: "mod+1…9", what: "Go to this project's first to ninth chat" },
  { cmd: "overview", keys: "mod+shift+o", what: "Overview" },
  { cmd: "usage", keys: "mod+u", what: "Usage" },
  { cmd: "routines", keys: "mod+j", what: "Routines" },
  { cmd: "settings", keys: "mod+,", what: "Settings" },
  { cmd: "keys", keys: "mod+/", what: "Keyboard shortcuts" },
];
/* the ones already there before this list, shown with it so it is the whole story */
export const OLDER: { keys: string; what: string }[] = [
  { keys: "mod+enter", what: "Steer or queue (opposite of default while busy)" },
  { keys: "mod+shift+enter", what: "Steer the oldest queued message" },
  { keys: "alt+↑", what: "Edit the newest queued message" },
  { keys: "mod+=", what: "Bigger text" }, { keys: "mod+-", what: "Smaller text" }, { keys: "mod+0", what: "Text back to normal size" },
  { keys: "esc", what: "Close what is open" },
];

/* how a shortcut is written: ⌘⇧F on a Mac (in ⌃⌥⇧⌘ order, no gaps), Ctrl+Shift+F elsewhere */
export function label(keys: string): string {
  const parts = keys.split("+"), key = parts.pop()!, has = (m: string) => parts.includes(m);
  const k = key === "esc" ? (MAC ? "esc" : "Esc") : key === "," ? "," : key.length === 1 ? key.toUpperCase() : key;
  if (MAC) return (has("ctrl") ? "⌃" : "") + (has("alt") ? "⌥" : "") + (has("shift") ? "⇧" : "") + (has("mod") ? "⌘" : "") + k;
  return [has("mod") || has("ctrl") ? "Ctrl" : "", has("alt") ? "Alt" : "", has("shift") ? "Shift" : "", k].filter(Boolean).join("+");
}
export const labelOf = (cmd: Cmd) => { const s = SHORTCUTS.find((x) => x.cmd === cmd); return s ? label(s.keys) : ""; };

/* the key pressed, by where it is on the keyboard when the letter does not say (Shift turns [ into { on most layouts,
   and a non-English layout may put another letter there) */
function keyOf(e: KeyboardEvent): string {
  const c = e.code || "";
  if (/^Key[A-Z]$/.test(c)) return c.slice(3).toLowerCase();
  if (/^Digit[0-9]$/.test(c)) return c.slice(5);
  return ({ BracketLeft: "[", BracketRight: "]", Comma: ",", Slash: "/", Period: "." } as Record<string, string>)[c] || e.key.toLowerCase();
}

/* the command this key press is, if any: { cmd, n } (n: 1 to 9 for "jump") */
export function match(e: KeyboardEvent): { cmd: Cmd; n?: number } | null {
  if (e.isComposing) return null;
  const mod = MAC ? e.metaKey : e.ctrlKey, other = MAC ? e.ctrlKey : e.metaKey;
  if (!mod || other || e.altKey) return null;
  const k = keyOf(e);
  if (!e.shiftKey && /^[1-9]$/.test(k)) return { cmd: "jump", n: +k };
  for (const s of SHORTCUTS) {
    if (s.cmd === "jump") continue;
    const parts = s.keys.split("+"), key = parts[parts.length - 1];
    if (key === k && parts.includes("shift") === e.shiftKey) return { cmd: s.cmd };
  }
  return null;
}
