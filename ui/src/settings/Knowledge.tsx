/* Settings, Knowledge / Memory: profile, automatic learning, skill cleanup, change history, and knowledge index. */
import { Rag } from "./Rag";
import { AboutYou } from "./AboutYou";
import { Learning } from "./Learning";
import { SkillsCleanup } from "./SkillsCleanup";
import { History } from "./History";
import { changed } from "./skills-data";

export function Knowledge() {
  changed.use();
  return <><AboutYou /><Learning /><SkillsCleanup /><History /><Rag /></>;
}
