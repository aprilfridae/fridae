// A small driver for the README's pictures: a headless Chrome on the demo mock, a visible cursor that glides to what it
// clicks, typing at a person's pace, stills, and screencast recordings (frames with their times).
import { spawn } from "node:child_process";
import { mkdirSync, writeFileSync, rmSync } from "node:fs";

const SHELL = process.env.HOME + "/Library/Caches/ms-playwright/chromium-1255/chrome-mac-arm64/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing";
export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

export async function open({ w = 1440, h = 900, dpr = 2, url, port = 9341, prof }) {
  rmSync(prof, { recursive: true, force: true });
  const ch = spawn(SHELL, ["--headless=new", "--use-angle=metal", "--enable-gpu-rasterization", "--ignore-gpu-blocklist", "--no-first-run", "--no-default-browser-check", "--remote-debugging-port=" + port, `--window-size=${w},${h}`, "--user-data-dir=" + prof, "--hide-scrollbars", "--force-color-profile=srgb", "about:blank"], { stdio: "ignore" });
  let ws;
  for (let i = 0; i < 60 && !ws; i++) {
    try { const l = await (await fetch(`http://127.0.0.1:${port}/json`)).json(); const p = l.find((x) => x.type === "page"); if (p) ws = new WebSocket(p.webSocketDebuggerUrl); } catch (e) {}
    if (!ws) await sleep(250);
  }
  await new Promise((r) => (ws.onopen = r));
  let id = 0; const wait = {}, handlers = [], errs = [];
  ws.onmessage = (m) => {
    const d = JSON.parse(m.data);
    if (d.id && wait[d.id]) { wait[d.id](d); delete wait[d.id]; }
    if (d.method === "Runtime.exceptionThrown") errs.push(JSON.stringify(d.params.exceptionDetails).slice(0, 300));
    if (d.method) handlers.forEach((f) => f(d));
  };
  const send = (method, params = {}) => new Promise((r) => { const n = ++id; wait[n] = r; ws.send(JSON.stringify({ id: n, method, params })); });
  const ev = async (expr) => { const r = await send("Runtime.evaluate", { expression: expr, awaitPromise: true, returnByValue: true }); if (r.result && r.result.exceptionDetails) return "ERR " + JSON.stringify(r.result.exceptionDetails).slice(0, 300); return r.result && r.result.result ? r.result.result.value : r; };
  await send("Runtime.enable"); await send("Page.enable");
  await send("Emulation.setDeviceMetricsOverride", { width: w, height: h, deviceScaleFactor: dpr, mobile: false });
  await send("Page.navigate", { url }); await sleep(3500);

  let cx = w * 0.62, cy = h * 0.55;
  const marks = [];   // [name, time (s, the screencast's clock), x, y]: where the camera should look, and when
  const B = {
    mark(name, x = cx, y = cy) { marks.push([name, Date.now() / 1000, x, y]); },
    send, ev, errs, w, h,
    async cursor() {
      // a plain arrow that follows the moves below; drawn above everything, never in the way of a click
      await ev(`(() => { if (document.getElementById("rd-cur")) return; const d = document.createElement("div"); d.id = "rd-cur";
        d.innerHTML = '<svg width="22" height="22" viewBox="0 0 22 22" style="display:block;transform-origin:3px 2px"><path d="M3 2 L3 17 L7.2 13.2 L10 19.5 L12.6 18.4 L9.9 12.2 L15.5 12.2 Z" fill="#fff" stroke="#000" stroke-width="1.3" stroke-linejoin="round"/></svg>';
        d.style.cssText = "position:fixed;left:0;top:0;z-index:2147483647;pointer-events:none;transform:translate(${cx}px,${cy}px);filter:drop-shadow(0 1px 2px rgba(0,0,0,.45));transition:none";
        document.documentElement.appendChild(d); })()`);
    },
    async hideCursor() { await ev(`(() => { const d = document.getElementById("rd-cur"); if (d) d.remove(); })()`); },
    async moveTo(x, y, ms = 650) {
      // eased glide, with real mouse moves so hover states show
      // paced by the clock, not by steps: each step's round trip to the page no longer slows the glide
      const sx = cx, sy = cy, t0 = Date.now();
      for (;;) {
        const t = Math.min(1, (Date.now() - t0) / ms), e = t < 0.5 ? 4 * t * t * t : 1 - Math.pow(-2 * t + 2, 3) / 2;
        cx = sx + (x - sx) * e; cy = sy + (y - sy) * e;
        await ev(`(() => { const d = document.getElementById("rd-cur"); if (d) d.style.transform = "translate(${cx}px,${cy}px)"; })()`);
        await send("Input.dispatchMouseEvent", { type: "mouseMoved", x: cx, y: cy });
        if (t >= 1) break;
        await sleep(8);
      }
    },
    async where(js) {
      // js: an expression giving an element; its middle, or null
      return await ev(`(() => { const el = (${js}); if (!el) return null; el.scrollIntoView({ block: "nearest" }); const r = el.getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()`);
    },
    async click(js, { ms = 650, pause = 140, mark } = {}) {
      const at = await B.where(js);
      if (!at) throw new Error("not found: " + js);
      if (mark) B.mark(mark + ":go", at[0], at[1]);
      await B.moveTo(at[0], at[1], ms); await sleep(pause);
      if (mark) B.mark(mark, at[0], at[1]);
      // the press: only the arrow shrinks, about its tip (scaling the box would scale its place on the page too, and
      // the arrow would leap up and to the left for the moment of the click)
      await ev(`(() => { const s = document.querySelector("#rd-cur svg"); if (s) { s.style.transition = "transform 90ms"; s.style.transform = "scale(.82)"; setTimeout(() => s.style.transform = "", 110); } })()`);
      await send("Input.dispatchMouseEvent", { type: "mousePressed", x: at[0], y: at[1], button: "left", clickCount: 1 });
      await sleep(70);
      await send("Input.dispatchMouseEvent", { type: "mouseReleased", x: at[0], y: at[1], button: "left", clickCount: 1 });
    },
    async drag(x1, y1, x2, y2, ms = 1400) {
      await B.moveTo(x1, y1, 500);
      await send("Input.dispatchMouseEvent", { type: "mousePressed", x: x1, y: y1, button: "left", buttons: 1, clickCount: 1 });
      const t0 = Date.now();
      for (;;) {
        const t = Math.min(1, (Date.now() - t0) / ms), e = t < 0.5 ? 2 * t * t : 1 - Math.pow(-2 * t + 2, 2) / 2;
        cx = x1 + (x2 - x1) * e; cy = y1 + (y2 - y1) * e;
        await ev(`(() => { const d = document.getElementById("rd-cur"); if (d) d.style.transform = "translate(${cx}px,${cy}px)"; })()`);
        await send("Input.dispatchMouseEvent", { type: "mouseMoved", x: cx, y: cy, button: "left", buttons: 1 });
        if (t >= 1) break;
        await sleep(8);
      }
      await send("Input.dispatchMouseEvent", { type: "mouseReleased", x: x2, y: y2, button: "left", buttons: 0, clickCount: 1 });
    },
    async wheel(dy, ticks = 8, gap = 70) {
      for (let i = 0; i < ticks; i++) { await send("Input.dispatchMouseEvent", { type: "mouseWheel", x: cx, y: cy, deltaX: 0, deltaY: dy }); await sleep(gap); }
    },
    async type(text, { cps = 22 } = {}) {
      for (const c of text) { await send("Input.insertText", { text: c }); await sleep(1000 / cps * (c === " " ? 1.4 : 0.7 + Math.random() * 0.6)); }
    },
    async key(key, code, keyCode, modifiers = 0) {
      await send("Input.dispatchKeyEvent", { type: "keyDown", key, code, windowsVirtualKeyCode: keyCode, modifiers });
      await send("Input.dispatchKeyEvent", { type: "keyUp", key, code, windowsVirtualKeyCode: keyCode, modifiers });
    },
    async shot(file, fmt = "png") {
      const r = await send("Page.captureScreenshot", { format: fmt, quality: fmt === "jpeg" ? 90 : undefined });
      writeFileSync(file, Buffer.from(r.result.data, "base64"));
    },
    async record(dir, run, { maxWidth } = {}) {
      // every frame Chrome paints while run() goes, with its time, into dir/NNNNN.jpg and dir/times.json
      rmSync(dir, { recursive: true, force: true }); mkdirSync(dir, { recursive: true });
      const times = []; let n = 0;
      const on = async (d) => {
        if (d.method !== "Page.screencastFrame") return;
        const f = String(n++).padStart(5, "0") + ".jpg";
        writeFileSync(dir + "/" + f, Buffer.from(d.params.data, "base64"));
        times.push([f, d.params.metadata.timestamp]);
        send("Page.screencastFrameAck", { sessionId: d.params.sessionId });
      };
      handlers.push(on);
      await send("Page.startScreencast", { format: "jpeg", quality: 92, everyNthFrame: 1, ...(maxWidth ? { maxWidth, maxHeight: Math.round(maxWidth * h / w) } : {}) });
      const t0 = Date.now() / 1000;
      try { await run(); } finally {
        times.push(["END", Date.now() / 1000]);
        await send("Page.stopScreencast"); handlers.splice(handlers.indexOf(on), 1);
        writeFileSync(dir + "/times.json", JSON.stringify({ t0, times, marks: marks.splice(0), w, h }));
      }
      return n;
    },
    close() { ws.close(); ch.kill(); },
  };
  return B;
}
