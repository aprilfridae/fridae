/* The face of a project's Bot, in the project's main colour, and how it is just now. */
import { useStore } from "../store";
import { BotFace, type Mood } from "../ui/BotFace";
import { useMainColor } from "../ui/mainColor";
import type { ProjectBadge } from "../sidebar/badge";
import { projectBadgeFor } from "../sidebar/ProjectBar";
import { byBot, countJobs, managers, moodOf, projectName, type Manager } from "./model";

export const BadgeFace = ({ badge, size, mood, done }: { badge: ProjectBadge; size: number; mood?: Mood; done?: number }) => <BotFace color={useMainColor(badge)} size={size} mood={mood} done={done} />;

/** A project's face, in no particular mood. */
export function ProjectFace({ project, size, mood, done }: { project: string; size: number; mood?: Mood; done?: number }) {
  return <BadgeFace badge={projectBadgeFor(useStore("projects"), project, projectName(project))} size={size} mood={mood} done={done} />;
}
export function BotFaceOf({ m, size }: { m: Manager; size: number }) {
  const chats = useStore("chats"), n = countJobs(m, chats);
  return <ProjectFace project={m.project} size={size} mood={moodOf(m, n, !!chats.find((c) => c.id === m.chat)?.busy)} done={n.done} />;
}
/** By the Bot's name, for where only that is known: over its replies (`still`: as it was said, not how it is now). */
export function ProjectBotFace({ bot, size, still }: { bot: string; size: number; still?: boolean }) {
  const m = Object.values(managers.use()).find((x) => byBot(x) && !x.twin && x.bot?.name === bot);
  return !m ? null : still ? <ProjectFace project={m.project} size={size} /> : <BotFaceOf m={m} size={size} />;
}
/** The Chief of Staff's chat before the first word in it. */
export const ChiefHello = ({ cls }: { cls: string }) => <div class={cls + " bot-hello"}>
  <BotFace size={72} />
  <h1>Chief of Staff</h1>
  <p class="lede">Say what you want done. For any of your projects. The project's Bot does it, or a chat there, and you hear here how it went. You can still chat in each project yourself.</p>
</div>;
/** A Bot's chat before the first word in it. */
export function BotHello({ m, cls }: { m: Manager; cls: string }) {
  return <div class={cls + " bot-hello"}>
    <BotFaceOf m={m} size={72} />
    <h1>{m.bot?.name}</h1>
    <p class="lede">{m.role ? m.role + "." : `Tell it what you need for ${projectName(m.project)}. It puts chats to work, sets up routines, and reports back here.`}</p>
  </div>;
}
