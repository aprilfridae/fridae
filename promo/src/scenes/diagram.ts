// This module runs in both the offline planner and the composition. All times are
// integer frames relative to the single diagram sequence. No state survives a seek.
export type Anchor = 'upper' | 'lower' | 'center';
type Placed = {anchor: Anchor};
export type Entity = {id: string; label?: string; color?: string} & (
  | ({type: 'dial'; spokes: number; marker?: boolean} & Placed)
  | ({type: 'sampledCopy'; source: string; hz: number; marker?: boolean} & Placed)
  | {type: 'angle'; source: string}
  | ({type: 'fold'; folds: number} & Placed)
  | ({type: 'plot'; values: number[]; axis?: string; offset?: number} & Placed)
  | ({type: 'flow'; nodes: string[]; unit?: string} & Placed)
);
export type DiagramEvent = {
  frame: number; target: string; speedDegPerSec?: number; progress?: number;
  highlight?: boolean; visible?: boolean; zoom?: number; reading?: number; note?: string;
};
export type Diagram = {
  background?: string; accent?: string; entities: Entity[];
  beats: {id: string; startFrame: number; endFrame: number; cueFrame: number; events: DiagramEvent[]}[];
};

const FPS = 30;
const fields = {
  dial: ['anchor', 'spokes', 'marker'], sampledCopy: ['source', 'anchor', 'hz', 'marker'],
  angle: ['source'], fold: ['anchor', 'folds'],
  plot: ['anchor', 'values', 'axis', 'offset'], flow: ['anchor', 'nodes', 'unit'],
};
const check = (ok: boolean, where: string) => {
  if (!ok) throw new Error('Invalid diagram: ' + where);
};
function keys(value: object, allowed: string[], where: string) {
  check(!!value && typeof value === 'object' && !Array.isArray(value), where + ' must be an object');
  for (const k of Object.keys(value)) check(allowed.includes(k), where + ': unknown property ' + k);
}
const identifier = (s: string) => typeof s === 'string' && /^[a-zA-Z][a-zA-Z0-9_-]{0,47}$/.test(s) && !['constructor','prototype','toString'].includes(s);
const label = (s: string) => typeof s === 'string' && !!s.trim() && Array.from(s).length <= 36 && !/[<>\p{Cc}]|(?:https?|file|data|javascript):/iu.test(s);
const shortLabel = (s: string) => label(s) && Array.from(s).length <= 18;
const color = (s?: string) => s === undefined || (typeof s === 'string' && /^#[a-f0-9]{6}$/i.test(s));
const range = (n: number, lo: number, hi: number) => Number.isFinite(n) && n >= lo && n <= hi;

export function validateDiagram(d: Diagram, frames: number) {
  check(Number.isInteger(frames) && range(frames, 1, 45 * FPS), 'duration must be 1–1350 frames');
  keys(d, ['background','accent','entities','beats'], 'scene');
  check(color(d.background) && color(d.accent), 'use #RRGGBB colors');
  check(Array.isArray(d.entities) && range(d.entities.length, 1, 64), 'expected 1–64 entities');
  check(Array.isArray(d.beats) && range(d.beats.length, 1, 12), 'expected 1–12 beats');
  const entities = new Map<string, Entity>();
  for (const e of d.entities) {
    check(!!e && typeof e.type === 'string' && Object.hasOwn(fields, e.type), 'unknown entity type');
    keys(e, ['id', 'type', 'color', 'label', ...fields[e.type]], e.id);
    check(identifier(e.id) && !entities.has(e.id), 'duplicate or invalid entity ID ' + e.id);
    entities.set(e.id, e);
    check(color(e.color) && (e.label === undefined || label(e.label)), e.id + ': invalid color or label');
    if (e.type !== 'angle') check(['upper','lower','center'].includes(e.anchor), e.id + ': invalid anchor');
    if ('marker' in e) check(typeof e.marker === 'boolean' && (e.type === 'dial' || !e.marker), e.id + ': only a dial can have a marker');
    if (e.type === 'dial') check(Number.isInteger(e.spokes) && range(e.spokes, 3, 32), e.id + ': expected 3–32 spokes');
    if (e.type === 'sampledCopy') check(Number.isInteger(e.hz) && range(e.hz, 1, FPS), e.id + ': expected 1–30 Hz');
    if (e.type === 'fold') check(Number.isInteger(e.folds) && range(e.folds, 1, 24), e.id + ': expected 1–24 folds');
    if (e.type === 'plot' && 'axis' in e) check(shortLabel(e.axis!), e.id + ': invalid axis');
    if (e.type === 'plot' && 'offset' in e) check(Number.isInteger(e.offset) && range(e.offset!, 0, 1e6), e.id + ': invalid offset');
    if (e.type === 'flow' && 'unit' in e) check(shortLabel(e.unit!), e.id + ': invalid unit');
    if (e.type === 'plot') check(Array.isArray(e.values) && range(e.values.length, 2, 128) &&
      e.values.every(v => range(v, -1e9, 1e9)), e.id + ': expected 2–128 finite data points within ±1e9');
    if (e.type === 'flow') check(Array.isArray(e.nodes) && range(e.nodes.length, 2, 8) &&
      e.nodes.every(shortLabel), e.id + ': expected 2–8 node labels');
  }
  for (const e of d.entities) {
    if (e.type === 'sampledCopy' || e.type === 'angle') {
      const kind = entities.get(e.source)?.type;
      check(kind === 'dial' || (e.type === 'angle' && kind === 'sampledCopy'), e.id + ': invalid source ' + e.source);
    }
  }
  const ids = new Set<string>();
  let count = 0, last = 0;
  for (const b of d.beats) {
    keys(b, ['id','startFrame','endFrame','cueFrame','events'], 'beat');
    check(identifier(b.id) && !ids.has(b.id), 'duplicate or invalid beat ID ' + b.id);
    ids.add(b.id);
    check(b.startFrame === last && Number.isInteger(b.endFrame) && Number.isInteger(b.cueFrame) &&
      range(b.cueFrame, last, b.endFrame - 1) && b.endFrame <= frames, b.id + ': check beat boundaries and cue');
    last = b.endFrame;
    check(Array.isArray(b.events) && b.events.length > 0, b.id + ': expected one or more events');
    count += b.events.length;
    check(count <= 256, b.id + ': expected ≤256 events in total');
    for (const ev of b.events) {
      keys(ev, ['target','frame','speedDegPerSec','progress','visible','highlight','zoom','reading','note'], b.id);
      const where = b.id + '/' + ev.target;
      check(Object.keys(ev).length > 2 && entities.has(ev.target) && Number.isInteger(ev.frame) && range(ev.frame, b.startFrame, last - 1), where + ': unknown target or frame outside beat');
      if ('speedDegPerSec' in ev) {
        check(entities.get(ev.target)?.type === 'dial' && range(ev.speedDegPerSec!, -1440, 1440), where + ': speed requires a dial and ≤1440°/s magnitude');
        for (const e of d.entities) if (e.type === 'sampledCopy' && e.source === ev.target) {
          const sample = Math.floor(ev.frame * e.hz / FPS);
          check(Math.ceil(sample * FPS / e.hz) === ev.frame, where + ': change speed on an exposure boundary');
        }
      }
      if ('reading' in ev) check(entities.get(ev.target)?.type === 'flow' && range(ev.reading!, 0, 1e6), where + ': reading requires a flow and 0–1000000');
      if ('note' in ev) check(entities.get(ev.target)?.type === 'flow' && shortLabel(ev.note!), where + ': note requires a flow and 1–18 characters');
      if ('progress' in ev) check(range(ev.progress!, 0, 1), where + ': progress must be 0–1');
      if ('zoom' in ev) check(range(ev.zoom!, 0.5, 1.5), where + ': zoom must be 0.5–1.5');
      for (const k of ['highlight','visible'] as const) if (k in ev) check(typeof ev[k] === 'boolean', where + ': ' + k + ' must be boolean');
    }
  }
  check(last === frames, 'beats must cover the complete scene');
}

function rotation(events: DiagramEvent[], frame: number) {
  let angle = 0, speed = 0, last = 0;
  for (const e of events) {
    if (e.frame > frame) break;
    if (e.speedDegPerSec === undefined) continue;
    angle += (e.frame - last) * speed / FPS;
    last = e.frame;
    speed = e.speedDegPerSec;
  }
  return {angle: angle + (frame - last) * speed / FPS, speed};
}

// Explicit keyframes are destinations. A single key after frame zero ramps
// from the neutral state. Repeating a value creates a hold.
function tween(events: DiagramEvent[], key: 'progress' | 'zoom' | 'reading', frame: number, fallback: number) {
  let last = 0, value = key === 'zoom' ? 1 : 0, found = false;
  for (const ev of events) {
    const next = ev[key];
    if (next === undefined) continue;
    if (ev.frame > frame) {
      const t = (frame - last) / (ev.frame - last);
      return value + (next - value) * (key === 'zoom' ? t * t * (3 - 2 * t) : t);
    }
    found = true;
    last = ev.frame;
    value = next;
  }
  return found ? value : fallback;
}

// Unless explicitly keyed, show the spoke separation, reach the true
// advance at the spoken cue, then reveal the residual and hold it.
function angleProgress(d: Diagram, start: number, frame: number) {
  const beat = d.beats.find(b => b.startFrame <= start && start < b.endFrame)!;
  const span = beat.endFrame - start;
  const cue = beat.cueFrame > start ? beat.cueFrame : start + Math.floor(span * 0.35);
  if (frame <= cue) return 0.65 * (frame - start) / Math.max(1, cue - start);
  const remaining = beat.endFrame - cue;
  const delay = Math.floor(remaining * 0.38);
  return 0.65 + 0.35 * Math.min(1, Math.max(0, frame - cue - delay) / Math.max(1, remaining * 0.27));
}

export function evaluateDiagram(d: Diagram, frame: number) {
  const events = d.beats.flatMap(b => b.events).sort((a,b) => a.frame - b.frame);
  const find = (id: string) => d.entities.find(e => e.id === id)!;
  return d.entities.map(entity => {
    const own = events.filter(e => e.target === entity.id);
    const source = entity.type === 'angle' ? find(entity.source) : entity;
    const dial = source.type === 'sampledCopy' ? find(source.source) : source;
    const spokes = dial.type === 'dial' ? dial.spokes : 1;
    const pitch = 360 / spokes;
    const motion = events.filter(e => e.target === dial.id);
    const camera = source.type === 'sampledCopy' ? source : d.entities.find(e => e.type === 'sampledCopy' && e.source === dial.id);
    const hz = camera?.type === 'sampledCopy' ? camera.hz : 0;
    // The shutter can fall between output frames (e.g. 7.5 at 4 Hz).
    const index = Math.floor(frame * hz / FPS);
    const at = (n: number) => rotation(motion, n * FPS / hz).angle;
    const real = rotation(motion, frame);
    const angle = source.type === 'sampledCopy' ? at(index) : real.angle;
    const advance = hz ? at(index || 1) - at(Math.max(0, index - 1)) : pitch;
    const apparent = advance - Math.round(advance / pitch) * pitch;
    let note: string | undefined;
    let visible = true, highlight = false, start = 0, emphasis = 0, last = 0;
    for (const ev of own) {
      if (ev.frame > frame) break;
      if (ev.visible && !visible) start = ev.frame;
      note = ev.note ?? note;
      visible = ev.visible ?? visible;
      if (ev.highlight !== undefined) {
        emphasis += (Number(highlight) - emphasis) * Math.min(1, (ev.frame - last) / 10);
        last = ev.frame;
      }
      highlight = ev.highlight ?? highlight;
    }
    emphasis += (Number(highlight) - emphasis) * Math.min(1, (frame - last) / 10);
    const animated = entity.type === 'plot' || entity.type === 'flow' || entity.type === 'fold';
    const auto = entity.type === 'angle' ? angleProgress(d, start, frame)
      : animated ? Math.min(1, frame / Math.max(1, d.beats.at(-1)!.endFrame - 1)) : 1;
    return {entity, angle, spokes, pitch, hz, advance, apparent, speed: real.speed,
      note, hasNote: entity.type === 'flow' && own.some(ev => ev.note !== undefined),
      hasReading: entity.type === 'flow' && (entity.unit !== undefined || own.some(ev => ev.reading !== undefined)),
      reading: tween(own, 'reading', frame, 0),
      visible, highlight, emphasis, zoom: tween(own, 'zoom', frame, 1), progress: tween(own, 'progress', frame, auto)};
  });
}
export type DiagramState = ReturnType<typeof evaluateDiagram>[number];
