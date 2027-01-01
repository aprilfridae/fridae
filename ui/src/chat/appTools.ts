import { H } from "./host";
import type { Part } from "./chatStore";
import { machineOf, nameOf, SEP } from "../remote/route";
import { api } from "../api";
import { host } from "../host";
import { store } from "../store";
import { halt } from "../util";
import { make } from "../ui/dom";

export const OUTCOME: Record<string, string> = { allowed: "allowed", given: "saved privately", declined: "declined", cancelled: "closed", timed_out: "timed out" };
export type Link = { kind: "chat" | "project"; id: string; title: string };
const ID = /^[\w.~-]{1,120}$/;

function inPage(kind: string, id: string, from: string): string {
  const m = machineOf(from);
  return !m || kind === "project" || id.includes(SEP) ? id : m + SEP + id;
}

function projectOf(id: string, from: string) {
  const m = machineOf(from), list: any[] = H.projects?.projects || [];
  const listed = list.find((x) => x && x.id === id && (x.machine || "") === m);
  if (listed) return listed;
  const own = !m && H.agents.get(from);
  return own?.projectId === id && own.project?.path ? { id, path: own.project.path } : null;
}

export function known(kind: string, id: string, from: string): boolean {
  if (!ID.test(id || "")) return false;
  if (kind === "project") return !!projectOf(id, from);
  if (kind !== "chat") return false;
  const pid = inPage(kind, id, from);
  return H.agents.has(pid) || (H.saved?.chats || []).some((c: any) => c?.id === pid);
}

export function openLink(kind: string, id: string, from: string) {
  if (!known(kind, id, from)) return;
  if (kind === "chat") H.openChatById(inPage(kind, id, from));
  else H.showProject(projectOf(id, from).path, "chat");
}

const ownWindow = () => !store.get().status?.web_mode && /^(127\.0\.0\.1|localhost|\[::1\])$/.test(location.hostname);
/** A web page: from the app's own window in the user's browser, else in a new tab. */
export function openPage(url: string) {
  const tab = () => window.open(url, "_blank", "noopener,noreferrer");
  if (!ownWindow()) { tab(); return; }
  api("/api/open-url", { url }).then((r) => { if (!r?.ok) tab(); }, tab);
}

export function wireChips(root: HTMLElement, from: string) {
  root.querySelectorAll<HTMLAnchorElement>("a.app-link").forEach((a) => {
    const kind = a.dataset.chat !== undefined ? "chat" : "project", id = a.dataset.chat ?? a.dataset.project ?? "";
    if (!known(kind, id, from)) {
      a.replaceWith(make("span", "app-link plain", a.textContent!)); return;
    }
    a.onclick = (ev) => { halt(ev); openLink(kind, id, from); };
  });
  root.querySelectorAll<HTMLAnchorElement>("a.ext-link").forEach((a) => {
    a.onclick = (ev) => {
      halt(ev);
      openPage(a.getAttribute("href") || "");
    };
  });
  root.querySelectorAll<HTMLAnchorElement>("a.file-link").forEach((a) => {
    const m = machineOf(from);
    if (m) {
      const s = make("span", "file-link plain");
      s.title = `${a.title} (on ${nameOf(m)})`;
      s.innerHTML = a.innerHTML;
      a.replaceWith(s);
      return;
    }
    a.onclick = (ev) => {
      halt(ev);
      api("/api/reveal", { path: a.dataset.path || "" }).then((r) => {
        if (!r?.ok) host.say("That file isn't there any more, or can't be shown here.");
      }, () => {});
    };
  });
}

type MakePart = (k: string, more: Record<string, any>) => Part;

function noteRead(pt: Part | undefined) {
  const item = pt?.k === "appgroup" ? pt.items[0] : pt;
  return item?.k === "apptool" && item.tool === "memory_file" && item.status === "done" &&
    (item.summary?.verb === "Read" || (!item.summary?.verb && item.label === "Read notes"));
}

function joinReads(a: Part, b: Part, make: MakePart): Part {
  if (a.k === "appgroup") {
    if (b.k === "appgroup") {
      a.items.push(...b.items);
      a.open ||= b.open;
    } else a.items.push(b);
    a.v++;
    return a;
  }
  if (b.k === "appgroup") {
    b.items.unshift(a);
    b.v++;
    return b;
  }
  return make("appgroup", { verb: "Read", many: "files", items: [a, b], open: false });
}

// One file can take many calls. Fold completed reads as they arrive, keeping
// each page and its links. Parallel calls can finish on either side of a group.
export function foldNoteRead(parts: Part[], pt: Part, make: MakePart, settled = false) {
  if (!noteRead(pt)) return;
  const i = parts.lastIndexOf(pt);
  const neighbor = (step: number) => {
    let j = i + step;
    // Rows draws neither steps nor settled thinking. Leave them in the turn
    // for status, counts and late tool output.
    while (parts[j]?.k === "steps" || (parts[j]?.k === "thinking" && (settled || !parts[j].streaming || !parts[j].text))) j += step;
    return noteRead(parts[j]) ? j : -1;
  };
  const left = neighbor(-1), right = neighbor(1);
  if (left >= 0) parts[i] = joinReads(parts[left], pt, make);
  if (right >= 0) {
    parts[right] = joinReads(parts[i], parts[right], make);
    parts.splice(i, 1);
  }
  if (left >= 0) parts.splice(left, 1);
}

export function foldAppTools(parts: Part[], make: MakePart): Part[] {
  const out: Part[] = [];
  let run: Part[] = [];
  const same = (a: Part, b: Part) => a.status === "done" && b.status === "done" && a.summary?.verb === b.summary?.verb && a.summary?.many === b.summary?.many;
  const flush = () => {
    if (run.length >= 2) out.push(make("appgroup", { verb: run[0].summary.verb, many: run[0].summary.many, items: run, open: false }));
    else out.push(...run);
    run = [];
  };
  for (const pt of parts) {
    if (noteRead(pt)) {
      flush();
      out.push(pt);
      foldNoteRead(out, pt, make, true);
    } else if (pt.k === "apptool" && pt.status === "done" && pt.summary?.verb) {
      if (run.length && !same(run[0], pt)) flush();
      run.push(pt);
    } else { flush(); out.push(pt); }
  }
  flush();
  return out;
}

export const counted = (g: Part) => noteRead(g) ? `Read notes · ${g.items.length} times` : `${g.verb} ${g.items.length} ${g.many}`;

if (typeof document !== "undefined") {
  const stop = (ev: Event) => {
    if ((ev.target as Element | null)?.closest?.("a.app-link, a.ext-link, a.file-link")) ev.preventDefault();
  };
  document.addEventListener("auxclick", stop, true);
  document.addEventListener("click", stop, true);
}
