import type { Member, Project, Team } from "../store";

export function memberOf(teams: Record<string, Team>, id: string): Member | null {
  if (!id) return null;
  for (const lead in teams) {
    const s = teams[lead];
    const m = s.run && (s.members || []).find((x) => x?.id === id);
    if (m) return m;
  }
  return null;
}

export const SW: Record<string, { word: string; dot: string }> = {
  working: { word: "working", dot: " live" },
  parked: { word: "parked", dot: " park" },
  verifying: { word: "being checked", dot: " verify" },
  merged: { word: "merged", dot: " ok" },
  stopped: { word: "stopped", dot: "" },
  failed: { word: "failed", dot: " bad" },
};

const SW_TIPS: Record<string, (t: string) => string> = {
  working: (t) => `Working on its part now, in its own copy of the ${t}.`,
  parked: () => "Done for now, or waiting on someone. Parked costs nothing; a mention on the board wakes it.",
  verifying: (t) => `Its part is being checked before it goes into the ${t}.`,
  merged: (t) => `Checked and added to the run's copy of the ${t}. It reaches your ${t} only with your yes.`,
  stopped: (t) => `Stopped. Its copy of the ${t} was let go.`,
  failed: () => "Its check did not pass. The board says what failed, and it is asked to fix it.",
};

export function swTip(status: string | undefined, thing: string, role?: string) {
  if (status === "working" && role === "librarian") {
    return "Looking it up in the knowledge base now. The answer comes on the board in a few seconds.";
  }
  return status && SW_TIPS[status] ? SW_TIPS[status](thing) : "";
}

export function splitExpert(name?: string, expert?: string): [string, string] {
  const n = String(name || ""), i = n.indexOf(":");
  if (expert) return [expert, i >= 0 && n.slice(0, i).trim() === expert ? n.slice(i + 1).trim() : n === expert ? "" : n];
  return i >= 0 ? [n.slice(0, i).trim(), n.slice(i + 1).trim()] : ["Helper", n];
}

export function thingOf(projects: Project[], path: string | null) {
  const pr = path ? projects.find((x) => x.path === path) : null;
  const t = pr && (pr.type || (pr as any).kind);
  return t === "game" || t === "roblox" ? "game" : "project";
}

export const bornAt = (id: string) => {
  const m = /^c(\d+)-(\d+)/.exec(id || "");
  return m ? +m[1] + +m[2] / 1e6 : 0;
};
