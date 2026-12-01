import { open, sleep } from "./cdp.mjs";
const B = await open({ url: "http://127.0.0.1:8821/?t=x", prof: process.cwd() + "/prof", w: 1200, h: 750, dpr: 2 });
await sleep(3000);
await B.cursor();
const side = (n) => `[...document.querySelectorAll("button")].find(b => b.textContent.trim() === ${JSON.stringify(n)} && b.getBoundingClientRect().left < 232)`;
const n = await B.record("out/f-map", async () => {
  await sleep(900);
  B.mark("drag", 760, 400);
  await B.drag(840, 420, 600, 380, 1700); await sleep(500);
  await B.moveTo(700, 400, 700); B.mark("zoom", 700, 400);
  await B.wheel(-90, 10, 60); await sleep(1600);
  await B.wheel(90, 6, 60); await sleep(500);
  await B.click(side("Knowledge"), { ms: 900, mark: "knowledge" }); await sleep(2600);
  await B.drag(820, 360, 640, 420, 2000); await sleep(1800);
}, { maxWidth: 2400 });
console.log("frames", n, "ERR", B.errs);
B.close(); process.exit(0);
