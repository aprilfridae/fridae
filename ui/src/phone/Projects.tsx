/* The second tab, a project's own page, and the pages that open from it. */
import { useStore } from "../store";
import { host } from "../host";
import { ago } from "../util";
import { later } from "../ui/later";
import { ProjectBadgeMark } from "../ui/projectIcon";
import { projectBadgeFor } from "../sidebar/ProjectBar";
import { nameKey } from "../sidebar/model";
import { ProjectStrip } from "../project/strip";
import { useRepository } from "../project/Repository";
import { useProjectScripts } from "../project/scripts";
import { ChangesSheet, sheet } from "../changes/state";
import { installs } from "../settings/catalog";
import { shortsEnabled } from "../promos/model";
import { app } from "../app/state";
import { useTick } from "../chat/chatStore";
import { ChangesIcon } from "../ui/icons";
import { Bar } from "./Bar";
import { SectionList, useGroups, useSections } from "./Chats";
import { openChanges, openProjectPage, phoneProject } from "./link";
import { Line, Lines } from "./Sheet";
import { ComposeIcon, FoldersIcon, MapIcon, PlayIcon, PlusIcon, SettingsIcon } from "./icons";

const ChatJobs = later(() => import("../chat/ChatJobs").then((m) => m.ChatJobs));
const count = (n: number, one: string) => n + " " + (n === 1 ? one : one + "s");

export function ProjectsTab() {
  const groups = useGroups();
  return <>
    <header class="ph-head">
      <h1>Projects</h1>
      {groups.length > 0 && <button type="button" class="ph-ico" aria-label="3D map" onClick={() => host.showAll()}>{MapIcon}</button>}
      <button type="button" class="ph-ico" aria-label="New project" onClick={() => host.showNewProject()}>{PlusIcon}</button>
    </header>
    <div class="ph-scroll">
      {groups.map((g) => (
        <button type="button" class="ph-row" key={g.key} onClick={() => openProjectPage(g.primary.path)}>
          <ProjectBadgeMark badge={g.badge} size="xl" />
          <span class="ph-row-t">
            <span class="ph-row-1"><b>{g.name}</b><time>{g.at ? ago(g.at).replace(/ ago$/, "").replace("just now", "now") : ""}</time></span>
            <span class="ph-row-2"><span class="ph-row-s">{g.working ? `${g.working} working` : g.chats ? count(g.chats, "chat") : "No chats yet"}{g.where && `, on ${g.where}`}</span></span>
          </span>
        </button>
      ))}
      {!groups.length && <div class="ph-none"><span aria-hidden="true">{FoldersIcon}</span><p>A project is a folder your AIs work in.</p><button type="button" class="ph-btn" onClick={() => host.showNewProject()}>New project</button></div>}
    </div>
  </>;
}

export function ProjectPage({ path }: { path: string }) {
  const projects = useStore("projects"), status = useStore("status"), p = projects.find((x) => x.path === path), name = p?.name || "Project";
  const git = useRepository(path), n = git?.changes?.length || 0, scripts = useProjectScripts(path).runs.filter((r) => r.status === "running");
  const shorts = installs.use().shorts === "on" && !!p && shortsEnabled(status, p);
  const list = useSections(p ? nameKey(p) : "-");
  return <>
    <Bar right={<button type="button" class="ph-ico" aria-label="Project settings" onClick={() => phoneProject(path)}>{SettingsIcon}</button>} />
    <div class="ph-scroll">
      <div class="ph-hero"><ProjectBadgeMark badge={projectBadgeFor(projects, path, name)} size="xl" /><h1>{name}</h1>{git?.branch && <p>{git.branch}</p>}</div>
      <Lines>
        <Line icon={ComposeIcon} name="New chat" onClick={() => host.newChat(path)} more />
        <Line icon={ChangesIcon} name="Changes" value={!git ? "" : git.repo === false ? "No Git yet" : n ? count(n, "file") : "None"} onClick={openChanges} more />
        {scripts.length > 0 && <Line icon={PlayIcon} name="Running now" value={scripts.length === 1 ? scripts[0].name : count(scripts.length, "script")} onClick={() => phoneProject(path)} more />}
        {shorts && <Line icon={PlayIcon} name="Shorts" onClick={() => host.setView("promos")} more />}
      </Lines>
      {list.length ? <SectionList list={list} slim /> : <p class="ph-quiet">No chats here yet.</p>}
    </div>
  </>;
}

export const SetupPage = () => <><Bar title="Project settings" /><div class="ph-scroll ph-pad"><ProjectStrip /></div></>;

export function ChangesPage() {
  const s = sheet.use(), projects = useStore("projects"), nav = useStore("nav"), name = projects.find((p) => p.path === nav.proj)?.name;
  return <><Bar title="Changes" sub={name} /><div class="ph-scroll ph-changes">{s.open && <ChangesSheet />}</div></>;
}

export function JobsPage() {
  useTick();
  const p = app.current ? app.agents.get(app.current) : null;
  return <><Bar title="Scheduled jobs" sub={p?.name} /><div class="ph-scroll ph-pad">{p && <ChatJobs p={p} />}</div></>;
}
