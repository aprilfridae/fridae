/* The pages of a server's own page, and its search. Those Settings has too go by the same names (views.tsx). */
import { catalog } from "../settings/catalog";
import { PAGES } from "../settings/nav";
import { entries, search, type Entries, type Hit } from "../settings/search";
import type { Book } from "../settings/state";
import { icon16 as svg } from "../ui/icons";
import { toChat } from "./leave";

const theirs = (id: string, name?: string) => { const page = PAGES.find((p) => p.id === id)!; return { ...page, name: name || page.name }; };
export const book: Book = {
  nav: [
    { title: "Server", pages: [
      { id: "server", name: "Overview", icon: svg(<><rect x="2" y="2.5" width="12" height="4.5" rx="1.2" /><rect x="2" y="9" width="12" height="4.5" rx="1.2" /><path d="M4.75 4.75h.01M4.75 11.25h.01" /></>) },
      { id: "updates", name: "Updates", icon: svg(<><path d="M13.5 8a5.5 5.5 0 1 1-1.6-3.9" /><path d="M13.500 2v2.500H11" /></>) },
      { id: "logs", name: "Log", icon: svg(<path d="M3 3.500h10M3 6.500h10M3 9.500h6.500M3 12.500h8" />) },
      theirs("cleanup", "Storage & Cleanup"),
    ] },
    { title: "Work", pages: [
      theirs("ais"),
      { id: "bots", name: "Bots & routines", icon: svg(<><rect x="2.5" y="5" width="11" height="8" rx="2" /><path d="M8 2.250V5M5.750 8.500v1M10.250 8.500v1" /></>) },
      { id: "apps", name: "Integrations", icon: svg(<><path d="M6 2v3M10 2v3M4 5h8v2.500a4 4 0 0 1-8 0zM8 11.500V14" /></>) },
    ] },
    { title: "Plugins", pages: [theirs("plugins"), ...catalog] },
    { title: "Access", pages: [
      theirs("computers", "Computers"),
      { id: "access", name: "Sign-in", icon: svg(<><circle cx="5.250" cy="10.750" r="2.750" /><path d="M7.250 8.750 13 3M10.750 5.250l1.750 1.750" /></>) },
    ] },
    { title: "This browser", pages: [theirs("appearance")] },
  ],
  home: "server",
  // what Settings' parts call their pages
  legacy: { connections: "shorts", voice: "shorts", studio: "roblox", tools: "roblox", images: "ais", experts: "ais", github: "apps", remote: "computers", about: "updates" },
  targets: { github: "set-github", images: "set-ai-images", voice: "set-engine" },
  // the app's own settings are beside it, not in here
  away: (page) => toChat({ settings: page }),
};

/* The search: Settings' entries, on the page they are on here, and the server's own. */
const MOVED: Record<string, string> = { "set-bots": "bots", "set-github": "apps", "set-connections": "apps", "set-agy-fast": "apps", "set-check": "apps" };
const GONE = new Set(["set-computers", "set-rice"]);
const OWN: Entries = {
  server: [["cn-server", "Server status", "overview running uptime chats working health"], ["cn-running", "Restart", "start again stop reboot idle"], ["cn-address", "Address", "url link web open"], ["cn-disk", "Disk", "space free full"]],
  updates: [["cn-version", "Version and updates", "about upgrade release newer check"]],
  logs: [["cn-log", "Server log", "logs journal output problems"], ["cn-errors", "Errors", "failed problems diagnostics"]],
  bots: [["cn-routines", "Routines", "schedule cron jobs run now webhook every day"]],
  computers: [["set-computers", "Paired computers", "devices desktop laptop remove"], ["set-remote-pair", "Pairing code", "pair connect new computer"]],
  access: [["cn-link", "Sign-in link", "login one time phone another browser"], ["set-web-signout", "Sign out", "browser session lock"], ["cn-everywhere", "Sign out everywhere", "browsers sessions revoke"], ["cn-token", "Access token", "login link password way in"], ["cn-listens", "Reached from", "network port host lan tailscale"]],
};
const here = new Set(book.nav.flatMap((g) => g.pages.map((p) => p.id)));
const ALL: Entries = {};
for (const [page, list] of [...Object.entries(OWN), ...Object.entries(entries)])
  for (const one of list) {
    const at = page in OWN && OWN[page] === list ? page : MOVED[one[0]] || page;
    if (here.has(at) && (OWN[page] === list || !GONE.has(one[0]))) (ALL[at] ||= []).push(one);
  }
export const find = (query: string): Hit[] => search(ALL, query);
