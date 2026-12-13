import { Group } from "../ui/Group";
import { Segmented } from "../ui/Segmented";
import { SettingsRow } from "../ui/SettingsRow";
import { PROJECT_COLORS, ProjectBadgeMark } from "../ui/projectIcon";
import type { ServerAgent } from "./agents";
import { AG_ICONS } from "./shared";
import { agentAppearance, agentInitials, TONES, TONE_HINTS, type Appearance, type Personality, type Tone } from "./profile";
import "./identity.css";

const colorNames = ["Graphite", "Slate", "Coral", "Amber", "Emerald", "Teal", "Blue", "Indigo", "Violet", "Rose"];

export function agentColor(machine: string, agent: ServerAgent) {
  return agentAppearance(machine, agent).color;
}

type BadgeSize = "sm" | "md" | "xl";

function Monogram({ name, color, size = "xl" }: { name: string; color: string; size?: BadgeSize }) {
  return <ProjectBadgeMark size={size} badge={{
    initials: agentInitials(name),
    bg: `color-mix(in srgb, ${color} 78%, black)`,
  }} />;
}

export function AgentBadge({ machine, agent, size }: { machine: string; agent: ServerAgent; size?: BadgeSize }) {
  return <Monogram name={agent.name} color={agentColor(machine, agent)} size={size} />;
}

type Profile = Appearance & Personality & { name: string; role_summary: string };

export function Identity({ draft, patch, conflict, fixedName }: {
  draft: Profile; patch: (p: Partial<Profile>) => void; conflict: boolean; fixedName: boolean;
}) {
  return <>
    <Group title="Identity">
      <div class="ag-identity">
        <Monogram name={draft.name} color={draft.color} />
        <div class="ag-id-text">
          <input id="ag-name" type="text" class="field" aria-label="Agent name" placeholder="Agent name"
            readOnly={fixedName} maxLength={80} aria-invalid={conflict} value={draft.name}
            onInput={e => patch({ name: e.currentTarget.value })} />
          <input id="ag-role" type="text" class="field" aria-label="Short description" placeholder="Short description"
            maxLength={240} value={draft.role_summary} onInput={e => patch({ role_summary: e.currentTarget.value })} />
          {conflict && <small role="alert">That name is already in use.</small>}
        </div>
      </div>
      <SettingsRow title="Color" ctl={
        <div class="pd-swatches" role="group" aria-label="Agent color">
          {PROJECT_COLORS.map((color, i) => (
            <button type="button" key={color} class={"pd-swatch" + (draft.color === color ? " on" : "")}
              style={{ background: color }} title={colorNames[i]} aria-label={colorNames[i]}
              aria-pressed={draft.color === color} onClick={() => patch({ color })}>
              {draft.color === color && AG_ICONS.check}
            </button>
          ))}
        </div>
      } />
    </Group>
    <Group title="Personality">
      <SettingsRow title="Tone" ctl={
        <Segmented<Tone> label="Tone" value={draft.tone} onPick={tone => patch({ tone })}
          options={TONES.map(value => ({ value, label: value, title: TONE_HINTS[value] }))} />
      } />
      <div class="ag-instructions">
        <label for="ag-sys">How should {draft.name.trim() || "this agent"} work?</label>
        <textarea id="ag-sys" class="field" rows={3} value={draft.system_prompt}
          placeholder={draft.tone ? TONE_HINTS[draft.tone] : "Add standing instructions for chats and jobs."}
          onInput={e => patch({ system_prompt: e.currentTarget.value })} />
      </div>
    </Group>
  </>;
}
