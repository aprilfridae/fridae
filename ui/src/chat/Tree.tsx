/* Before the first message, choose where the chat starts. An existing project chat can
   move into a private copy. Once there, the branch menu handles its pull request. */
import { useEffect, useState } from "preact/hooks";
import { api } from "../api";
import { method } from "../settings/catalog";
import { openSetup } from "../windows";
import { workspaceFor } from "./treePref";
import { C, closePops, sendApp, togglePop } from "./compose";
import { H } from "./host";
import { poke } from "./chatStore";
import { TICK } from "./AccountChip";
import { openPage } from "./appTools";
import { isHome } from "../remote/route";
import { setTreePref, wantsTree } from "./treePref";
import { multiTargets, registerTreeProbe } from "./multiModel";
import { askOf, mergeOf, plural, sayOf, sizeOf, toneOf, unsettled, type Pull } from "./pull";
import { quiet } from "../util";

const BRANCH = (
  <svg class="mc-icon" width="16" height="16" viewBox="0 0 16 16" aria-hidden="true">
    <path d="M4.5 5.2v5.6M11.5 6.8c0 2.7-2.3 3.6-5.6 4.5" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" />
    <g fill="currentColor"><circle cx="4.5" cy="3.6" r="2" /><circle cx="4.5" cy="12.4" r="2" /><circle cx="11.5" cy="5" r="2" /></g>
  </svg>
);

const PULL = (
  <svg class="mc-icon" width="16" height="16" viewBox="0 0 16 16" aria-hidden="true">
    <path d="M4.3 5.2v5.6M7.6 4.2h2.2a1.9 1.9 0 0 1 1.9 1.9v4.7M9.5 2.2l-2 2 2 2" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" />
    <g fill="currentColor"><circle cx="4.3" cy="3.6" r="2" /><circle cx="4.3" cy="12.4" r="2" /><circle cx="11.7" cy="12.4" r="2" /></g>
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

function chipOf(p: any) {
  const t = treeOf(p);
  if (!t) return null;
  const pull: Pull | null = t.made && p?.tree?.pull?.state === "open" ? p.tree.pull : null;
  const workspace=t.made?.method || p?.tree?.method || workspaceFor(t.proj) || canOf(t.proj).method || method.get();
  const multi = !p?.started ? multiTargets().length : 0;
  const label = multi >= 2 ? `${multi} workspaces` : pull ? `#${pull.number}` : t.made ? (workspace==="jj"?"jj workspace":leaf(t.made.branch)) : t.on ? (workspace==="jj"?"jj workspace":"Git worktree") : "Project folder";
  return { t, pull, workspace, multi, label };
}
/** Where a chat works, in a word or two; "" when there is nothing to choose or show. */
export function treeLabel(p: any): string {
  const c = chipOf(p);
  return c ? (c.pull ? "Pull request " : "") + c.label : "";
}

export function TreeChip({ p }: { p: any }) {
  method.use();
  const chip = chipOf(p), open = C.pop === "tree";
  if (!chip) return null;
  const { t, pull, workspace, multi, label } = chip;
  const title = multi >= 2
    ? `Sends to ${multi} models, each in its own workspace. Press to change.`
    : pull
      ? `Pull request #${pull.number} into ${pull.base}. ${sayOf(pull).replace(/\.$/, "")}. Press to see it.`
    : t.made
      ? workspace==="jj" ? "Inspect this Jujutsu workspace." : `Works on its own branch, ${t.made.branch}, in a copy of the project. Press to open its pull request.`
      : t.on
        ? "Works in a separate folder when you send. Press to change."
        : "Works in the project's own folder. Press to give this chat a worktree of its own.";
  return (
    <span class="pick">
      <button class={"chip mc tree" + (t.made ? " made" : "") + (pull ? " pull " + toneOf(pull) : "")} id="tree" aria-label={pull ? `Pull request ${label}, ${sayOf(pull)}` : label} aria-haspopup="menu" aria-expanded={open} aria-controls={open ? "tree-menu" : undefined} title={title}
        onClick={(ev) => { ev.stopPropagation(); togglePop("tree"); }}>
        {pull ? PULL : BRANCH}<span class="chip-word">{label}</span>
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
    const result = await quiet("/api/chat-tree", { agent: p.id, action: "move" });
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
      const r=await quiet("/api/chat-tree",{agent:p.id,action:mode==="local"?"local":"want",method:mode});
      if(!r?.ok){fail(r?.error||"Could not select a workspace.");return;}
      p.tree=r.state;
    } else setTreePref(proj,mode!=="local",mode==="local"?undefined:mode);
    closePops();
    poke();
    document.getElementById("tree")?.focus();
  };
  const row=(mode:"git"|"jj"|"local",name:string,description:string,why?:string)=>(
    <button class="opt" disabled={!!why} data-workspace={mode} role="menuitemradio" aria-checked={current===mode} onClick={()=>void pick(mode)}>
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

/* What the menu is doing for a chat, and how it ended: kept while the menu is closed. */
type Work = { act: string; error?: string; said?: string };
const work = new Map<string, Work>();
const NO_ANSWER = "Could not reach the app. Try again.";

async function act(p: any, action: string, send?: object) {
  if (work.get(p.id)?.act) return;
  work.set(p.id, { act: action }); poke();
  const r = await quiet("/api/chat-tree", { agent: p.id, action, ...send });
  if (r?.state && p.tree) p.tree = { ...p.tree, pull: r.state.pull };
  work.set(p.id, { act: "", error: r?.ok ? "" : r?.error || NO_ANSWER, said: r?.ok ? [r.pull?.said, r.pull?.note].filter(Boolean).join(" ") : "" });
  poke();
}

/* A computer whose app is older than this page: it opens a request and says how that went, nothing more. */
async function actOld(p: any, proj: string) {
  work.set(p.id, { act: "pull" }); poke();
  const end = (w: Omit<Work, "act">) => { work.set(p.id, { act: "", ...w }); poke(); };
  const r = await quiet("/api/chat-tree", { agent: p.id, action: "pr" });
  if (!r?.ok) return end({ error: r?.error || r?.text || NO_ANSWER });
  for (let i = 0; i < 240; i++) {
    await new Promise((next) => setTimeout(next, 1500));
    const last = (await quiet("/api/github/status?project=" + encodeURIComponent(proj)))?.project?.last_push;
    if (last && last.state !== "running") return end(last.ok ? { said: last.text } : { error: last.text });
  }
  end({ error: "GitHub is taking long. Look at the project's GitHub page in a moment." });
}

function BranchMenu({ p, proj, made }: { p: any; proj: string; made: any }) {
  const [got, setGot] = useState<any>(null), old = got?.error === "Unknown action.";
  const now = work.get(p.id), doing = now?.act || "", brief: Pull | null = p.tree?.pull || null;
  const read = async (fresh?: boolean) => {
    let r = await api("/api/chat-tree", { agent: p.id, action: "pull_state", fresh }).catch(() => null);
    if (r?.error === "Unknown action.") r = { ...await api("/api/chat-tree", { agent: p.id, action: "status" }).catch(() => null), error: r.error };
    return r;
  };
  useEffect(() => {
    let live = true;
    const look = () => read().then((r) => { if (live && r?.status) setGot(r); });
    void look();
    const again = unsettled(brief) ? setInterval(look, 10_000) : 0;
    return () => { live = false; clearInterval(again); };
  }, [p.id, p.busy, doing, brief?.number, brief?.step, brief?.state]);

  const st = got?.status, seen: Pull | null = got?.pull && got.pull.number === brief?.number ? { ...got.pull, auto: brief!.auto, held: brief!.held } : null;
  const pull = seen || brief, open = pull?.state === "open" ? pull : null;
  const base = open?.base || made.base, here = !!st && st.present !== false;
  // work the request doesn't have yet: not committed, or committed since it was sent
  const fresh = here && (open ? st.changes > 0 || (!!st.head && !!open.head && st.head !== open.head) : st.changes > 0 || st.ahead > 0);
  const merge = open && mergeOf(open), ask = open && askOf(open);
  const later = p.busy ? "When this reply is over." : "";
  const row = (name: string, hint: string, on: () => void, off?: boolean, going?: string) => (
    <button class="opt" role="menuitem" disabled={!!doing || off} onClick={on}>
      <span class="tick" />
      <span class="mc-t"><b>{going || name}</b>{hint && <small>{hint}</small>}</span>
    </button>
  );
  const facts = !here ? "" : fresh || !pull
    ? [st.ahead ? `${plural(st.ahead, "commit")} ahead of ${made.base}` : "", st.changes ? `${plural(st.changes, "file")} changed` : ""].filter(Boolean).join(" · ") || "Nothing on it yet"
    : pull.say;
  return (
    <div class="menu" id="tree-menu" role="menu" aria-label={open ? `Pull request #${open.number}` : "This chat's branch"}>
      {(now?.error || now?.said) && (
        <div class={"mc-note" + (now.error ? " bad" : "")} role={now.error ? "alert" : "status"}><p>{now.error || now.said}</p></div>
      )}
      {open ? (
        <p class="mc-q">
          <span class="tr-branch">{open.title}</span><br />
          {[`#${open.number} into ${open.base}`, sizeOf(open)].filter(Boolean).join(" · ")}<br />
          <span class={"tr-say " + toneOf(open)}>{sayOf(open)}</span>
        </p>
      ) : (
        <p class="mc-q"><span class="tr-branch">{made.branch}</span>{` from ${made.base}`}{facts && !now?.said && <><br />{facts}</>}</p>
      )}
      {!open && row(old ? "Commit, push & PR" : "Open pull request",
        later || (here && !fresh ? `Nothing here that ${base} doesn’t have.` : got?.by_request ? "The chat opens it by itself when its work is done." : `Proposes this work for ${base}.`),
        () => void (old ? actOld(p, proj) : act(p, "pull")), !!p.busy || (here && !fresh), doing === "pull" ? "Opening the pull request…" : "")}
      {open && fresh && row("Update pull request", later || (st.changes ? `${plural(st.changes, "file")} changed since.` : "New commits since."), () => void act(p, "pull"), !!p.busy, doing === "pull" ? "Updating the pull request…" : "")}
      {ask && row(ask.name, later || ask.hint, () => { sendApp(p, ask.text); closePops(); }, !!p.busy)}
      {merge && row(merge.name, "", () => void act(p, "pull_merge", merge.send), false, doing === "pull_merge" ? "Merging…" : "")}
      {open?.auto && row("Don’t merge by itself", "", () => void act(p, "pull_wait_no_more"))}
      {open?.url && row("Open on GitHub", "", () => { closePops(); openPage(open.url); })}
      {open && row("Close without merging", "The branch and its work stay.", () => void act(p, "pull_close"), false, doing === "pull_close" ? "Closing…" : "")}
    </div>
  );
}
