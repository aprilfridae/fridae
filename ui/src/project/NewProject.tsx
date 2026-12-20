import { Switch } from "../ui/Switch";
/* New project screen: kind (Project, Roblox game or Shorts), machine, folder/name, git init, or add existing folder /
   chat without project. A Shorts project is a plain project whose chats make short videos and whose dock has the
   Shorts panel; nothing else about it differs. */
import { useEffect, useState } from "preact/hooks";
import { api } from "../api";
import { host } from "../host";
import { useStore } from "../store";
import { at, nameOf, online, withM } from "../remote/route";
import { nameKey } from "../sidebar/model";
import { setProjectScope } from "../sidebar/scope";
import { Segmented } from "../ui/Segmented";

export const KIND_NOTE: Record<string, string> = {
  plain: "Any project: an app, a site, a tool, or anything else.",
  game: "A Roblox game: also gets Roblox Studio, Roblox tools and guides.",
  shorts: "Short videos: made in this project's chats, scheduled and posted from the Shorts panel.",
};
const KINDS: [string, string][] = [["plain", "Project"], ["game", "Roblox game"], ["shorts", "Shorts"]];

export async function openCreatedProject(project: any) {
  setProjectScope(nameKey(project));
  await host.loadProjects();
  host.showProject(project.path, "chat");
}

import { installs } from "../settings/catalog";
export function NewProject() {
  const local=installs.use();
  const here = useStore((s) => s.projReply), machines = useStore((s) => s.machines), st = useStore((s) => s.status) || {};
  const webMode = !!st.web_mode;
  useStore((s) => s.here);
  /* shorts: a Roblox game can have the Shorts panel too. gitSet: the git switch was touched, so the kind stops deciding it. */
  const [shorts, setShorts] = useState(false), [gitSet, setGitSet] = useState(false);
  const [kind, setKind] = useState("plain"), [parent, setParent] = useState(""), [git, setGit] = useState(true), [note, setNote] = useState(""), [busy, setBusy] = useState(false);
  const [webPick, setWebPick] = useState<"" | "add" | "parent">(""), [webPath, setWebPath] = useState("");
  const [m, setM] = useState(""), [there, setThere] = useState<any>(null);
  const live = machines.filter((x) => !x.trouble || x.trouble === "offline");
  useEffect(() => {
    setThere(null); setParent(""); setNote(""); setWebPick(""); setWebPath("");
    if (!m) return;
    let on = true;
    api(at(m, "/api/projects")).then((r) => { if (on) setThere(r || {}); }).catch(() => { if (on) setThere({}); });
    return () => { on = false; };
  }, [m]);
  useEffect(() => { if (m && !machines.some((x) => x.id === m)) setM(""); }, [machines]);

  const reply = m ? there || {} : here;
  const plugins=m ? (reply.official_plugins?.installs || {roblox:"on",shorts:"on"}) : local;
  const shortsOn=plugins.shorts==="on";
  const enabledKinds=KINDS.filter(([key])=>key==="plain" || (key==="game"?plugins.roblox==="on":shortsOn));
  useEffect(()=>{if(!enabledKinds.some(([key])=>key===kind)) setKind("plain");if(!shortsOn)setShorts(false)},[plugins.roblox,plugins.shorts,kind]);
  const name = () => document.getElementById("np-name") as HTMLInputElement;
  /* the server knows two kinds of folder; a Shorts project is the plain one with the Shorts panel on */
  const forShorts = kind === "shorts", made = forShorts ? "plain" : kind, panel = forShorts || (kind === "game" && shorts);
  const usual = (made === "plain" ? reply.default_parent_plain : reply.default_parent) || (made === "plain" ? "its projects folder" : "its Roblox games folder");
  const where = (parent || (m ? usual : usual.replace(/^its /, "your "))) + (m ? " on " + nameOf(m) : "");

  const create = async () => {
    const n = name().value.trim(); if (!n) { setNote("Give the project a name first."); name().focus(); return; }
    if (m && !online(m)) { setNote(`${nameOf(m)} is offline. Make it on this computer, or once ${nameOf(m)} is back.`); return; }
    setBusy(true); setNote("");
    let r: any = null;
    try { r = await api(at(m, "/api/project"), { action: "create", name: n, parent: parent || null, git: git && !!reply.git, shorts: panel, kind: made }); } catch {}
    setBusy(false);
    if (!r?.ok) { setNote(r?.error || (m ? `${nameOf(m)} did not answer. Check that it is on and try again.` : "Could not make the folder.")); return; }
    name().value = "";
    /* said once the project's chat is in front, so it drops out of that chat's bar */
    await openCreatedProject(r.project);
    if (r.project.note) host.sayTop(r.project.note);
  };
  const add = async () => {
    if (webMode) { setWebPick(webPick === "add" ? "" : "add"); setWebPath(""); setNote(""); return; }
    const pick = await api("/api/project", { action: "pick" }); if (!pick.path) return;
    const r = await api("/api/project", { action: "add", path: pick.path, kind: made, shorts: panel, git: git && !!reply.git });
    if (!r.ok) { setNote(r.error || "Could not add that folder."); return; }
    openCreatedProject(r.project);
  };
  const submitWebPath = async () => {
    const p = webPath.trim();
    if (!p) { setNote("Enter a folder path on the server."); return; }
    if (webPick === "parent") { setParent(p); setWebPick(""); setWebPath(""); setNote(""); return; }
    setBusy(true); setNote("");
    let r: any = null; try { r = await api("/api/project", { action: "add", path: p, kind: made, shorts: panel, git: git && !!reply.git }); } catch {}
    setBusy(false);
    if (!r?.ok) { setNote(r?.error || "Could not add that folder."); return; }
    setWebPick(""); setWebPath("");
    openCreatedProject(r.project);
  };
  const changeParent = async () => {
    if (webMode) { setWebPick(webPick === "parent" ? "" : "parent"); setWebPath(parent || ""); setNote(""); return; }
    const r = await api("/api/project", { action: "pick" });
    if (r.path) setParent(r.path);
  };
  return (
    <div class="r-col">
      <div class="np-make">
        <Segmented
          id="np-kind"
          cls="np-kind"
          label="What kind of project"
          value={kind}
          onPick={(k) => {
            /* videos are large files that git handles badly, so a Shorts project starts without a repository */
            if (k !== kind) { setShorts(k === "game" && shortsOn); if (!gitSet) setGit(k !== "shorts"); }
            setKind(k); name().focus();
          }}
          options={enabledKinds.map(([k, label]) => ({ value: k, label, data: { "data-k": k } }))}
        />
        <p class="sub kind-note" id="np-kind-note">{KIND_NOTE[kind]}</p>
        {live.length > 0 && (
          <div class="np-on"><span class="np-on-l" id="np-on-l">Make it on</span>
            <Segmented
              id="np-machine"
              labelledBy="np-on-l"
              value={m}
              onPick={(id) => { setM(id); name().focus(); }}
              options={[["", nameOf("")], ...live.map((x) => [x.id, x.name])].map(([id, label]) => ({
                value: id,
                label: <>{label}{id && !online(id) ? <small class="np-off"> offline</small> : null}</>,
                title: id && !online(id) ? label + " is offline" : undefined,
                data: { "data-m": id },
              }))}
            />
          </div>
        )}
        <div class="keyrow"><input type="text" id="np-name" placeholder="Name of the project" autocomplete="off" aria-label="Name of the project" onKeyDown={(e) => { if (e.key === "Enter") { e.preventDefault(); create(); } }} /><button class="pill main" id="np-create" disabled={busy} onClick={create}>Create</button></div>
        <p class="sub where" id="np-where">{"It goes in " + where + " \u00a0"}{!m && <button class="linkish" id="np-where-b" onClick={changeParent}>Change</button>}</p>
        {webMode && !m && webPick && (
          <div class="keyrow" id="np-web-path-row">
            <input type="text" id="np-web-path" placeholder={webPick === "parent" ? "Server parent folder (e.g. /home/user/projects)" : "Existing folder path on server (e.g. /home/user/my-app)"} autocomplete="off" aria-label="Server folder path" value={webPath} onInput={(e) => setWebPath((e.target as HTMLInputElement).value)}
              onKeyDown={(e) => { if (e.key === "Enter") { e.preventDefault(); submitWebPath(); } else if (e.key === "Escape") setWebPick(""); }} />
            <button type="button" class="pill" disabled={busy} onClick={submitWebPath}>{webPick === "parent" ? "Set folder" : "Add folder"}</button>
          </div>
        )}
        {(reply.git || kind === "game") && <div class="act" id="np-git-row">
          {reply.git && <Switch id="np-git" label="Start a git repository" on={git} onChange={(v) => { setGitSet(true); setGit(v); }} />}
          {shortsOn && kind === "game" && <Switch id="np-shorts" label="Include Shorts panel" on={shorts} onChange={setShorts} />}
        </div>}
        <p class="sub warn" id="np-note" hidden={!note}>{note}</p>
      </div>
      <p class="np-other">{!m && <button class="linkish" id="np-add" onClick={add}>Add a folder you already have</button>}<button class="linkish" id="np-chat" onClick={() => host.showProject(withM(m, ""), "chat")}>{m ? `Just chat on ${nameOf(m)}, without a project` : "Just chat, without a project"}</button></p>
    </div>
  );
}

export const newProject = {
  open() { host.loadProjects(); setTimeout(() => (document.getElementById("np-name") as HTMLInputElement | null)?.focus(), 0); },
};
