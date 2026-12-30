/* Mount with the app stylesheet and theme in a browser, without a running updater. */
import { render } from "preact";
import { setChatHost } from "../src/chat/host";
import { Foot } from "../src/sidebar/Foot";
import { store } from "../src/store";

export async function checkUpdate(side: HTMLElement) {
  const calls: string[] = [];
  const fetch = window.fetch;
  window.fetch = async (url, init) => {
    calls.push(url + " " + JSON.parse(String(init?.body)).action);
    return Response.json({});
  };
  setChatHost({ slideMark() {} });
  const frame = () => new Promise(requestAnimationFrame);
  const status = async (status: string, progress = 0) => {
    store.set({ status: { update: { status, progress, latest: "3.1" } }, chats: [{ busy: true }] } as any);
    await frame();
  };
  try {
    await status("idle");
    render(<Foot />, side);
    const b = side.querySelector<HTMLButtonElement>("#b-update")!;
    for (const s of ["idle", "available", "error"]) {
      await status(s);
      if (!b.hidden) throw Error("Unexpected sidebar action for " + s);
    }
    await status("downloading", 0.09);
    const w = b.offsetWidth, h = b.offsetHeight;
    const fits = () => {
      if (!w || !h || b.offsetWidth !== w || b.offsetHeight !== h || b.scrollWidth > w || b.scrollHeight > h)
        throw Error("Update changed size or clipped: " + b.innerText);
    };
    const line = b.querySelector<HTMLElement>(".upd-line");
    if (!line) throw Error("Missing progress line");
    b.click();
    for (const value of [0, 0.64, 1]) {
      await status("downloading", value);
      fits();
      if (line !== b.querySelector(".upd-line") || line.style.transform !== 'scaleX(' + value + ')' ||
          !b.innerText.includes(Math.round(value * 100) + "%")) throw Error("Download progress");
    }
    await status("ready");
    fits();
    if (!b.title.includes("3.1")) throw Error("Missing version");
    b.click();
    await frame();
    fits();
    if (calls.length || !b.innerText.includes("Restart anyway")) throw Error("Missing busy confirmation");
    b.click();
    await frame();
    fits();
    if (calls.join() !== "/api/update install" || !b.innerText.includes("Restarting")) throw Error("Install");
  } finally {
    render(null, side);
    window.fetch = fetch;
  }
}
