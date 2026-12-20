/// <reference lib="dom.iterable" />
// Pass onBrowserLog: ({text}) => { const rows = plan.parseDiagramBounds(text);
// if (rows) ... } to renderMedia/renderStill. Deduplicate by (from,id) when
// rendering a cover twice. A row covers exactly one displayed frame.
const prefix = 'FRIDAE_DIAGRAM ';
export type DiagramBox = {
  kind: 'diagram' | 'label'; id: string; source?: string; beatId: string; from: number; to: number;
  x: number; y: number; w: number; h: number;
};
export function parseDiagramBounds(text: string): DiagramBox[] | null {
  return text.startsWith(prefix) ? JSON.parse(text.slice(prefix.length)) : null;
}

// Measure after useFonts has resolved. getBBox includes glyph bearings, paths
// and child transforms but omits the measuring group's own transform and stroke.
// Remove the outer viewport transform as previews use a different device scale.
export function measureDiagram(svg: SVGSVGElement, frame: number, beatId: string): DiagramBox[] {
  const root = svg.getScreenCTM()!.inverse();
  const boxes = new Map<string, DiagramBox>();
  for (const el of svg.querySelectorAll<SVGGraphicsElement>('[data-entity]')) {
    const {entity: id, source, pad} = el.dataset;
    if (!id) continue;
    const b = el.getBBox();
    const m = root.multiply(el.getScreenCTM()!);
    const p = Number(pad ?? 0);
    const points = [b.x - p, b.x + b.width + p].flatMap(x =>
      [b.y - p, b.y + b.height + p].map(y => new DOMPoint(x,y).matrixTransform(m)));
    const prev = boxes.get(id);
    const x = Math.min(prev?.x ?? Infinity, ...points.map(v => v.x));
    const y = Math.min(prev?.y ?? Infinity, ...points.map(v => v.y));
    const right = Math.max(prev ? prev.x + prev.w : -Infinity, ...points.map(v => v.x));
    const bottom = Math.max(prev ? prev.y + prev.h : -Infinity, ...points.map(v => v.y));
    boxes.set(id, {kind: 'diagram', id, source: source ?? prev?.source, beatId,
      from: frame / 30, to: (frame + 1) / 30, x, y, w: right - x, h: bottom - y});
  }
  // SVG text boxes include the entire font line, even where no glyph is
  // painted. Measure ink separately for label-to-label collision tests.
  const context = document.createElement('canvas').getContext('2d')!;
  const counts = new Map<string,number>();
  for (const text of svg.querySelectorAll('text')) {
    const parent = text.closest<SVGGraphicsElement>('[data-entity]')?.dataset.entity;
    if (!parent || !text.textContent) continue;
    const style = getComputedStyle(text);
    context.font = style.fontWeight + ' ' + style.fontSize + ' ' + style.fontFamily;
    const metrics = context.measureText(text.textContent);
    const origin = style.textAnchor === 'middle' ? -text.getComputedTextLength() / 2 : 0;
    const m = root.multiply(text.getScreenCTM()!);
    // Text always has a positive, axis-aligned scale and translation.
    const left = new DOMPoint(origin - metrics.actualBoundingBoxLeft, -metrics.actualBoundingBoxAscent).matrixTransform(m);
    const right = new DOMPoint(origin + metrics.actualBoundingBoxRight, metrics.actualBoundingBoxDescent).matrixTransform(m);
    const index = counts.get(parent) ?? 0;
    counts.set(parent, index + 1);
    const id = parent + ':label:' + index;
    boxes.set(id, {kind:'label', id, source:parent, beatId, from:frame/30, to:(frame+1)/30,
      x:left.x, y:left.y, w:right.x - left.x, h:right.y - left.y});
  }
  return Array.from(boxes.values());
}
export function reportDiagramBounds(svg: SVGSVGElement, frame: number, beatId: string) {
  console.log(prefix + JSON.stringify(measureDiagram(svg, frame, beatId)));
}
