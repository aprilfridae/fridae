/* New project: Project or Roblox game, a name and Create, or an existing folder, or a chat with no project. With other
   computers paired, which computer it is made on: there it is made by that computer's app (ui/src/remote/route.ts),
   in that computer's folder for projects. A folder can only be picked on this computer's screen, so on another one
   it goes in that computer's usual folder. */
import { useEffect, useState } from "preact/hooks";
import { api } from "../api";
import { host } from "../host";
import { useStore } from "../store";
import { at, nameOf, online, withM } from "../remote/route";
import { nameKey } from "../sidebar/model";
import { setProjectScope } from "../sidebar/scope";

export const KIND_NOTE: Record<string, string> = { plain: "Any project: an app, a site, a tool, or anything else.", game: "A Roblox game: also gets Roblox Studio, the Roblox tools and guides, and Promos." };
const KINDS: [string, string][] = [["plain", "Project"], ["game", "Roblox game"]];

/* a folder made or added here opens in its Chat, with the sidebar focused on that project */
async function opened(project: any) {
  setProjectScope(nameKey(project));
  await host.loadProjects();
  host.showProject(project.path, "chat");
}

export function NewProject() {
  const here = useStore((s) => s.projReply), machines = useStore((s) => s.machines), st = useStore((s) => s.status) || {};
  const webMode = !!st.web_mode;
  useStore((s) => s.here);   /* this computer's name, when it is renamed */
  const [kind, setKind] = useState("plain"), [parent, setParent] = useState(""), [git, setGit] = useState(true), [note, setNote] = useState(""), [busy, setBusy] = useState(false);
  const [webPick, setWebPick] = useState<"" | "add" | "parent">(""), [webPath, setWebPath] = useState("");
  /* the computer it is made on ("" this one), and that computer's own answer for where projects go */
  const [m, setM] = useState(""), [there, setThere] = useState<any>(null);
  const live = machines.filter((x) => !x.trouble || x.trouble === "offline");
  useEffect(() => {
    setThere(null); setParent(""); setNote(""); setWebPick(""); setWebPath("");
    if (!m) return;
    let on = true;
    api(at(m, "/api/projects")).then((r) => { if (on) setThere(r || {}); }).catch(() => { if (on) setThere({}); });
    return () => { on = false; };
  }, [m]);
  /* a computer that was unpaired since: back to this one */
  useEffect(() => { if (m && !machines.some((x) => x.id === m)) setM(""); }, [machines]);
  const reply = m ? there || {} : here;
  const name = () => document.getElementById("np-name") as HTMLInputElement;
  const usual = (kind === "plain" ? reply.default_parent_plain : reply.default_parent) || (kind === "plain" ? "its projects folder" : "its Roblox games folder");
  const where = (parent || (m ? usual : usual.replace(/^its /, "your "))) + (m ? " on " + nameOf(m) : "");
  const create = async () => {
    const n = name().value.trim(); if (!n) { setNote("Give the project a name first."); name().focus(); return; }
    if (m && !online(m)) { setNote(nameOf(m) + " is offline. Make it on this computer, or once " + nameOf(m) + " is back."); return; }
    setBusy(true); setNote("");
    let r; try { r = await api(at(m, "/api/project"), { action: "create", name: n, parent: parent || null, git: git && !!reply.git, kind }); } catch (e) { r = null; }
    setBusy(false);
    if (!r || !r.ok) { setNote((r && r.error) || (m ? nameOf(m) + " did not answer. Check that it is on and try again." : "Could not make the folder.")); return; }
    name().value = "";
    if (r.project.note) host.say(r.project.note);
    opened(r.project);
  };
  const add = async () => {
    if (webMode) { setWebPick(webPick === "add" ? "" : "add"); setWebPath(""); setNote(""); return; }
    const pick = await api("/api/project", { action: "pick" }); if (!pick.path) return;
    const r = await api("/api/project", { action: "add", path: pick.path, kind });
    if (!r.ok) { setNote(r.error || "Could not add that folder."); return; }
    opened(r.project);
  };
  const submitWebPath = async () => {
    const p = webPath.trim();
    if (!p) { setNote("Enter a folder path on the server."); return; }
    if (webPick === "parent") { setParent(p); setWebPick(""); setWebPath(""); setNote(""); return; }
    setBusy(true); setNote("");
    let r; try { r = await api("/api/project", { action: "add", path: p, kind }); } catch { r = null; }
    setBusy(false);
    if (!r || !r.ok) { setNote((r && r.error) || "Could not add that folder."); return; }
    setWebPick(""); setWebPath("");
    opened(r.project);
  };
  const changeParent = async () => {
    if (webMode) { setWebPick(webPick === "parent" ? "" : "parent"); setWebPath(parent || ""); setNote(""); return; }
    const r = await api("/api/project", { action: "pick" });
    if (r.path) setParent(r.path);
  };
  return (
    <div class="r-col">
      <div class="np-make">
        <div class="seg np-kind" id="np-kind" role="radiogroup" aria-label="What kind of project">
          {KINDS.map(([k, label]) => <button role="radio" data-k={k} class={k === kind ? "on" : ""} aria-checked={k === kind ? "true" : "false"} onClick={() => { setKind(k); name().focus(); }}>{label}</button>)}
        </div>
        <p class="sub kind-note" id="np-kind-note">{KIND_NOTE[kind]}</p>
        {live.length > 0 && (
          <div class="np-on"><span class="np-on-l" id="np-on-l">Make it on</span>
            <div class="seg" id="np-machine" role="radiogroup" aria-labelledby="np-on-l">
              {[["", nameOf("")], ...live.map((x) => [x.id, x.name])].map(([id, label]) => (
                <button role="radio" data-m={id} class={id === m ? "on" : ""} aria-checked={id === m ? "true" : "false"} title={id && !online(id) ? label + " is offline" : undefined}
                  onClick={() => { setM(id); name().focus(); }}>{label}{id && !online(id) ? <small class="np-off"> offline</small> : null}</button>
              ))}
            </div>
          </div>
        )}
        <div class="keyrow"><input type="text" id="np-name" placeholder="Name of the project" autocomplete="off" aria-label="Name of the project" onKeyDown={(e) => { if (e.key === "Enter") { e.preventDefault(); create(); } }} /><button class="pill main" id="np-create" disabled={busy} onClick={create}>Create</button></div>
        {/* the folder picker opens on this computer's screen: for another computer, its usual folder; in headless Linux web mode, type a path on the server */}
        <p class="sub where" id="np-where">{"It goes in " + where + "  "}{!m && <button class="linkish" id="np-where-b" onClick={changeParent}>Change</button>}</p>
        {webMode && !m && webPick && (
          <div class="keyrow" id="np-web-path-row">
            <input
              type="text"
              id="np-web-path"
              placeholder={webPick === "parent" ? "Server parent folder (e.g. /home/user/projects)" : "Existing folder path on server (e.g. /home/user/my-app)"}
              autocomplete="off"
              aria-label="Server folder path"
              value={webPath}
              onInput={(e) => setWebPath((e.target as HTMLInputElement).value)}
              onKeyDown={(e) => { if (e.key === "Enter") { e.preventDefault(); submitWebPath(); } else if (e.key === "Escape") { setWebPick(""); } }}
            />
            <button type="button" class="pill" disabled={busy} onClick={submitWebPath}>{webPick === "parent" ? "Set folder" : "Add folder"}</button>
          </div>
        )}
        <div class="act" id="np-git-row" hidden={!reply.git}><button class="switch" id="np-git" role="switch" aria-checked={git ? "true" : "false"} onClick={() => setGit(!git)}><span class="track"><span class="knob"></span></span><span class="swl">Start a git repository</span></button></div>
        <p class="sub warn" id="np-note" hidden={!note}>{note}</p>
      </div>
      <p class="np-other">{!m && <button class="linkish" id="np-add" onClick={add}>Add a folder you already have</button>}<button class="linkish" id="np-chat" onClick={() => host.showProject(withM(m, ""), "chat")}>{m ? "Just chat on " + nameOf(m) + ", without a project" : "Just chat, without a project"}</button></p>
    </div>
  );
}

export const newProject = {
  /* the page came to the front: where new projects go is asked for again, and the keyboard goes to the name */
  open() { host.loadProjects(); setTimeout(() => (document.getElementById("np-name") as HTMLInputElement | null)?.focus(), 0); },
};
