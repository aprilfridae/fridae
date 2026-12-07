import { api, reqId } from "../api";
import { ensureDirectorChat, extractSnapshotEvents, getPrimaryHeadlessServer, sendToDirector } from "../agents/servers";
import { at, HERE, machineOf } from "../remote/route";
import { openRoutines, openSetup } from "../windows";
import { putRow, touch, type Row } from "./chatStore";
import { H } from "./host";

export const hasDirectorMention = (text: string) => /(?:^|[\s(])@director\b/i.test(text);

export function collectChatTranscript(p: any, maxChars = 12_000): string {
  const rows: Row[] = Array.isArray(p?.tl?.rows) ? p.tl.rows : [];
  const entries: string[] = [];
  for (const r of rows) {
    if (r.k === "you" && r.text) entries.push(`User: ${String(r.text).trim()}`);
    else if (r.k === "turn" && Array.isArray(r.parts)) {
      const txt = r.parts.filter((pt: any) => pt?.k === "text" && pt.text).map((pt: any) => String(pt.text).trim()).join("\n\n");
      if (txt) entries.push(`Assistant: ${txt}`);
    } else if (r.k === "dir_mention" && r.request) {
      entries.push([`User (@director): ${String(r.request).trim()}`, r.reply ? `Director: ${String(r.reply).trim()}` : ""].filter(Boolean).join("\n"));
    }
  }
  const tail = entries.slice(-24);
  let joined = tail.join("\n\n");
  while (tail.length > 1 && joined.length > maxChars) { tail.shift(); joined = tail.join("\n\n"); }
  return joined.length > maxChars ? joined.slice(-maxChars) : joined;
}

const sayWithLink = (msg: string, label: string, onClick: () => void) => {
  const btn = document.createElement("button");
  btn.className = "linkish";
  btn.textContent = label;
  btn.onclick = onClick;
  H.say(msg, btn);
};

async function pollDirectorReply(serverId: string, rawChatId: string, baseLen: number, requestText: string, row: Row | null) {
  const deadline = Date.now() + 180_000;
  let lastText = "", seenUser = false;
  while (Date.now() < deadline) {
    await new Promise((res) => setTimeout(res, 1100));
    const res = await api(at(serverId, "/api/open-chat"), { id: rawChatId }).catch(() => null);
    if (!res || res.ok === false) continue;
    const tail = extractSnapshotEvents(res.snapshot).slice(Math.max(0, baseLen));
    const texts: string[] = [];
    let errText = "", done = false, inReply = false;
    for (const ev of tail) {
      if (!ev || typeof ev !== "object") continue;
      if (!inReply && ev.kind === "user") {
        if (!requestText || String(ev.text || "").includes(requestText) || tail.length > 0) { inReply = seenUser = true; continue; }
      }
      if (!inReply) continue;
      if (ev.kind === "text" && ev.text) texts.push(String(ev.text));
      else if (ev.kind === "error" && ev.text) errText = String(ev.text);
      else if (ev.kind === "done") done = true;
      else if (ev.kind === "user") { done = true; break; }
    }
    const joined = texts.join("\n\n").trim();
    if (row && joined && joined !== lastText) {
      lastText = joined;
      row.phase = "Director is replying…";
      row.reply = joined;
      touch(row);
    }
    if (done || errText) {
      if (row) { row.status = errText && !joined ? "error" : "done"; row.reply = joined; row.error = errText; touch(row); }
      return;
    }
    if (!seenUser && Date.now() + 20_000 > deadline) break;
  }
  if (row?.status === "working") { row.status = "done"; if (!row.reply) row.phase = "Sent to Director"; touch(row); }
}

export async function dispatchDirectorMention(p: any, rawText: string, draftProjectPath?: string): Promise<boolean> {
  const srv = getPrimaryHeadlessServer();
  if (!srv) { sayWithLink("Pair an always-on Linux server first to use @director.", "Pair server", () => openSetup("computers")); return false; }
  const pr = p?.project, projPath = pr?.path || draftProjectPath || "";
  const projName = pr?.name || (projPath ? H.prName(projPath) : "");
  const transcript = p ? collectChatTranscript(p) : "";
  const row = p ? putRow(p, "dir_mention", { request: rawText, status: "working", phase: "Sending to Director…", reply: "", error: "" }) : null;
  const before = await ensureDirectorChat(srv.id), beforeLen = (before.snapshot || []).length;

  let res: any = null;
  try {
    res = await api(at(srv.id, "/api/server-agents"), {
      action: "director_mention", message: rawText, source_chat_id: p?.id || "", source_chat_title: p?.name || "",
      source_project: projPath, source_project_name: projName, source_machine: p ? (machineOf(p.id) || HERE) : HERE,
      transcript, client_request_id: reqId(),
    });
  } catch {}

  if (res?.ok === false && /unknown action/i.test(String(res.error || ""))) {
    const meta = [
      p?.name ? `Source chat: ${p.name} (${p.id})` : `Source chat: ${p?.id || "draft"}`,
      projName || projPath ? `Project: ${[projName, projPath].filter(Boolean).join(" · ")}` : "",
    ].filter(Boolean).join("\n");
    const tr = transcript ? `\n<referenced_chat>\n${transcript}\n</referenced_chat>\n` : "";
    const fb = await sendToDirector(srv.id, `The user pinged @director from another chat. Understand what they want and act immediately.\n${meta}${tr}\nUser's request:\n${rawText}`, false);
    res = fb.ok ? { ok: true, chat_id: fb.chat_id } : fb;
  }

  if (!res || res.ok === false) {
    const errMsg = res?.error || "Could not reach Director.";
    if (row) { row.status = "error"; row.error = errMsg; touch(row); } else H.say(errMsg);
    return false;
  }
  if (!p) { sayWithLink(`Sent to Director on ${srv.name}.`, "Open Agent Panel", () => openRoutines("overview")); return true; }
  if (row) { row.phase = "Director is reading this chat…"; touch(row); }
  const rawChatId = before.rawChatId || (res.chat_id ? String(res.chat_id).split("~").pop()! : "");
  if (rawChatId) void pollDirectorReply(srv.id, rawChatId, beforeLen, rawText, row);
  else if (row) { row.status = "done"; touch(row); }
  window.dispatchEvent(new CustomEvent("fridae-agents-refresh"));
  return true;
}
