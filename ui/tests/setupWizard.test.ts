import { test } from "node:test";
import assert from "node:assert/strict";
import { providerAction, firstDefault, setupChoices } from "../src/providerSetup.ts";
import { searchSettings } from "../src/settings/search.ts";

test("the wizard and Settings use each machine's real install and sign-in capabilities", () => {
  const a:any = { offered: ["claude", "chatgpt"], install: {can:["cursor", "chatgpt"]}, installed:{} };
  assert.deepEqual(setupChoices(a, []).map(x => x[0]), ["claude","chatgpt","cursor"]);
  assert.equal(providerAction(a,"chatgpt"), "install");
  assert.equal(providerAction(a,"claude"), "manual");
  a.install.waiting=["chatgpt"];
  assert.equal(providerAction(a,"chatgpt"), "queued");
  a.install.now="chatgpt";
  assert.equal(providerAction(a,"chatgpt"), "installing");
  a.install={done:{chatgpt:{ok:false}},can:["chatgpt"]};
  assert.equal(providerAction(a,"chatgpt"), "retry");
  a.installed.chatgpt=true;
  a.sign_in={chatgpt:{offered:true,state:"unknown",checked:false}};
  assert.equal(providerAction(a,"chatgpt"), "checking");
  a.sign_in.chatgpt.checked=true;
  assert.equal(providerAction(a,"chatgpt"), "login");
  a.sign_in.chatgpt.login={state:"waiting"};
  assert.equal(providerAction(a,"chatgpt"), "resume");
  a.sign_in.chatgpt.state="in";
  assert.equal(providerAction(a,"chatgpt"), "resume");
  a.sign_in.chatgpt.login.state="done";
  assert.equal(providerAction(a,"chatgpt"), "connected");
  a.sign_in.chatgpt.verify=true;
  assert.equal(providerAction(a,"chatgpt"), "verify");
});
test("first run picks only a confirmed local chat provider, preserving a usable default", () => {
  assert.equal(firstDefault(["chatgpt"], "claude", ""), "chatgpt");
  assert.equal(firstDefault(["chatgpt","gemini"], "gemini", ""), "gemini");
  assert.equal(firstDefault(["chatgpt","gemini"], "gemini", "chatgpt"), "chatgpt");
  assert.equal(firstDefault([], "claude", "chatgpt"), "");
});
test("settings search finds named rows inside folded sections without loading them", () => {
  for(const [q,page] of [["CODEX","ais"],["new chat","general"],["LAN sync","about"],["Roblox studio","roblox"],["history","memory"],["font size","appearance"],["skills","skills"]]) {
    assert.equal(searchSettings(q)[0]?.page,page,q);
  }
  assert.ok(searchSettings("  api   keys ").some(x => x.target === "set-env-keys"));
  assert.ok(searchSettings("blender").some(x=>x.target==="set-studio"));
  assert.equal(searchSettings(" ").length,0);
  assert.equal(searchSettings("zzz-no-matches").length,0);
});

test("settings search opens the specific control named by the user", () => {
  for (const [query, target] of [
    ["dark mode", "set-palette"], ["light mode", "set-palette"], ["appearance", "set-palette"],
    ["color theme", "set-palette"], ["update channel", "set-update-channel"],
    ["files and notes", "set-files"], ["check notes", "set-sk-notes"],
    ["memory changes", "set-history"], ["computers & tools", "set-computers"],
    ["Chat history", "set-saved"], ["Quick guide", "set-guide"],
  ]) assert.equal(searchSettings(query)[0]?.target, target, query);
  assert.ok(!searchSettings("always-on agents", true, true).length);
  assert.ok(!searchSettings("notification", true).length);
  assert.ok(!searchSettings("browser session", false).length);
});

test("AIs search excludes Studio mode roles and keeps image and API controls", () => {
  for (const query of ["lead AI", "expert models"]) assert.deepEqual(searchSettings(query), []);
  assert.equal(searchSettings("image generation")[0]?.target, "set-ai-images");
  assert.equal(searchSettings("API keys")[0]?.target, "set-env-keys");
});

test("settings search opens the marketplace, individual plugin pages and workspace method", () => {
  for (const [query, page, target] of [
    ["official plugins", "plugins", "plugin-catalog"],
    ["Fridae Vault", "vault", "set-fridae-vault"],
    ["playtest", "roblox", "set-studio"],
    ["Shorts panel", "shorts", "set-panels"],
    ["jj", "workspaces", "workspace-choice"],
    ["git worktree", "workspaces", "workspace-choice"],
  ]) {
    const row = searchSettings(query)[0];
    assert.equal(row?.page,page,query);
    assert.equal(row?.target,target,query);
  }
});
