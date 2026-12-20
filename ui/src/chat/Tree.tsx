/* Before the first message, choose where the chat starts. An existing project chat can
   move into a private copy. Once there, the branch menu handles its pull request. */
import { useEffect, useState } from "preact/hooks";
import { api } from "../api";
import { store } from "../store";
import { method } from "../settings/catalog";
import { openSetup } from "../windows";
import { workspaceFor } from "./treePref";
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
const able = new Map<string, { can: boolean; why: string; at: number; method?:string; gitError?:string; jjError?:string; localOnly?:boolean; pref?:string }>();
function canOf(proj: string) {
  const c = able.get(proj);
  if (!c || c.pref!==method.get() || Date.now() - c.at > 60000) {
    const pref=method.get();
    able.set(proj,{ ...c, pref, can:c?.can || false, why:c?.why || "", at:Date.now() });
    api("/api/chat-tree", { project: proj }).then((r) => {
      if (!r?.ok) return;
      if(able.get(proj)?.pref!==pref)return;
      able.set(proj,{localOnly:r.localOnly??!r.can,can:!!r.can,why:r.why||"",method:r.method || (r.can?"git":""),gitError:r.gitError===undefined?(r.can?"":r.why):r.gitError,jjError:r.jjError===undefined?"Update this host to use jj.":r.jjError,at:Date.now(),pref});
      poke();
    }, () => {});
  }
  return able.get(proj)!;
}

/** Whether this project can give a chat a worktree (cached; asks the app once a minute). */
export function canTree(proj: string): boolean {
  if(!proj)return false;
  const cap=canOf(proj),override=workspaceFor(proj);
  return override==="git"?!cap.gitError:override==="jj"?!cap.jjError:cap.can;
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
  if (started) return { proj, made: null, on: !!p.tree?.wanted, making: !!p.tree?.wanted && !!p.busy };
  const cap=canOf(proj);
  if (!cap.can && (!cap.why || cap.localOnly)) return null;
  return { proj, made: null, on: p ? !!p.tree?.wanted : wantsTree(proj), making: false };
}

export function TreeChip({ p }: { p: any }) {
  method.use();
  const t = treeOf(p), open = C.pop === "tree";
  if (!t) return null;
  const workspace=t.made?.method || p?.tree?.method || workspaceFor(t.proj) || canOf(t.proj).method || method.get();
  const multi = !p?.started ? multiTargets().length : 0;
  const label = multi >= 2 ? `${multi} workspaces` : t.made ? (workspace==="jj"?"jj workspace":leaf(t.made.branch)) : t.on ? (workspace==="jj"?"jj workspace":"Git worktree") : "Project folder";
  const title = multi >= 2
    ? `Sends to ${multi} models, each in its own workspace. Press to change.`
    : t.made
      ? workspace==="jj" ? "Inspect this Jujutsu workspace." : `Works on its own branch, ${t.made.branch}, in a copy of the project. Press to open its pull request.`
      : t.on
        ? "Works in a separate folder when you send. Press to change."
        : "Works in the project's own folder. Press to give this chat a worktree of its own.";
  return (
    <span class="pick">
      <button class={"chip mc tree" + (t.made ? " made" : "")} id="tree" aria-label={label} aria-haspopup="menu" aria-expanded={open ? "true" : "false"} aria-controls={open ? "tree-menu" : undefined} title={title}
        onClick={(ev) => { ev.stopPropagation(); togglePop("tree"); }}>
        {BRANCH}<span>{label}</span>
      </button>
    </span>
  );
}

export function TreeMenu({ p }: { p: any }) {
  const t = treeOf(p);
  if (!t) return null;
  if (t.making) return <div class="menu" id="tree-menu" role="menu" aria-label="Where this chat works"><p class="mc-q">Preparing this chat’s workspace…</p></div>;
  if (p?.started && !t.made && !t.on) return <MoveMenu key={p.id} p={p} />;
  if(t.made?.method==="jj")return <JjMenu p={p} made={t.made}/>;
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
        <span class="mc-t"><b>Move to a workspace</b>
          <small role="status">{reason || "Include local edits in a separate folder using the host’s workspace method."}</small>
        </span>
      </button>
    </div>
  );
}

function ChooseMenu({ p, proj, on }: { p: any; proj: string; on: boolean }) {
  const cap=canOf(proj);
  const defaultChoice=method.use();
  const selected=p?.tree?.method || workspaceFor(proj) || cap.method || defaultChoice, current=on?selected:"local";
  const [error,fail]=useState("");
  const pick=async(mode:"git"|"jj"|"local")=>{
    if(p){
      const r=await api("/api/chat-tree",{agent:p.id,action:mode==="local"?"local":"want",method:mode}).catch(()=>null);
      if(!r?.ok){fail(r?.error||"Could not select a workspace.");return;}
      p.tree=r.state;
    } else setTreePref(proj,mode!=="local",mode==="local"?undefined:mode);
    closePops();
    poke();
    document.getElementById("tree")?.focus();
  };
  const row=(mode:"git"|"jj"|"local",name:string,description:string,why?:string)=>(
    <button class="opt" disabled={!!why} data-workspace={mode} role="menuitemradio" aria-checked={current===mode?"true":"false"} onClick={()=>void pick(mode)}>
      {TICK}<span class="mc-t"><b>{name}</b><small>{why||description}</small></span>
    </button>);
  return <div class="menu" id="tree-menu" role="menu" aria-label="Where this chat works">
    <p class="mc-q">Where this chat works</p>
    {error && <p role="alert">{error}</p>}
    {row("local","Project folder","Edit the project directly.")}
    {row("git","Git worktree","Work on a branch in a separate folder.",cap.gitError)}
    {row("jj","jj workspace","Work on a separate change in Jujutsu.",cap.jjError)}
    <hr/>
    <button class="opt" id="ws-settings" role="menuitem" onClick={()=>{closePops();openSetup("workspaces")}}>
      <span class="tick"/><span class="mc-t">Workspace settings</span>
    </button>
  </div>;
}

function JjMenu({p,made}:{p:any;made:any}){
  const [status,set]=useState<any>();
  useEffect(()=>{
    let active=true;
    api("/api/chat-tree",{agent:p.id,action:"status"}).then(r=>{if(active)set(r?.status||{})},()=>{if(active)set({})});
    return ()=>{active=false};
  },[p.id]);
  return <div class="menu" id="tree-menu" role="menu" aria-label="Jujutsu workspace">
    <p class="mc-q">jj workspace · {made.base.slice(0,10)}</p>
    <div class="mc-note" style={{overflowWrap:"anywhere",whiteSpace:"pre-wrap"}}>{made.folder}</div>
    <p class="mc-q">{!status?"Checking changes…":!status.present?"Workspace unavailable":status.error || (status.changes+" changed files")}</p>
    {status?.summary && <pre style={{maxHeight:"25vh",overflow:"auto"}}>{status.summary}</pre>}
    <button class="opt" role="menuitem" onClick={()=>{closePops();openSetup("workspaces")}}>Workspace settings</button>
  </div>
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
