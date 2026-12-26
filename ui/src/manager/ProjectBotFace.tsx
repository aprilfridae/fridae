/* The face of a project's Bot, in the project's main colour, and how it is just now. */
import { useStore } from "../store";
import { BotFace, type Mood } from "../ui/BotFace";
import { useMainColor } from "../ui/mainColor";
import type { ProjectBadge } from "../sidebar/badge";
import { projectBadgeFor } from "../sidebar/ProjectBar";
import { countJobs, managers, moodOf, projectName } from "./model";

export const BadgeFace = ({ badge, size, mood, done }: { badge: ProjectBadge; size: number; mood?: Mood; done?: number }) => <BotFace color={useMainColor(badge)} size={size} mood={mood} done={done} />;

export function ProjectFace({ project, size }: { project: string; size: number }) {
  const m = managers.use()[project], projects = useStore("projects"), chats = useStore("chats"), n = m && countJobs(m, chats);
  return <BadgeFace badge={projectBadgeFor(projects, project, projectName(project))} size={size} mood={m && n ? moodOf(m, n) : "asleep"} done={n?.done} />;
}
/** By the Bot's name, for where only that is known: over its replies (`still`: as it was said, not how it is now). */
export function ProjectBotFace({ bot, size, still }: { bot: string; size: number; still?: boolean }) {
  const m = Object.values(managers.use()).find((x) => x.by === "grok" && x.bot?.name === bot), projects = useStore("projects");
  if (!m) return null;
  return still ? <BadgeFace badge={projectBadgeFor(projects, m.project, projectName(m.project))} size={size} /> : <ProjectFace project={m.project} size={size} />;
}
