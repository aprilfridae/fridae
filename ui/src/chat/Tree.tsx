/* Before the first message, choose where the chat starts. An existing project chat can
   move into a private copy. Once there, the branch menu handles its pull request. */
import { useEffect, useState } from "preact/hooks";
import { api } from "../api";
import { store } from "../store";
import { C, closePops, togglePop } from "./compose";
import { H } from "./host";
import { poke } from "./chatStore";
import { TICK } from "./AccountChip";
import { isHome } from "../remote/route";
import { setTreePref, wantsTree } from "./treePref";
import { multiTargets, registerTreeProbe } from "./multiModel";

const BRANCH = (
  <svg class="mc-icon" width="16" height="16" viewBox="0 0 16 16" aria-hidden="true">
    <path d="M4.5 5.2v5.6M11.5 6.8c0 2.7-2.3 3.6-5.6 4.5" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" />
    <g fill="currentColor"><circle cx="4.5" cy="3.6" r="2" /><circle cx="4.5" cy="12.4" r="2" /><circle cx="11.5" cy="5" r="2" /></g>
  </svg>
);


/* Whether a project can give a chat a worktree (git there, a repository, a first commit), asked once a minute. */
const able = new Map<string, { can: boolean; why: string; at: number }>();
function canOf(proj: string) {
  const c = able.get(proj);
  if (!c || Date.now() - c.at > 60000) {
    able.set(proj, { can: c?.can || false, why: c?.why || "", at: Date.now() });
    api("/api/chat-tree", { project: proj }).then((r) => {
      if (!r?.ok) return;
      const was = able.get(proj);
      able.set(proj, { can: !!r.can, why: r.why || "", at: Date.now() });
      if (was?.can !== !!r.can) poke();
    }, () => {});
  }
  return able.get(proj)!;
}

/** Whether this project can give a chat a worktree (cached; asks the app once a minute). */
export function canTree(proj: string): boolean {
  return proj ? canOf(proj).can : false;
}
registerTreeProbe(canTree);

/* The project of the chat on screen, or of the new chat being written. */
function projOf(p: any): string {
  if (p) return p.project?.path || "";
  return H.draftOn && H.curProj && !isHome(H.curProj) ? H.curProj : "";
}

const leaf = (branch: string) => branch.replace(/^fridae\//, "");

/* What the chip shows, or null when there is nothing to choose or show. `making`: sent, the worktree on its way. */
function treeOf(p: any) {
  const proj = projOf(p), started = !!p?.started, made = p?.tree?.tree || null;
  if (!proj || (p && H.isHelper(p))) return null;
  if (made) return { proj, made, on: true, making: false };
  if (started) return { proj, made: null, on: !!p.tree?.wanted, making: !!p.tree?.wanted };
  if (!canOf(proj).can) return null;
  return { proj, made: null, on: p ? !!p.tree?.wanted : wantsTree(proj), making: false };
}

export function TreeChip({ p }: { p: any }) {
  const t = treeOf(p), open = C.pop === "tree";
  if (!t) return null;
  const multi = !p?.started ? multiTargets().length : 0;
  const label = multi >= 2 ? `${multi} worktrees` : t.made ? leaf(t.made.branch) : t.on ? "New worktree" : "Project folder";
  const title = multi >= 2
    ? `Sends to ${multi} models, each in its own worktree on its own branch. Press to change.`
    : t.made
      ? `Works on its own branch, ${t.made.branch}, in a copy of the project. Press to open its pull request.`
      : t.on
        ? "Works on a branch of its own in a copy of the project, made when you send. Press to change."
        : "Works in the project's own folder. Press to give this chat a worktree of its own.";
  return (
    <span class="pick">
      <button class={"chip mc tree" + (t.made ? " made" : "")} id="tree" aria-haspopup="menu" aria-expanded={open ? "true" : "false"} aria-controls={open ? "tree-menu" : undefined} title={title}
        onClick={(ev) => { ev.stopPropagation(); togglePop("tree"); }}>
        {BRANCH}<span>{label}</span>
      </button>
    </span>
  );
}

export function TreeMenu({ p }: { p: any }) {
  const t = treeOf(p);
  if (!t) return null;
  if (t.making) return <div class="menu" id="tree-menu" role="menu" aria-label="Where this chat works"><p class="mc-q">Making this chat's worktree…</p></div>;
  if (p?.started && !t.made) return <MoveMenu key={p.id} p={p} />;
  return t.made ? <BranchMenu p={p} proj={t.proj} made={t.made} /> : <ChooseMenu p={p} proj={t.proj} on={t.on} />;
}

// Keep the in-flight state if the user closes and reopens this menu during a copy.
const moving = new Set<string>();

function MoveMenu({ p }: { p: any }) {
  const [why, setWhy] = useState("Checking the project…");
  const [error, setError] = useState("");
  useEffect(() => {
    let current = true;
    api("/api/chat-tree", { agent: p.id, action: "status" }).then(r => {
      if (!current) return;
      if (!r?.ok) setWhy(r?.error || "Could not check this project.");
      else if (!r.can_move) setWhy("Update Fridae on the computer running this chat to move it.");
      else setWhy(r.can ? "" : r.why || "This project needs a Git commit first.");
    }, () => { if (current) setWhy("Could not reach the computer running this chat."); });
    return () => { current = false; };
  }, [p.id, p.project?.path]);
  const pending = moving.has(p.id);
  const reason = pending ? "Copying project changes…" : p.busy ? "Available when this reply finishes." : why;
  const move = async () => {
    if (reason || moving.has(p.id)) return;
    moving.add(p.id);
    setError("");
    poke();
    const result = await api("/api/chat-tree", { agent: p.id, action: "move" }).catch(() => null);
    moving.delete(p.id);
    if (result?.ok && result.state?.tree) {
      p.tree = result.state;
      if (H.current === p.id && C.pop === "tree") {
        closePops();
        document.getElementById("tree")?.focus();
      }
    } else {
      setError(result?.error || "Could not confirm the move. Check the folder before trying again.");
    }
    poke();
  };
  return (
    <div class="menu" id="tree-menu" role="menu" aria-label="Where this chat works">
      <p class="mc-q">Keep this conversation and leave the original folder untouched.</p>
      {error && <div class="mc-note" role="alert"><p>{error}</p></div>}
      <button class="opt" role="menuitem" disabled={!!reason} onClick={move}>
        <span class="tick" />
        <span class="mc-t"><b>Move to new worktree</b>
          <small role="status">{reason || "Copies local edits from all chats, except ignored files and changes to known secret files."}</small>
        </span>
      </button>
    </div>
  );
}

function ChooseMenu({ p, proj, on }: { p: any; proj: string; on: boolean }) {
  const [said, setSaid] = useState("");
  const pick = async (want: boolean) => {
    if (p) {
      const r = await api("/api/chat-tree", { agent: p.id, action: want ? "want" : "local" }).catch(() => null);
      if (!r?.ok) { setSaid(r?.error || "Could not reach the app. Try again."); return; }
      p.tree = r.state;
    } else setTreePref(proj, want);
    closePops();
    document.getElementById("tree")?.focus();
  };
  const row = (want: boolean, name: string, line: string) => (
    <button class="opt" role="menuitemradio" aria-checked={want === on ? "true" : "false"} onClick={() => pick(want)}>
      {TICK}<span class="mc-t"><b>{name}</b><small>{line}</small></span>
    </button>
  );
  return (
    <div class="menu" id="tree-menu" role="menu" aria-label="Where this chat works">
      {said && <div class="mc-note" role="status"><p>{said}</p></div>}
      <p class="mc-q">A worktree is a copy of the project on a branch of its own, so other chats can change the project at the same time.</p>
      {row(false, "Project folder", "Changes the project's files directly.")}
      {row(true, "New worktree", "Made when you send. Its work becomes a pull request.")}
    </div>
  );
}

/* A pull request being opened or opened, per chat, for as long as the page is open. */
const prs = new Map<string, { state: "running" | "ok" | "error"; text: string; url: string }>();

async function watchJob(id: string, proj: string) {
  for (let i = 0; i < 240; i++) {
    await new Promise((r) => setTimeout(r, 1500));
    const r = await api("/api/github/status?project=" + encodeURIComponent(proj)).catch(() => null);
    const last = r?.project?.last_push;
    if (last && last.state !== "running") {
      prs.set(id, { state: last.ok ? "ok" : "error", text: last.text || "", url: last.url || "" });
      poke();
      return;
    }
  }
  prs.set(id, { state: "error", text: "GitHub is taking long. Look at the project's GitHub page in a moment.", url: "" });
  poke();
}

function openPage(url: string) {
  const tab = () => window.open(url, "_blank", "noopener,noreferrer");
  const own = !store.get().status?.web_mode && /^(127\.0\.0\.1|localhost|\[::1\])$/.test(location.hostname);
  if (!own) { tab(); return; }
  api("/api/open-url", { url }).then((r) => { if (!r?.ok) tab(); }, tab);
}

const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

function BranchMenu({ p, proj, made }: { p: any; proj: string; made: any }) {
  const [st, setSt] = useState<any>(null);
  useEffect(() => {
    let live = true;
    api("/api/chat-tree", { agent: p.id, action: "status" }).then((r) => { if (live && r?.ok) setSt(r.status || null); }, () => {});
    return () => { live = false; };
  }, [p.id, p.busy]);
  const pr = prs.get(p.id), sending = pr?.state === "running";
  const go = async () => {
    prs.set(p.id, { state: "running", text: "", url: "" });
    poke();
    const r = await api("/api/chat-tree", { agent: p.id, action: "pr" }).catch(() => null);
    if (!r?.ok) { prs.set(p.id, { state: "error", text: r?.error || r?.text || "Could not reach the app. Try again.", url: "" }); poke(); return; }
    watchJob(p.id, proj);
  };
  const facts = st && st.present !== false
    ? [st.ahead ? `${plural(st.ahead, "commit", "commits")} ahead of ${made.base}` : `Nothing committed on it yet`, st.changes ? `${plural(st.changes, "file", "files")} changed` : ""].filter(Boolean).join(" · ")
    : "";
  return (
    <div class="menu" id="tree-menu" role="menu" aria-label="This chat's branch">
      {pr && pr.state !== "running" && (
        <div class="mc-note" role="status">
          <p>{pr.text}</p>
          {pr.url && <button class="linkish" onClick={() => openPage(pr.url)}>View pull request</button>}
        </div>
      )}
      <p class="mc-q"><span class="tr-branch">{made.branch}</span>{` from ${made.base}`}{facts && <><br />{facts}</>}</p>
      <button class="opt" role="menuitem" disabled={sending || !!p.busy} onClick={go}>
        <span class="tick" />
        <span class="mc-t">
          <b>{sending ? "Opening the pull request…" : "Commit, push & PR"}</b>
          <small>{p.busy ? "When this reply is over." : st?.title ? `Commits what's left and opens “${st.title}” into ${made.base} on GitHub.` : `Commits what's left and opens a pull request into ${made.base} on GitHub.`}</small>
        </span>
      </button>
    </div>
  );
}
