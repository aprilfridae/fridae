import { projectBadge } from "../sidebar/badge";
import type { ServerAgent } from "./agents";

export const PORTRAITS = ["headphones", "glasses", "curls", "beanie", "bun", "waves"];
export const TONES = ["Friendly", "Direct", "Thoughtful"] as const;
export type Tone = typeof TONES[number];
export type Appearance = { portrait: string; color: string };
export type Personality = { tone: Tone | null; system_prompt: string };
type Agent = Pick<ServerAgent, "id" | "portrait" | "color">;

// Keep the preset in the real standing instructions, including on older hosts.
// Only unpack the exact first paragraph we emit. Preserve arbitrary custom text.
export const TONE_HINTS: Record<Tone, string> = {
  Friendly: "Be warm and conversational. Lead with the result.",
  Direct: "Get to the point and tell me what needs attention.",
  Thoughtful: "Explain your choices and include concrete examples.",
};

export function agentInstructions({ tone, system_prompt }: Personality): string {
  if (!tone) return system_prompt;
  const intro = `Tone: ${tone}. ${TONE_HINTS[tone]}`;
  return system_prompt ? intro + "\n\n" + system_prompt : intro;
}

export function splitInstructions(prompt: string): Personality {
  for (const tone of TONES) {
    const intro = agentInstructions({ tone, system_prompt: "" });
    if (prompt === intro || prompt.startsWith(intro + "\n\n")) {
      return { tone, system_prompt: prompt.slice(intro.length + 2) };
    }
  }
  return { tone: null, system_prompt: prompt };
}

const appearanceKey = (machine: string, id: string) => "fridae.agent.appearance." + JSON.stringify([machine, id]);
const colorOK = (hex: unknown): hex is string => typeof hex === "string" && /^#[a-f0-9]{6}$/i.test(hex);

// Clients can receive a new UI over LAN sync before the server is upgraded.
// Keep only visual options in this fallback, never the name or instructions.
export function clearAppearance(machine: string, id: string) {
  try { localStorage.removeItem(appearanceKey(machine, id)); } catch { /* Storage unavailable. */ }
}

export function rememberAppearance(machine: string, saved: Agent, { portrait, color }: Appearance) {
  if (saved.portrait && saved.color) return clearAppearance(machine, saved.id);
  try {
    localStorage.setItem(appearanceKey(machine, saved.id), JSON.stringify({ portrait, color }));
  } catch { /* Some embedded browsers block storage. */ }
}

export function agentAppearance(machine: string, agent: Agent): Appearance {
  let local: Partial<Appearance> | null = null;
  if (!agent.portrait || !agent.color) {
    try { local = JSON.parse(localStorage.getItem(appearanceKey(machine, agent.id)) || "null"); } catch { /* Ignore corrupt data. */ }
  }
  const portrait = agent.portrait || local?.portrait;
  const color = agent.color || local?.color;
  // A stable default across clients and renames for agents created before portraits.
  let hash = 0;
  for (const ch of agent.id) hash = (hash * 31 + ch.charCodeAt(0)) >>> 0;
  return {
    portrait: portrait && PORTRAITS.includes(portrait) ? portrait : PORTRAITS[hash % PORTRAITS.length],
    color: colorOK(color) ? color.toUpperCase() : projectBadge(agent.id).bg,
  };
}

const graphemes = new Intl.Segmenter(undefined, { granularity: "grapheme" });

export function agentInitials(name: string): string {
  const words = name.trim().split(/\s+/);
  const first = (word: string) => graphemes.segment(word.toUpperCase()).containing(0)?.segment ?? "—";
  return first(words[0]) + (words.length > 1 ? first(words[words.length - 1]) : "");
}
