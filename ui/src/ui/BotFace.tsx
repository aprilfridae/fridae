/* A project's Bot: a soft solid shape in the project's colour with two small eyes. Which shape follows from its name, so
   it is the same one everywhere. Its eyes say how it is: at work they look about, when it needs the user they are wide,
   while it is made it sleeps. Drawn here. */
import "./botFace.css";

export type Mood = "calm" | "busy" | "needs" | "asleep";
const SHAPES = [
  <path d="M16 3.2c7.6 0 12.8 5.2 12.8 12.8S23.6 28.8 16 28.8 3.2 23.6 3.2 16 8.4 3.2 16 3.2Z" />,
  <path d="M16 3.4c5.4 0 8 4 10.2 9.6 3 7.8 2 15.6-10.2 15.6S2.8 20.8 5.8 13C8 7.4 10.6 3.4 16 3.4Z" />,
  <><circle cx="10.8" cy="11" r="7.7" /><circle cx="21.2" cy="11" r="7.7" /><circle cx="10.8" cy="21" r="7.7" /><circle cx="21.2" cy="21" r="7.7" /></>,
  <path d="M16 3.4c10 0 12.6 2.6 12.6 12.6S26 28.6 16 28.6 3.4 26 3.4 16 6 3.4 16 3.4Z" />,
  <rect x="2.4" y="6.6" width="27.2" height="19.6" rx="9.8" />,
];
export const shapeOf = (name: string) => { let h = 7; for (const c of name) h = (h * 31 + c.charCodeAt(0)) >>> 0; return h % SHAPES.length; };

/** `alive`: it blinks now and then also when nothing happens. Not in lists, where many would draw for nobody. */
export function BotFace({ name, color, size = 28, mood = "calm", alive }: { name: string; color?: string; size?: number; mood?: Mood; alive?: boolean }) {
  const shape = shapeOf(name);
  return (
    <svg class={"bot-face is-" + mood + (alive ? " alive" : "")} width={size} height={size} viewBox="0 0 32 32" aria-hidden="true" style={{ color: color || "var(--text)", "--bf-wait": `-${shape * 1.3}s` } as any}>
      <g class="bf-body" fill="currentColor">{SHAPES[shape]}</g>
      <g class="bf-look"><g class="bf-eyes" transform="rotate(7 16 16)" fill={color ? "#fff" : "var(--bg)"}>
        <rect class="bf-eye" x="10.4" y="11.8" width="3.9" height="7.8" rx="1.95" /><rect class="bf-eye" x="17.7" y="11.8" width="3.9" height="7.8" rx="1.95" />
      </g>
      <g class="bf-smile" fill="none" stroke={color ? "#fff" : "var(--bg)"} stroke-width="2.2" stroke-linecap="round"><path d="M10.4 16.6c.7-2.4 3.5-2.4 4.2 0M17.6 16.6c.7-2.4 3.5-2.4 4.2 0" /></g></g>
    </svg>
  );
}
