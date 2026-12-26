/* The face of a project's Bot by its name, for where only that is known: over its replies, and in the message box. */
import { useStore } from "../store";
import { BotFace } from "../ui/BotFace";
import { projectBadgeFor } from "../sidebar/ProjectBar";
import { countJobs, managers, moodOf, projectName } from "./model";

/** `still`: as it was said, not how it is now. */
export function ProjectBotFace({ bot, size, still }: { bot: string; size: number; still?: boolean }) {
  const m = Object.values(managers.use()).find((x) => x.by === "grok" && x.bot?.name === bot), projects = useStore("projects"), chats = useStore("chats");
  if (!m) return null;
  const name = projectName(m.project);
  return <BotFace name={name} color={projectBadgeFor(projects, m.project, name).bg} size={size} mood={still ? "calm" : moodOf(m, countJobs(m, chats))} />;
}
