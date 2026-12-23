import { api, reqId } from "../api";
import { H } from "./host";
import { C, composerId, sendOpts } from "./compose";
import { GO_ON } from "./cutOff";

export const canRewind = (p: any) => !!p?.id && !p.busy && !H.isHelper(p) && !H.leadsRun(p) && !p.studio;

const busy = new Set<string>();
/* `top`: what went wrong concerns the chat as a whole (a fork, an export), so the chat's bar says it, not the message box */
async function callOp(key: string, endpoint: string, body: unknown, top = false): Promise<any | null> {
  if (busy.has(key)) return null;
  busy.add(key);
  try {
    let r: any = null;
    try { r = await api(endpoint, body); } catch { r = null; }
    if (!r?.ok) { (top ? H.sayTop : H.say)(r?.error || "Could not reach the app."); return null; }
    return r;
  } finally {
    busy.delete(key);
  }
}

export async function resendFrom(p: any, n: number, was: string, text: string): Promise<boolean> {
  if (!canRewind(p)) { H.say("Wait until it finishes (or stop it), then try again."); return false; }
  return !!(await callOp("re:" + p.id, "/api/rewind", {
    agent: p.id, n, text: was, resend_text: text, client_request_id: reqId(), ...sendOpts(p), attachments: [],
  }));
}

/** Goes on with a turn that was cut off because Fridae was closed. */
export const goOn = (p: any) => callOp("go:" + p.id, "/api/send", { agent: p.id, text: GO_ON, client_request_id: reqId(), ...sendOpts(p), attachments: [] });

export async function forkFrom(p: any, upto: number) {
  if (!p?.id) return;
  const from = composerId(), agent = C.agent;
  const r = await callOp("fk:" + p.id, "/api/fork", { agent: p.id, upto, client_request_id: reqId() }, true);
  if (!r) return;
  for (let i = 0; i < 40 && !H.agents.has(r.agent); i++) await new Promise((ok) => setTimeout(ok, 50));
  if (agent?.onFork && from === p.id) { await agent.onFork(r.agent); return; }
  if (composerId() === from) H.openChatById(r.agent);
  H.sayTop("Forked into a new chat. It starts a fresh conversation that knows the chat up to there.");
}

export async function exportChat(p: any) {
  if (!p?.id) { H.sayTop("Open a chat to export it."); return; }
  const r = await callOp("ex:" + p.id, "/api/export-chat", { agent: p.id }, true);
  if (!r) return;
  const parts = String(r.path || "").split(/[\\/]/), name = parts.pop(), dir = parts.pop();
  H.sayTop(`Saved ${name}${dir ? " in " + dir : ""}. It is shown in ${/Mac/.test(navigator.userAgent) ? "Finder" : "your file browser"}.`);
}
