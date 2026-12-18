import { store } from "../store";

export const MIN = 200, MAX = 480, BASE = 260;
const SIDE_ANIM_MS = 260;
let w = BASE, drawnW = BASE, animRaf = 0, rootSyncTimer: any = 0;
export const sideW = () => w;

const clampW = (v: number) => Math.max(MIN, Math.min(MAX, Math.round(v)));
const fmtPx = (px: number) => (Math.round(px * 100) / 100) + "px";

function setLiveEl(el: HTMLElement | null, val: string) {
  if (!el) return;
  if (!el.classList.contains("side-live")) el.classList.add("side-live");
  el.style.setProperty("--side-live", val);
}

/* During drag or width animation, only update the non-inheriting --side-live
   custom property on the active grid container(s) so we never trigger a
   full-document style recalculation from :root on every frame. */
function applyLiveW(px: number) {
  drawnW = px;
  if (typeof document === "undefined") return;
  const val = fmtPx(px);
  const app = document.querySelector<HTMLElement>(".app");
  setLiveEl(app, val);
  const b = document.body;
  if (b) {
    if (b.classList.contains("setup")) setLiveEl(document.getElementById("sd"), val);
    else if (b.classList.contains("usage")) setLiveEl(document.getElementById("ud"), val);
    else if (b.classList.contains("routines")) setLiveEl(document.getElementById("rd"), val);
    if (document.documentElement.dataset.transparent === "1") setLiveEl(b, val);
  }
}

/* On settle (or instant update), sync all layout containers immediately via
   non-inheriting --side-live, and defer the :root --side-w sync slightly when
   settling from motion so the final animation frame never stalls on a full-DOM
   style recalculation. */
function commitRootW(px: number, deferRoot = false) {
  drawnW = px;
  if (typeof document === "undefined") return;
  const val = fmtPx(px);
  setLiveEl(document.querySelector<HTMLElement>(".app"), val);
  setLiveEl(document.getElementById("sd"), val);
  setLiveEl(document.getElementById("ud"), val);
  setLiveEl(document.getElementById("rd"), val);
  if (document.body && document.documentElement.dataset.transparent === "1") setLiveEl(document.body, val);
  clearTimeout(rootSyncTimer);
  if (deferRoot && typeof setTimeout === "function") {
    rootSyncTimer = setTimeout(() => {
      rootSyncTimer = 0;
      document.documentElement.style.setProperty("--side-w", fmtPx(w));
    }, 120);
  } else {
    rootSyncTimer = 0;
    document.documentElement.style.setProperty("--side-w", val);
  }
}

function stopAnim() {
  if (animRaf) { cancelAnimationFrame(animRaf); animRaf = 0; }
  if (rootSyncTimer) { clearTimeout(rootSyncTimer); rootSyncTimer = 0; }
  document.body?.classList.remove("side-anim");
}

/* Drag preview: updates visual width without churning store/Preact or :root every frame. */
export function previewSideW(v: number) {
  stopAnim();
  w = clampW(v);
  applyLiveW(w);
}

export function setSideW(v: number, keep?: boolean, smooth?: boolean, deferRoot?: boolean) {
  stopAnim();
  const prev = drawnW;
  w = clampW(v);
  store.set({ sideW: w });
  if (keep) {
    try {
      if (w === BASE) localStorage.removeItem("side-w");
      else localStorage.setItem("side-w", String(w));
    } catch {}
  }
  const reduced = typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;
  if (!smooth || reduced || Math.abs(w - prev) < 0.5 || typeof requestAnimationFrame !== "function") {
    commitRootW(w, !!deferRoot);
    return;
  }
  const target = w, start = performance.now();
  document.body?.classList.add("side-anim");
  const step = (now: number) => {
    const t = Math.min(1, (now - start) / SIDE_ANIM_MS);
    const ease = 1 - (1 - t) * (1 - t) * (1 - t);
    if (t < 1) {
      applyLiveW(prev + (target - prev) * ease);
      animRaf = requestAnimationFrame(step);
    } else {
      animRaf = 0;
      commitRootW(target, true);
      document.body?.classList.remove("side-anim");
    }
  };
  animRaf = requestAnimationFrame(step);
}

setSideW(BASE);
try { const v = parseInt(localStorage.getItem("side-w") || "", 10); if (v) setSideW(v); } catch {}
