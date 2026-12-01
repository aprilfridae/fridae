// The README's stills, at 1440x900 and twice the pixels, into out/st/.
import { open, sleep } from "./cdp.mjs";
import { mkdirSync } from "node:fs";
const W = 1440, H = 900;
const B = await open({ url: "http://127.0.0.1:8821/?t=s", prof: process.cwd() + "/prof", w: W, h: H, dpr: 2 });
const rail = (x) => `document.elementFromPoint(${x}, ${H - 25}).closest("button")`;
const proj = (n) => `[...document.querySelectorAll("button.proj")].find(b => b.textContent.startsWith(${JSON.stringify(n)}))`;
const row = (n) => `[...document.querySelectorAll(".s-row")].find(b => b.textContent.trim().startsWith(${JSON.stringify(n)}))`;
const side = (n) => `[...document.querySelectorAll("button")].find(b => b.textContent.trim() === ${JSON.stringify(n)} && b.getBoundingClientRect().left < 232)`;
const lab = (n) => `[...document.querySelectorAll("button")].find(b => (b.getAttribute("aria-label") || "").startsWith(${JSON.stringify(n)}))`;
const O = "out/st/";
mkdirSync(O, { recursive: true });
// Overview (the chats' star map)
await B.ev(`${rail(64)}.click()`); await sleep(800);
await B.ev(`${side("Chats")}.click()`); await sleep(3500);
await B.shot(O + "overview.jpg", "jpeg");
// Knowledge
await B.ev(`${side("Knowledge")}.click()`); await sleep(6000);
await B.shot(O + "knowledge.jpg", "jpeg");
// chat
await B.ev(`${rail(28)}.click()`); await sleep(800);
await B.ev(`${proj("Skyline Obby")}.click()`); await sleep(500);
await B.ev(`${row("Lava stage")}.click()`); await sleep(2000);
await B.shot(O + "chat.png");
// the palette, empty, over the chat
await B.key("k", "KeyK", 75, 4); await sleep(1200);
await B.shot(O + "palette.png");
await B.key("Escape", "Escape", 27); await sleep(500);
// a chat in the light theme, then back to dark
await B.ev(`${rail(100)}.click()`); await sleep(800);
await B.ev(`${side("Appearance")}.click()`); await sleep(800);
await B.ev(`${lab("Use Graphite in light mode")}.click()`); await sleep(800);
await B.ev(`${rail(28)}.click()`); await sleep(800);
if (!(await B.ev(`!!${row("Coin shop")}`))) { await B.ev(`${proj("Skyline Obby")}.click()`); await sleep(500); }
await B.ev(`${row("Coin shop")}.click()`); await sleep(2000);
await B.shot(O + "chat-light.png");
await B.ev(`${rail(100)}.click()`); await sleep(800);
await B.ev(`${side("Appearance")}.click()`); await sleep(800);
await B.ev(`${lab("Use Fridae in dark mode")}.click()`); await sleep(800);
console.log("ERR", B.errs.slice(0, 3));
B.close(); process.exit(0);
