// Only index labels and synonyms. Account names, paths, keys and notes stay out of search.
export type Hit = { page: string; target: string; title: string };
export type Entry = [id: string, title: string, keywords: string];
export type Entries = Record<string, Entry[]>;
export const entries: Entries = {
  general: [
    ["set-default-ai", "Default AI", "new chats start general assistant"],
    ["set-followup", "When a chat is busy", "follow up steer queue interrupt"],
    ["set-suggest", "Suggest the next message", "predict autocomplete prompt tab ghost"],
    ["set-alert", "Chat notifications", "desktop alerts example finished needs me"],
    ["set-background", "Keep running when closed", "background tray menu bar quit"],
    ["set-web-signout", "Browser session", "sign out lock web server"],
    ["set-console", "Server page", "console status restart log updates"],
    ["set-files", "Files and notes", "folders project notes"],
    ["set-output", "Output folder", "saved files models textures renders"],
    ["set-notes", "Original notes", "project folder house rules corrections"],
  ],
  appearance: [
    ["set-palette", "Color theme", "theme colors accent palette colour appearance follow system light dark mode display"],
    ["set-text-size", "Text size", "zoom font size scale"],
    ["set-motion", "Animations", "motion movement reduced effects performance slow lag cpu battery"],
    ["set-side-width", "Sidebar width", "wide narrow resize"],
    ["set-rice", "Custom themes and desktop", "css dotfiles transparency blur titlebar linux niri hyprland"],
  ],
  ais: [
    ["set-ais", "AI accounts", "ais install sign in out accounts providers claude chatgpt codex gemini antigravity opencode cursor cli"],
    ["set-env-keys", "API keys", "environment billing gateway"],
    ["set-ai-images", "Image generation", "textures gemini api key art"],
  ],
  memory: [
    ["set-markdown", "Markdown files", "memory notes profile preferences remember recall project.md user.md"],
    ["st-cleanup", "Skill recovery", "archived restore unused"],
    ["set-history", "Memory and skill changes", "memory history changes rules undo notes"],
    ["set-compact", "Chat compaction", "compact idle context"],
    ["set-saved", "Saved chats", "chat history retention restore sessions"],
    ["set-archived", "Archived chats", "archive restore"],
  ],
  skills: [
    ["set-your-skills", "Skills library", "local built in folder filter search"],
    ["set-import", "Import skills", "library scan"],
    ["set-sk-notes", "Check notes", "duplicate conflicts"],
  ],
  plugins: [["plugin-catalog", "Marketplace", "plugins official github install manage extensions"]],
  workspaces: [["workspace-choice", "Workspaces", "jj jujutsu git worktree branch agents isolation"], ["finished-work", "Finished work", "pull request pr merge main branch github direct"]],
  roblox: [["set-studio", "Roblox Studio and Blender", "plugins roblox projects studio bridge blender 3d mcp tools playtest captures logs output"]],
  shorts: [
    ["set-panels", "Shorts panel", "plugins optional dock video projects"],
    ["set-engine", "Renderer and voice", "shorts video renderer supertonic onnx caramel eleven labs tts speech tone chat replies"],
    ["set-publishing", "Publishing accounts", "connections sign in google meta youtube instagram tiktok reels shorts schedule"],
    ["set-elevenlabs", "ElevenLabs", "elevenlabs eleven labs voice tts api key speech narration audio music soundtrack sound effects sfx elevencreative sign in"],
  ],
  apps: [
    ["set-apps", "Connected apps", "integrations connections bots connect gmail mail google calendar drive slack notion github linear composio disconnect sign in again account access permission allow which bots"],
  ],
  computers: [
    ["set-computers", "Computers & Tools", "devices network"],
    ["set-remote-pair-with", "Pair another computer", "network tools connection laptop other computers tailscale address remote"],
    ["set-remote-host", "This computer", "devices name rename allow connections pairing code"],
    ["set-github", "GitHub", "git repository push"],
    ["set-bots", "Muse", "meta assistant bot pair phone bluetooth sdk token gadget"],
    ["set-bots", "ChatGPT dots", "dot openai bots duet claude other bot link connect webhook event plugin"],
    ["set-bots", "CLIs as Bots", "bots cli command line agent acp goose qwen kimi copilot muse code grok build add own program key"],
    ["set-bots", "Grok Bot", "bots xai agent browser cloud computer connected accounts gmail webhook mcp manager"],
    ["set-agy-fast", "Antigravity accelerator", "agy fast cli health"],
    ["set-earlier", "Earlier connections", "telegram discord slack alerts mcp webhooks website logins passwords remove"],
    ["set-check", "Check everything", "external tools other apps diagnostics"],
  ],
  cleanup: [
    ["set-cleanup-disk", "Disk cleanup", "cleanup storage disk space free leftovers cache logs releases"],
    ["set-cleanup-safe", "Safe leftovers", "cli session logs codex claude old releases deploy build caches cargo uv pnpm playwright codemap"],
    ["set-cleanup-optin", "Optional cleanup", "turns undo history stale worktrees git uncommitted unpushed model weights docker unused images"],
    ["set-cleanup-auto", "Automatic cleanup", "schedule interval days low disk threshold log"],
  ],
  about: [
    ["set-version", "Version and updates", "about upgrade release"],
    ["set-auto-update", "Update automatically", "auto updates"],
    ["set-update-channel", "Update channel", "dev stable release"],
    ["set-ui-sync", "LAN UI sync", "instant server hot refresh"],
    ["set-setup-wizard", "First setup wizard", "onboarding welcome install"],
    ["set-diagnostic", "Diagnostics", "troubleshooting report"],
    ["set-guide", "Quick guide", "examples prompt shortcuts how to"],
  ],
  import: [
    ["set-import-chats", "Import chats", "bring move threads sessions history claude chatgpt codex t3 code t3code opencode gemini cli terminal desktop folders projects"],
    ["set-import-export", "Import from an export file", "chats zip json chatgpt.com claude.ai web data export"],
  ],
};
const words = (s: string) => s.toLowerCase().replace(/[^a-z0-9]+/g, " ").trim();
const APP_ONLY = ["set-alert", "set-background", "set-import-export"], WEB_ONLY = ["set-web-signout", "set-console"];
export const searchSettings = (query: string, web?: boolean): Hit[] => search(entries, query, web ? APP_ONLY : web === false ? WEB_ONLY : []);
export function search(entries: Entries, query: string, without: string[] = []): Hit[] {
  const q = words(query);
  if (!q) return [];
  const parts = q.split(" ");
  const matches = [];
  for (const [page, items] of Object.entries(entries)) {
    for (const [target, title, aliases] of items) {
      if (without.includes(target)) continue;
      const name = words(title), full = name + " " + aliases;
      if (!parts.every(part => (part.length <= 2 ? full.split(" ").some(word => word.startsWith(part)) : full.includes(part)))) continue;
      matches.push({ page, target, title, rank: page === q ? -1 : name === q ? 0 : name.startsWith(q) ? 1 : name.includes(q) ? 2 : 3 });
    }
  }
  return matches.sort((a, b) => a.rank - b.rank);
}
