import test from "node:test";
import assert from "node:assert/strict";
import { plugins } from "../../official-plugins/registry";
import { group, toggle, action, row, command, definePlugin } from "../../official-plugins/sdk";
import catalog from "../../official-plugins/catalog.json";

test("the marketplace uses the same SDK registry as the host", () => {
  assert.deepEqual(plugins.map(p=>p.id).sort(), Object.keys(catalog.packages).sort());
  for (const plugin of plugins) {
    const {id,...pkg}=plugin.manifest;
    assert.deepEqual(pkg,catalog.packages[id]);
    assert.ok(plugin.settings({ready:true,paused:false}).length);
  }
});
test("SDK verifies toggle ownership and supports row and command controls", () => {
  const plugin=plugins.find(p=>p.id==="shorts")!;
  const broken=definePlugin(plugin.manifest,{...plugin,settings:()=>[group("Test",toggle("studioLogs","Wrong owner"))]});
  assert.throws(()=>broken.settings({ready:true,paused:false}), /studioLogs/);
  assert.equal(group("Example",row("Hello"),action("Test","Run",command("run"))).children.length,2);
});
test("pause control only appears when the host reports a paused schedule", () => {
  const view=(paused:boolean)=>plugins.find(p=>p.id==="shorts")!.settings({ready:true,paused});
  assert.match(JSON.stringify(view(true)),/resume-posting/);
  assert.doesNotMatch(JSON.stringify(view(false)),/resume-posting/);
});
