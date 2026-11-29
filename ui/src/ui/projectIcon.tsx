/* A project's icon: a folder, or for a game (a project of kind "game") a little game controller. Line drawings at
   16 by 16 in the colour of the text, `w` their line width (the sidebar's 1.3, the palette's 1.5). */
import type { Project } from "../store";

export const isGame = (p?: Pick<Project, "kind" | "type"> | null) => !!p && (p.kind || p.type) === "game";

export function ProjectIcon({ game, w = 1.3 }: { game?: boolean; w?: number }) {
  if (!game) return (
    <svg aria-hidden="true" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width={w} stroke-linejoin="round">
      <path d="M2 4.5A1.5 1.5 0 0 1 3.5 3h2.6l1.5 1.6h4.9A1.5 1.5 0 0 1 14 6.1v5.4a1.5 1.5 0 0 1-1.5 1.5h-9A1.5 1.5 0 0 1 2 11.5z" />
    </svg>
  );
  /* the controller: its body with two handles, a cross on the left, two buttons on the right */
  return (
    <svg aria-hidden="true" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width={w} stroke-linejoin="round" stroke-linecap="round">
      <path d="M5 4h6a3 3 0 0 1 2.93 2.36l.83 3.86a1.6 1.6 0 0 1-2.76 1.38L10.2 9.8H5.8l-1.8 1.8a1.6 1.6 0 0 1-2.76-1.38l.83-3.86A3 3 0 0 1 5 4z" />
      <path d="M4.9 5.9v2.4M3.7 7.1h2.4" />
      <circle cx="10.5" cy="6.4" r="0.7" fill="currentColor" stroke="none" />
      <circle cx="11.9" cy="7.8" r="0.7" fill="currentColor" stroke="none" />
    </svg>
  );
}
