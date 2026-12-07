/* Project kind helpers and active project lookup. */
import { store, type Project } from "../store";

export const isGame = (pr: Project | null | undefined) => !!pr && ["game", "roblox"].includes((pr.type || pr.kind) as string);
export const projOf = (path: string) => store.get().projects.find((x) => x.path === path);
export const isGameProj = (path: string | null | undefined) => !!path && isGame(projOf(path));
export const isPage = (v: string) => v === "newproj" || v === "all";
export const baseName = (p: string) => p.split(/[\/\\]/).filter(Boolean).pop() || p;
export function frontProj(): Project | null {
  const path = store.get().nav.proj;
  return path ? projOf(path) || { path, name: baseName(path) } : null;
}
