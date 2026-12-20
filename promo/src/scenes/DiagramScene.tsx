import React, {useLayoutEffect, useRef} from 'react';
import {useCurrentFrame} from 'remotion';
import type {DiagramScene as Scene} from '../plan';
import {evaluateDiagram, type Diagram, type DiagramState, type Entity} from './diagram';
import {reportDiagramBounds} from './diagramBounds';

export const diagramFont = {family: 'Inter SemiBold', file: 'Inter-SemiBold.ttf', weight: 600};

const deg = Math.PI / 180;
const point = (r: number, a: number) => [r * Math.sin(a * deg), -r * Math.cos(a * deg)];
const arcTo = (r: number, a: number, b: number) =>
  ' A' + r + ' ' + r + ' 0 ' + (Math.abs(b-a) > 180 ? 1 : 0) + ' ' + (b > a ? 1 : 0) + ' ' + point(r,b);
// A single SVG arc with identical endpoints disappears at a full revolution.
function arc(r: number, a: number, b: number) {
  const count = Math.max(1, Math.ceil(Math.abs(b - a) / 180));
  const step = (b - a) / count;
  let path = 'M' + point(r, a);
  for (let i = 0; i < count; i++) path += arcTo(r, a + step * i, a + step * (i + 1));
  return path;
}
const number = (v: number, signed = false) => {
  const n = Math.round(v * 100) / 100;
  return (signed && n > 0 ? '+' : '') + String(n).replace('-', '−');
};
const atY = {upper: 448, center: 710, lower: 972};
const clamp = (n: number, max: number) => Math.min(max, Math.max(0.5, n));
function tag(e: Entity, pad = 0) {
  return {'data-entity': e.id, 'data-source': 'source' in e ? e.source : undefined, 'data-pad': pad};
}

type LabelProps = {x: number; y: number; width: number; size: number; children: string; fill?: string; center?: boolean};
// Fonts have already loaded. Fit a real run, including kerning, before measuring
// this frame. Scaling around the baseline keeps the text anchor stationary.
function Label({x,y,width,size,children,fill,center}: LabelProps) {
  const ref = useRef<SVGTextElement>(null);
  useLayoutEffect(() => {
    const el = ref.current!;
    el.setAttribute('transform', 'scale(' + Math.min(1, width / Math.max(1, el.getComputedTextLength())) + ')');
  }, [children,width,size]);
  return <g transform={`translate(${x} ${y})`}><text ref={ref} fill={fill} fontSize={size}
    textAnchor={center ? 'middle' : 'start'}>{children}</text></g>;
}

type Rig = {s: DiagramState; y: number; ink: string; accent: string; paper: string};
function splitLabel(label: string) {
  if (label.length <= 13) return [label];
  const spaces = Array.from(label.matchAll(/ /g), m => m.index!);
  const split = spaces.sort((a,b) => Math.abs(a-label.length/2) - Math.abs(b-label.length/2))[0];
  return split ? [label.slice(0,split),label.slice(split+1)] : [label];
}

function Wheel({s,y,ink,accent,paper,detail}: Rig & {detail: boolean}) {
  const e = s.entity;
  if (e.type !== 'dial' && e.type !== 'sampledCopy') return null;
  const sampled = e.type === 'sampledCopy';
  const marker = !sampled && (e.marker ?? true);
  // Identical spokes repeat after one pitch. Canonicalize the drawn angle
  // so even rasterization is identical during an apparent stop.
  const rotation = sampled ? s.angle - Math.round(s.angle / s.pitch) * s.pitch : s.angle;
  const color = e.color ?? accent;
  const direction = sampled ? s.apparent : s.speed;
  const face = s.highlight ? color : ink;
  const scale = clamp(s.zoom * (1 + s.emphasis * 0.14), 1.14) * 0.94;
  const labels = splitLabel(e.label ?? (sampled ? 'Camera' : 'Wheel'));
  const spacing = sampled && s.highlight && Math.abs(direction) > 1e-7;
  const spokes = Array.from({length:s.spokes}, (_,i) => i * s.pitch);
  const half = Math.min(10, 95 / s.spokes);
  const value = sampled ? number(s.apparent,true) + '°' : number(s.speed) + '°/s';
  const ticks = Array.from({length:60}, (_,i) => {
    const a = i * 6;
    return 'M' + point(i % 5 ? 207 : 201,a) + 'L' + point(213,a);
  }).join(' ');
  return <g transform={`translate(364 ${y})`}>
    <g transform={`scale(${scale})`}>
      {/* The tick path encloses the entire rig. Rotated child bounding
          rectangles would otherwise report empty space outside the wheel. */}
      <path {...tag(e,1)} d={ticks} stroke={ink} strokeWidth={2} opacity={0.42}/>
      <circle r={185} stroke={face} strokeWidth={16} fill={paper}/>
      <circle r={167} stroke={face} strokeWidth={2} opacity={0.35} fill="none"/>
      {detail && sampled && <g transform={`rotate(${rotation - s.apparent})`}>
        {spokes.map(a => <path key={a} transform={`rotate(${a})`} d="M0 -32V-164" stroke={color}
          opacity={0.62} strokeWidth={5} strokeDasharray="9 6"/>)}
      </g>}
      <g transform={`rotate(${rotation})`}>
        {spokes.map(a => <path key={a} transform={`rotate(${a})`} fill={face}
          d={`M${-half} -18 L${-half * 0.58} -159 Q${-half * 0.58} -177 ${-half * 1.65} -179 L${half * 1.65} -179 Q${half * 0.58} -177 ${half * 0.58} -159 L${half} -18Z`}/>)}
        {marker && <>
          {s.speed !== 0 && <path d={arc(185, -Math.sign(s.speed) * 52, 0)} fill="none" stroke={color} strokeWidth={17}/>}
          <circle cy={-185} r={22} fill={color} stroke={paper} strokeWidth={6}/>
        </>}
      </g>
      {spacing && <g transform={`rotate(${rotation >= 0 ? rotation - s.pitch : rotation})`}>
        <path d={'M0 0L0 -165' + arcTo(165,0,s.pitch) + 'Z'} fill={color} opacity={0.23}/>
        <path d={arc(135,0,s.pitch)} stroke={ink} strokeWidth={8} fill="none"/>
      </g>}
      <circle r={32} fill={face}/>
      <circle r={16} fill={paper}/>
      <circle r={7} fill={color}/>
    </g>
    {!detail && <g {...tag(e,4)} transform="translate(248 0)">
      {labels.map((line,i) => <Label key={i} x={0} y={-91 + (i + 1 - labels.length)*44} width={282} size={42}>{line}</Label>)}
      <Label x={0} y={-37} width={282} size={36} fill={color}>{spacing ? 'Spoke spacing' : sampled ? 'Per snapshot' : e.spokes + ' spokes'}</Label>
      <Label x={-2} y={66} width={284} size={80}>{spacing ? number(s.pitch) + '°' : value}</Label>
      {!spacing && <g transform="translate(0 120)" stroke={color} strokeWidth={8} fill="none" strokeLinecap="round" strokeLinejoin="round">
        {Math.abs(direction) < 1e-7 ? <path d="M6 -13V13 M26 -13V13"/> :
          <path d="M3 0H111 M97 -14L111 0L97 14" transform={direction < 0 ? 'translate(114 0) scale(-1 1)' : undefined}/>}
      </g>}
    </g>}
  </g>;
}

// A registered close-up of the sector between two old spokes. This maintains
// a stationary reference while the sampled wheel keeps ticking on its own clock.
function Angle({s,y,ink,accent}: Rig) {
  const color = s.entity.color ?? accent;
  const {pitch, advance, apparent, progress} = s;
  const sweep = advance * Math.min(1, progress / 0.65);
  const nearest = advance - apparent;
  const reveal = Math.max(0, (progress - 0.65) / 0.35);
  const start = -pitch / 2;
  const r = pitch <= 60 && Math.abs(advance) <= 60 ? 204 : 100;
  const first = point(r,start);
  const next = point(r,start + pitch);
  const current = point(r,start + sweep);
  const focused = progress > 0 && s.hz > 0;
  const value = focused ? number(advance) : number(pitch);
  const title = s.entity.label ?? (focused ? 'Advance' : 'Spoke spacing');
  const shortArc = Math.abs(advance) <= 60 && pitch <= 60;
  return <g {...tag(s.entity,6)} transform={`translate(750 ${y}) scale(${clamp(s.zoom,1.04)})`}>
    <Label x={0} y={-181} size={36} width={262} center>{title}</Label>
    <Label x={0} y={-102} size={72} width={258} center fill={color}>{value + '°'}</Label>
    <g transform={`translate(0 ${shortArc ? 126 : 20})`}>
      <path d={`M${first} L0 0 L${next}`} stroke={ink} strokeWidth={5} strokeDasharray="11 7" fill="none" opacity={0.75}/>
      <path d={arc(r,start,start+pitch)} stroke={ink} strokeWidth={5} fill="none" opacity={0.65}/>
      <path d={arc(r - 28,start,start + sweep)} stroke={color} strokeWidth={10} fill="none"/>
      {progress > 0 && <path d={'M0 0L' + current} stroke={color} strokeWidth={8}/>}
      {reveal > 0 && <path d={arc(r+8,start + nearest,start + nearest + apparent * reveal)}
        stroke={ink} strokeWidth={12} fill="none" strokeLinecap="round"/>}
      <circle r={8} fill={ink}/>
    </g>
    {reveal > 0 && focused && <g opacity={Math.min(1,reveal*4)}>
      <Label x={0} y={202} size={50} width={262} center>{number(apparent,true) + '°'}</Label>
    </g>}
  </g>;
}

// Alternate right-to-left and bottom-to-top folds. Reframe the stack as it
// closes so that even the 24th fold stays legible without drawing 2^24 sheets.
function Fold({s,y,ink,accent,paper}: Rig) {
  const e = s.entity;
  if (e.type !== 'fold') return null;
  const color = e.color ?? accent;
  const pos = s.progress * e.folds;
  const done = Math.floor(pos + 1e-9);
  const vertical = done % 2 === 1;
  const t = Math.max(0, pos - done);
  const turn = Math.PI * t * t * (3 - 2 * t);
  const lift = Math.sin(turn);
  const edge = Math.cos(turn);
  // In hinge coordinates the fixed half spans [-a, 0]. The free edge
  // swings towards the viewer, then settles on top of that half.
  const a = vertical ? 140 : 200;
  const b = vertical ? 100 : 140;
  const reach = a * edge;
  const flare = b * (1 + lift * 0.16);
  const scale = vertical ? 1 + (1 - edge) / 2 : 1;
  const shift = a * (1 - edge) / 4;
  const layers = 2 ** done;
  const flap = `M0 ${-b} L${reach} ${-flare} V${flare} L0 ${b}Z`;
  return <g {...tag(e,4)} transform={`translate(518 ${y}) scale(${clamp(s.zoom,1.04)})`}>
    <g transform={`translate(-146 0) rotate(${vertical ? 90 : 0}) scale(${scale}) translate(${shift} 0)`}>
      <rect x={-a} y={-b} width={a} height={2*b} fill={ink}/>
      <path d={flap}
        fill={ink} stroke={paper} strokeWidth={2} strokeOpacity={lift * 0.5}/>
      <path d={flap}
        fill={color} opacity={lift * (s.highlight ? 1 : 0.75)}/>
      <path d={`M0 ${-b}V${b}`} stroke={paper} strokeWidth={3} strokeDasharray="8 7"
        opacity={done < e.folds ? 0.5 * (1-t) : 0}/>
    </g>
    <Label x={88} y={-98} size={40} width={268}>{e.label ?? 'Folds'}</Label>
    <Label x={86} y={-18} size={74} width={270} fill={color}>{done + ' / ' + e.folds}</Label>
    <Label x={88} y={73} size={60} width={268}>{layers.toLocaleString('en-US')}</Label>
    <Label x={88} y={123} size={36} width={268}>{layers === 1 ? 'layer' : 'layers'}</Label>
  </g>;
}

function Plot({s,y,ink,accent,paper}: Rig) {
  const e = s.entity;
  if (e.type !== 'plot') return null;
  const color = e.color ?? accent;
  const min = Math.min(...e.values), max = Math.max(...e.values);
  const showAxis = e.axis !== undefined || e.offset !== undefined;
  const footer = showAxis ? 64 : 0;
  const height = (e.anchor === 'center' ? 580 : 275) - footer;
  const axis = (v: number) => max === min ? height / 2 : height * (max - v) / (max - min);
  const pos = s.progress * (e.values.length - 1);
  const ix = Math.floor(pos);
  const value = e.values[ix] + (pos - ix) * ((e.values[ix+1] ?? e.values[ix]) - e.values[ix]);
  const x = (i: number) => 665 * i / (e.values.length - 1);
  const path = e.values.slice(0,ix + 1).map((v,i) => (i ? 'L' : 'M') + x(i) + ' ' + axis(v)).join(' ') +
    ' L' + x(pos) + ' ' + axis(value);
  return <g transform={`translate(518 ${y}) scale(${clamp(s.zoom,1.08)}) translate(-332 ${40 - (height + footer) / 2})`}>
    <g {...tag(e)}>
      <Label x={0} y={-60} width={390} size={45}>{e.label ?? ''}</Label>
      {showAxis && <Label x={332} y={height + 60} width={665} size={38} center>
        {(e.axis ? e.axis + ' ' : '') + number((e.offset ?? 0) + ix)}
      </Label>}
      <Label x={535} y={-55} width={260} size={62} center fill={color}>{number(value)}</Label>
    </g>
    <g {...tag(e,2)}>
      {[0,0.25,0.5,0.75,1].map(t => <path key={t} d={`M0 ${height*t}h665`} fill="none" stroke={ink}
        strokeWidth={2} opacity={0.22} strokeDasharray={t === 0 || t === 1 ? undefined : '5 9'}/>)}
      {min < 0 && max > 0 && <path d={'M0 ' + axis(0) + 'h665'} stroke={ink} strokeWidth={3} opacity={0.55}/>}
    </g>
    <g {...tag(e,5)}>
      <path d={path + ' V' + axis(Math.min(max,Math.max(0,min))) + ' H0Z'} fill={color} opacity={0.1}/>
      <path d={path} fill="none" stroke={color} strokeWidth={s.highlight ? 10 : 7} strokeLinejoin="round" strokeLinecap="round"/>
      <path d={'M' + x(pos) + ' ' + axis(value) + 'V' + height} stroke={color} strokeWidth={3} strokeDasharray="6 6"/>
      <circle cx={x(pos)} cy={axis(value)} r={s.highlight ? 18 : 13} stroke={paper} strokeWidth={6} fill={color}/>
    </g>
  </g>;
}

function Flow({s,y,ink,accent,paper}: Rig) {
  const e = s.entity;
  if (e.type !== 'flow') return null;
  const color = e.color ?? accent;
  const count = e.nodes.length;
  // Reserve space before the first note so its cue never moves the route.
  const readout = s.hasReading || s.hasNote;
  const footer = readout ? 90 : 0;
  const header = e.label ? 80 : 0;
  const height = e.anchor === 'center' ? Math.min(720-footer,(count-1)*206)
    : Math.min(readout ? 400-header-footer : 340, (count-1)*146);
  const step = height / (count-1);
  const r = Math.min(29,step*0.31);
  const pos = s.progress * (count-1);
  // Alternating labels let adjacent nodes share a narrow portrait stage.
  const x = (i: number) => i % 2 ? -58 : 58;
  const path = e.nodes.map((_,i) => (i ? 'L' : 'M') + x(i) + ' ' + i*step).join(' ');
  const ix = Math.floor(pos);
  const head = x(ix) + (pos - ix) * (x(ix+1) - x(ix));
  return <g {...tag(e,4)} transform={`translate(518 ${y}) scale(${clamp(s.zoom,1.04)}) translate(0 ${(header-footer-height)/2})`}>
    {e.label && <Label x={0} y={-65} size={45} center width={680}>{e.label}</Label>}
    {s.hasReading && <Label x={s.hasNote ? -168 : 0} y={height+102} size={56} center width={s.hasNote ? 330 : 680} fill={color}>
      {number(s.reading) + (e.unit ? ' ' + e.unit : '')}
    </Label>}
    {s.note && <Label x={s.hasReading ? 176 : 0} y={height+102} size={42} center width={s.hasReading ? 330 : 680}>{s.note}</Label>}
    <g strokeWidth={6} fill="none" strokeLinejoin="round">
      <path d={path} stroke={ink} opacity={0.22}/>
      <path d={path} pathLength="1" strokeDasharray={`${s.progress} 1`} stroke={color}/>
    </g>
    {e.nodes.map((node,i) => {
      const reached = i <= pos;
      return <g key={i} transform={`translate(${x(i)} ${i*step})`}>
        <circle r={r} fill={paper} stroke={reached ? color : ink} strokeWidth={5} strokeOpacity={reached ? 1 : 0.45}/>
        {reached && <circle r={r*0.5} fill={color}/>}
        <g opacity={reached ? 1 : 0.58}>
          <Label x={i%2 ? -166 : 166} y={13} center size={42} width={257}
            fill={i === ix ? color : ink}>{node}</Label>
        </g>
      </g>;
    })}
    <circle cx={head} cy={pos*step} r={s.highlight ? 17 : 12} fill={color} stroke={paper} strokeWidth={4}/>
  </g>;
}

export function DiagramStage({diagram, frame}: {diagram: Diagram; frame: number}) {
  const ref = useRef<SVGSVGElement>(null);
  const beat = diagram.beats.find(b => b.startFrame <= frame && frame < b.endFrame)!;
  useLayoutEffect(() => {
    reportDiagramBounds(ref.current!,frame,beat.id);
  }, [diagram,frame,beat.id]);
  const states = evaluateDiagram(diagram,frame).filter(s => s.visible);
  // The standard upper and lower slots reserve the full stage for two rigs.
  // Leave room for a central sheet when all three rows share the frame.
  const stacked = states.some(s => s.entity.type === 'fold' && s.entity.anchor === 'center') &&
    states.some(s => 'anchor' in s.entity && s.entity.anchor !== 'center');
  const paper = diagram.background ?? '#101A26';
  const [r,g,b] = [1,3,5].map(i => parseInt(paper.slice(i,i+2),16));
  const dark = 0.2126*r + 0.7152*g + 0.0722*b < 145;
  const ink = dark ? '#F5F2E9' : '#162534';
  const accent = diagram.accent ?? (dark ? '#68D8FF' : '#0065A4');
  return <svg ref={ref} viewBox="0 0 1080 1920" width={1080} height={1920} fill={ink}
    fontFamily={diagramFont.family} fontWeight={diagramFont.weight} style={{fontVariantNumeric:'tabular-nums'}}>
    <rect width={1080} height={1920} fill={paper}/>
    {states.map(s => {
      const e = s.entity;
      const parent = e.type === 'angle' ? diagram.entities.find(p => p.id === e.source)! : e;
      const anchor = 'anchor' in parent ? parent.anchor : 'center';
      const y = stacked ? {upper:365, center:710, lower:1055}[anchor] : atY[anchor];
      const compactZoom = e.type === 'fold' || (e.type === 'flow' && e.nodes.length === 2 && !e.label)
        ? 0.9 : e.type === 'plot' ? 0.76 : 0.65;
      const props = {s: stacked ? {...s, zoom: Math.min(1, s.zoom) * compactZoom} : s,y,ink,accent,paper};
      if (e.type === 'fold') return <Fold key={e.id} {...props}/>;
      if (e.type === 'plot') return <Plot key={e.id} {...props}/>;
      if (e.type === 'flow') return <Flow key={e.id} {...props}/>;
      if (e.type === 'angle') return <Angle key={e.id} {...props}/>;
      const detail = states.some(other => other.entity.type === 'angle' && other.entity.source === e.id);
      return <Wheel key={e.id} {...props} detail={detail}/>;
    })}
  </svg>;
}

export const DiagramScene: React.FC<{s: Scene}> = ({s}) =>
  <DiagramStage diagram={s.diagram} frame={useCurrentFrame()}/>;
