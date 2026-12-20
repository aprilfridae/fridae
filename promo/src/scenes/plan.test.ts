import {test} from 'node:test';
import assert from 'node:assert/strict';
import {fileURLToPath} from 'node:url';
import {build} from 'esbuild';

// Match scripts/render.mjs: the plan also imports JSON styles and font metrics.
const result = await build({entryPoints:[fileURLToPath(new URL('../plan.ts', import.meta.url))],
  bundle:true, platform:'node', format:'esm', write:false});
const {buildPlan, parseDiagramBounds} = await import('data:text/javascript;base64,' + Buffer.from(result.outputFiles[0].contents).toString('base64'));
const scene = {type:'diagram', duration:45, diagram:{
  entities:[{id:'chart', type:'plot', values:[-1,1], anchor:'center'}],
  beats:[{id:'rise', startFrame:0, endFrame:1350, cueFrame:10, events:[{target:'chart',frame:0,progress:0}]}],
}};
const recipe = {version:2, fps:30, style:'showcase', scenes:[scene], captions:{source:'words',style:'punch'}};
const plan = (r: object) => buildPlan(r, {}, () => assert.fail('unexpected media request'),
  'This is a useful test of caption safety'.split(' ').map((text,i) => ({text,start:i/3,end:(i+1)/3})));

test('a 45 s diagram needs no footage and reserves room for captions', () => {
  const {props,layout,duration} = plan(recipe);
  assert.equal(props.frames, 1350);
  assert.equal(duration,45);
  assert.equal(props.scenes[0].kind,'diagram');
  assert.deepEqual(props.scenes[0].diagram,scene.diagram);
  assert.ok(layout.length);
  for (const row of layout) assert.ok(row.y >= 1240 && row.y + row.h <= 1498);
  assert.equal(parseDiagramBounds('other'), null);
});
test('legacy title timing and placement stay independent', () => {
  const {props,layout} = plan({...recipe, version:1, scenes:[{title:'Hello', duration:3}]});
  assert.equal(props.frames,90);
  assert.equal(props.scenes[0].kind,'title');
  assert.ok(layout.find((b: any) => b.kind === 'caption').y < 1240);
});
test('invalid versions, frame rates and durations fail early', () => {
  for (const override of [{version:1},{version:3},{scenes:[{title:'oops',duration:1}]},{fps:60},{size:[360,640]},{end_card:{}},{scenes:[{...scene,script:'bad'}]},{scenes:[{...scene,duration:45.001}]}])
    assert.throws(() => plan({...recipe,...override}), /diagram|version|duration|fps/i);
});

test('legacy footage retains media trim, speed and audio levels', () => {
  const {props} = buildPlan({version:1, fps:60, style:'showcase',
    scenes:[{clip:'footage', in:2, out:7, speed:2}], audio:{clip_volume:0.4}},
    {footage:{url:'local',width:720,height:480,duration:7,hasVideo:true,hasAudio:true}}, (p:string) => p, null);
  const clip = props.scenes[0];
  assert.equal(clip.kind,'clip');
  assert.equal(clip.trimBefore,120);
  assert.equal(clip.frames,150);
  assert.equal(clip.volume,0.4);
});
