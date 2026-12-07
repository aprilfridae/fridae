import { store } from "../store";

export const MIN = 200, MAX = 480, BASE = 260;
let w = BASE;
export const sideW = () => w;

export function setSideW(v: number, keep?: boolean) {
  w = Math.max(MIN, Math.min(MAX, Math.round(v)));
  document.documentElement.style.setProperty("--side-w", w + "px");
  store.set({ sideW: w });
  if (!keep) return;
  try {
    if (w === BASE) localStorage.removeItem("side-w");
    else localStorage.setItem("side-w", String(w));
  } catch {}
}

setSideW(BASE);
try { const v = parseInt(localStorage.getItem("side-w") || "", 10); if (v) setSideW(v); } catch {}
