/* Shorts renderer install status and background installer progress. */
import { api } from "../api";
import { store } from "../store";
import { loadVoice } from "./voice";

const STEPS: Record<string, string> = { node: "Node.js", renderer: "the Remotion renderer", browser: "the headless browser", whisper: "the speech recognition model", voice: "the voice model" };
const ORDER = Object.keys(STEPS);
let engine: any = null, checkError = "", job: any = {};

function paint() {
  const label = (s: string) => STEPS[s] || "the Shorts renderer";
  let text: string, short: string, button = "", error = "", bar = -1, ready = false;
  if (job.running) {
    const at = Math.max(0, ORDER.indexOf(job.step)), f = job.fraction || 0;
    text = short = job.step ? `Installing ${label(job.step)} (part ${at + 1} of ${ORDER.length}, ${Math.round(f * 100)}%).` : "Starting the install...";
    bar = Math.round(((at + f) / ORDER.length) * 100); button = "Installing...";
  } else if (job.error) {
    text = short = `Could not install ${label(job.step)}. Retry continues where it stopped.`;
    error = job.error; button = "Retry";
  } else if (!engine) {
    text = checkError ? "Could not check the Shorts renderer." : "Checking...";
    short = checkError ? text : "Checking the Shorts renderer...";
    error = checkError;
  } else if (engine.ready) {
    text = "Ready. Shorts are made on this computer.";
    short = "Shorts renderer ready"; ready = true;
  } else {
    const all = engine.missing.length === ORDER.length;
    text = `${all ? "Not installed" : `Partly installed (missing ${engine.missing.map(label).join(", ")})`}: about ${engine.download_mb} MB ${all ? "to download" : "left to download"}. Shorts need it.`;
    short = `Shorts renderer ${all ? "not installed" : "partly installed"} (about ${engine.download_mb} MB${all ? "" : " left"})`;
    button = all ? "Install" : "Continue install";
  }
  const title = engine?.folder ? `The engine's folder: ${engine.folder}. Nothing is installed system-wide.` : "";
  store.set({ engine: { text, short, button, error, bar, ready, running: !!job.running, title } });
}

export async function loadEngine() {
  try { const r = await api("/api/promo-engine", { action: "status" }); engine = r.engine || null; checkError = r.error || ""; job = r.install || {}; } catch { checkError = "Could not reach Fridae."; }
  paint();
}
export function onEngine(e: any) {
  if (e.failed) job = { running: false, step: e.step, error: e.error };
  else if (e.done || e.stopped) { job = {}; void loadEngine(); if (e.done) void loadVoice(); }
  else job = { running: true, step: e.step, fraction: e.fraction };
  paint();
}
export async function engineInstall() {
  job = { running: true }; paint();
  let r: any = null;
  try { r = await api("/api/promo-engine", { action: "install" }); } catch { job = { running: false, error: "Could not reach the app." }; paint(); return; }
  if (r?.ok === false) { job = { running: false, error: r.error || "The install could not start." }; paint(); return; }
  if (r?.install) { job = r.install; paint(); }
}
export const engineReady = () => !!engine?.ready;
export const engineKnown = () => !!engine;
