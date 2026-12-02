/* A chat's own controls, under the pointer on its messages and replies (Rows.tsx) and in its menus: Edit and resend,
   Retry, Fork chat from here, and Export chat. The app does the work (agents.rs rewind, fork and export_markdown);
   this says what happened in plain words. */
import { api } from "../api";
import { H } from "./host";
import { C, effortOf, modelOf, setText } from "./compose";

/* a message sent the way the message box sends one, in the chat's own mode (compose.ts plainSend) */
function sendAs(p: any, text: string) {
  return api("/api/send", { agent: p.id, text, selftest: C.selfTest, gemini: C.geminiMode, autopilot: C.autoPilot, overnight: C.overNight, full: C.fullAuto, model: modelOf(p) || null, effort: effortOf(p), attachments: [] });
}

/* Whether a chat's messages can be taken back to: not while it works, not an expert's (read only), not a studio
   run's Lead (its run keeps its own history) */
export function canRewind(p: any) { return !!p && !!p.id && !p.busy && !H.isHelper(p) && !H.leadsRun(p) && !p.studio; }

const busyResend = new Set<string>(), busyFork = new Set<string>(), busyExport = new Set<string>();

/* Edit and resend, and Retry: the chat goes back to just before message `n` (which still reads `was`), then `text`
   goes in its place. The AI starts a fresh conversation, handed the chat up to there. False when it could not. */
export async function resendFrom(p: any, n: number, was: string, text: string): Promise<boolean> {
  if (!canRewind(p)) { H.say("Wait until it finishes (or stop it), then try again."); return false; }
  if (busyResend.has(p.id)) return false;
  busyResend.add(p.id);
  try {
    let r: any = null;
    try { r = await api("/api/rewind", { agent: p.id, n, text: was }); } catch (e) { r = null; }
    if (!r || !r.ok) { H.say((r && r.error) || "Could not reach the app."); return false; }
    let sent: any = null;
    try { sent = await sendAs(p, text); } catch (e) { sent = null; }
    /* gone back but not sent: the words go into the message box, to send from there */
    if (!sent || !sent.ok) { if (H.current === p.id) setText(text, true); H.say("The chat went back, but the message did not go. It is in the message box."); return false; }
    return true;
  } finally { busyResend.delete(p.id); }
}

/* Fork chat from here: a new chat with the conversation up to message `upto` (not that message), opened at once */
export async function forkFrom(p: any, upto: number) {
  if (!p || !p.id || busyFork.has(p.id)) return;
  busyFork.add(p.id);
  const from = H.current;
  try {
    let r: any = null;
    try { r = await api("/api/fork", { agent: p.id, upto }); } catch (e) { r = null; }
    if (!r || !r.ok) { H.say((r && r.error) || "Could not reach the app."); return; }
    /* the new chat's events come a moment after the answer: it opens once the page has it, if the user didn't navigate elsewhere */
    for (let i = 0; i < 40 && !H.agents.has(r.agent); i++) await new Promise((ok) => setTimeout(ok, 50));
    if (H.current === from) H.openChatById(r.agent);
    H.say("Forked into a new chat. It starts a fresh conversation that knows the chat up to there.");
  } finally { busyFork.delete(p.id); }
}

/* Export chat: the conversation as a Markdown file in Downloads, shown in Finder or Explorer */
export async function exportChat(p: any) {
  if (!p || !p.id) { H.say("Open a chat to export it."); return; }
  if (busyExport.has(p.id)) return;
  busyExport.add(p.id);
  try {
    let r: any = null;
    try { r = await api("/api/export-chat", { agent: p.id }); } catch (e) { r = null; }
    if (!r || !r.ok) { H.say((r && r.error) || "Could not reach the app."); return; }
    const parts = String(r.path || "").split(/[\\/]/), name = parts.pop(), dir = parts.pop();
    H.say("Saved " + name + (dir ? " in " + dir : "") + ". It is shown in " + (/Mac/.test(navigator.userAgent) ? "Finder" : "your file browser") + ".");
  } finally { busyExport.delete(p.id); }
}
