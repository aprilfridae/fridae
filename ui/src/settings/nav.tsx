import { catalog } from "./catalog";
/* Settings pages and navigation groups. */
import type { JSX } from "preact";
import { icon16 as svg } from "../ui/icons";
export type Page = { id: string; name: string; icon: JSX.Element; lede?: string };
const market = {id: "plugins", name:"Marketplace", icon: svg(<><path d="M2 7v6.5h12V7M1.5 6 3 2.5h10L14.5 6a2.15 2.15 0 0 1-4.3 0 2.2 2.2 0 0 1-4.4 0 2.15 2.15 0 0 1-4.3 0ZM6 13.5V10h4v3.5"/></>)};
export const NAV: { title: string; pages: Page[] }[] = [
  { title: "App", pages: [
    { id: "general", name: "General", icon: svg(<><path d="M2 4.5h6.5M11.5 4.5H14M2 11.5h2.5M7.5 11.5H14" /><circle cx="10" cy="4.5" r="1.5" /><circle cx="6" cy="11.5" r="1.5" /></>), lede: "How new chats start, alerts, and where fridae keeps files." },
    { id: "appearance", name: "Appearance", icon: svg(<><circle cx="8" cy="8" r="5.5" /><path d="M8 2.5a5.5 5.5 0 0 1 0 11z" fill="currentColor" stroke="none" /></>), lede: "Light or dark, colours, text size and the sidebar." },
    { id: "workspaces", name: "Workspaces", icon: svg(<><circle cx="4" cy="3.5" r="1.6"/><circle cx="12" cy="5" r="1.6"/><circle cx="4" cy="12.5" r="1.6"/><path d="M4 5v6m8-4.4c0 4-4 5.9-6.4 5.9"/></>) },
    { id: "import", name: "Import chats", icon: svg(<><path d="M8 2v7.5M5 6.5l3 3 3-3" /><path d="M2.5 10v2.5a1 1 0 0 0 1 1h9a1 1 0 0 0 1-1V10" /></>), lede: "Bring chats from Claude, ChatGPT, T3 Code, OpenCode and the terminal into fridae." },
  ] },
  { title: "Intelligence", pages: [
    { id: "ais", name: "AIs", icon: svg(<><circle cx="4" cy="8" r="2" /><circle cx="12" cy="8" r="2" /><path d="M6 8h4" /></>), lede: "AI accounts, API keys, image generation and textures." },
    { id: "apps", name: "Connected apps", icon: svg(<><path d="M6 2v3M10 2v3M4 5h8v2.500a4 4 0 0 1-8 0zM8 11.500V14" /></>), lede: "The apps your Bots can use, like your mail and calendar." },
    { id: "memory", name: "Memory", icon: svg(<><path d="M3 2.500h7.500a2 2 0 0 1 2 2v9H5a2 2 0 0 1-2-2z" /><path d="M3 11.500a2 2 0 0 1 2-2h7.5" /></>), lede: "Read and save Markdown notes, manage saved chats and recover skills." },
    { id: "skills", name: "Skills", icon: svg(<><path d="M8 2l6 3-6 3-6-3z" /><path d="M2 8l6 3 6-3M2 11l6 3 6-3" /></>), lede: "One library of skills that every AI here uses: fridae's own, shipped, and local." },
  ] },
  {title:"Plugins", pages:[market, ...catalog]},
  { title: "System", pages: [
    { id: "computers", name: "Computers & Tools", icon: svg(<><rect x="1.5" y="3" width="8.5" height="6" rx="1" /><path d="M4 12h3.5M5.75 9v3" /><rect x="11.5" y="5.5" width="3" height="7" rx="0.8" /></>), lede: "Paired headless servers and computers, plus Studio, Blender, GitHub, and external tools." },
    { id: "cleanup", name: "Cleanup", icon: svg(<><path d="M3 4.5h10M5.5 4.5V3a1 1 0 0 1 1-1h3a1 1 0 0 1 1 1v1.5M4.5 4.5l.6 8.2a1 1 0 0 0 1 .8h3.8a1 1 0 0 0 1-.8l.6-8.2" /><path d="M6.75 7.5v3.5M9.25 7.5v3.5" /></>), lede: "See how much disk fridae's leftovers use, remove safe caches, and schedule automatic cleanup." },
    { id: "about", name: "About", icon: svg(<><circle cx="8" cy="8" r="5.5" /><path d="M8 7.500V11M8 5v.100" /></>), lede: "Version, updates, troubleshooting diagnostics, and quick-start examples." },
  ] },
];
export const PAGES: Page[] = NAV.flatMap((g) => g.pages);
