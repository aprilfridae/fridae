import {test} from 'node:test';
import assert from 'node:assert/strict';
import {evaluateDiagram, validateDiagram, type Diagram} from './diagram.ts';
import {parseDiagramBounds} from './diagramBounds.ts';

function film(hz = 5, initial = 200): Diagram {
  return {
    entities: [
      {id: 'ref', type: 'dial', anchor: 'upper', spokes: 8, marker: true},
      {id: 'copy', type: 'sampledCopy', source: 'ref', anchor: 'lower', hz, marker: false},
      {id: 'arc', type: 'angle', source: 'copy'},
    ],
    beats: [
      {id: 'reverse', startFrame: 0, endFrame: 60, cueFrame: 5, events: [
        {frame: 0, target: 'ref', speedDegPerSec: initial},
        {frame: 20, target: 'arc', progress: 0},
        {frame: 50, target: 'arc', progress: 1},
      ]},
      {id: 'still', startFrame: 60, endFrame: 90, cueFrame: 60, events: [{frame: 60, target: 'ref', speedDegPerSec: 225}]},
      {id: 'forward', startFrame: 90, endFrame: 120, cueFrame: 91, events: [{frame: 90, target: 'ref', speedDegPerSec: 250}]},
    ],
  };
}

const close = (a: number, b: number) => assert.ok(Math.abs(a - b) < 1e-8, String([a, b]));
test('integrate physical rotation through cuts, hold the sampled wheel exactly until each exposure', () => {
  const d = film();
  validateDiagram(d, 120);
  const physical = (f: number) => (200 * Math.min(f, 60) + 225 * Math.max(0, Math.min(f, 90) - 60) + 250 * Math.max(0, f - 90)) / 30;
  for (let f = 119; f >= 0; f--) {
    const [ref, copy, arc] = evaluateDiagram(d, f);
    close(ref.angle, physical(f));
    close(copy.angle, physical(f - f % 6));
    close(arc.advance, f < 66 ? 40 : f < 96 ? 45 : 50);
    close(copy.apparent, f < 66 ? -5 : f < 96 ? 0 : 5);
    if (f >= 60 && f < 96) close(copy.angle % 45, 400 % 45);
  }
});

test('unseen speed and fractional exposure times use the camera clock', () => {
  close(evaluateDiagram(film(5, 210), 13)[1].apparent, -3);
  const d = film(4);
  for (let f = 0; f < 30; f++) {
    close(evaluateDiagram(d, f)[1].angle, f < 8 ? 0 : f < 15 ? 50 : f < 23 ? 100 : 150);
  }
});

test('progress interpolates between absolute keys, discrete changes hold across beats', () => {
  const d = film();
  d.entities.push({type:'flow', anchor:'center', nodes:['A','B'], id:'chain'},
    {type:'plot', anchor:'upper', values:[0,-5,9], id:'chart'});
  d.beats[0].events.push({frame: 51, target:'chain', visible:false}, {frame: 53, target:'chart', highlight:true, zoom:1.1});
  close(evaluateDiagram(d, 35)[2].progress, 0.5);
  const s = evaluateDiagram(d, 95);
  assert.equal(s[3].visible, false);
  assert.equal(s[4].highlight, true);
  close(s[4].zoom, 1.1);
  assert.deepEqual(evaluateDiagram(d, 35).slice(0,3), evaluateDiagram(film(), 35));
});

test('reject unsafe or ambiguous scene data before rendering', () => {
  for (const mutate of [
    (d: any) => d.entities[0].spokes = 0,
    (d: any) => d.entities[0].type = ['dial'],
    (d: any) => delete d.entities[1].source,
    (d: any) => delete d.entities[2].source,
    (d: any) => d.entities[1].marker = true,
    (d: any) => d.entities[1].source = 'copy',
    (d: any) => d.entities[1].hz = NaN,
    (d: any) => d.entities[2].id = 'ref',
    (d: any) => d.entities[2].label = '<svg/>',
    (d: any) => d.entities[2].color = 'url(http://invalid)',
    (d: any) => d.beats[1].cueFrame = 90,
    (d: any) => d.beats[0].events[1].progress = 2,
    (d: any) => d.beats[1].events[0].frame = 61,
    (d: any) => d.beats[1].events[0].target = 'missing',
    (d: any) => d.beats[1].events[0].path = 'M0 0',
    (d: any) => d.beats[0].events.push(...Array(260).fill({target:'ref', frame:0, visible:true})),
  ]) {
    const d = film();
    mutate(d);
    assert.throws(() => validateDiagram(d, 120));
  }
});

test('only parse measurement messages, keep absolute times and source identifiers', () => {
  assert.equal(parseDiagramBounds('debug'), null);
  const rows = [{kind:'diagram', id:'copy', source:'ref', beatId:'reverse', from:0, to:1/30, x:140, y:760, w:470, h:470}];
  assert.deepEqual(parseDiagramBounds('FRIDAE_DIAGRAM '+JSON.stringify(rows)), rows);
});

test('implicit angle animation follows its visibility cue, then holds the residual', () => {
  const d = film();
  d.beats[0].events.splice(1,2,{target:'arc',frame:0,visible:false});
  d.beats[1].cueFrame = 70;
  d.beats[1].events.push({target:'arc', frame:60, visible:true});
  close(evaluateDiagram(d,60)[2].progress, 0);
  close(evaluateDiagram(d,70)[2].progress, 0.65);
  close(evaluateDiagram(d,89)[2].progress, 1);
  close(evaluateDiagram(d,92)[2].progress, 1);
});

test('fold progression and synchronized time readouts survive arbitrary seeking', () => {
  const d: Diagram = {entities:[
    {id:'sheet',type:'fold',folds:3,anchor:'center'},
    {id:'route',type:'flow',anchor:'upper',nodes:['A','B'],unit:'min'},
    {id:'chart',type:'plot',anchor:'lower',values:[2,4],axis:'Fold',offset:10},
  ], beats:[{id:'a',startFrame:0,endFrame:120,cueFrame:60,events:[
    {frame:0,target:'route',reading:0,note:'Waiting'},
    {frame:60,target:'route',reading:10,note:'Moving'},
    {frame:90,target:'sheet',progress:1},
  ]}]};
  validateDiagram(d,120);
  close(evaluateDiagram(d,30)[0].progress,1/3);
  close(evaluateDiagram(d,30)[1].reading,5);
  assert.equal(evaluateDiagram(d,60)[1].note,'Moving');
  assert.equal(evaluateDiagram(d,12)[1].note,'Waiting');
  Object.assign(d.entities[0], {folds:25});
  assert.throws(() => validateDiagram(d,120));
});
