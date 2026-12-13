import { test } from "node:test";
import assert from "node:assert/strict";
import { agentThreads, peerNavigation, matchingPeers, activityLine } from "../src/routines/agentNavigation";
const mira = { id:"a", name:"Mira", role_summary:"Music", chats:[{id:"one",name:"Rough mix"},{id:"two",name:"Library cleanup"}] } as any;
const legacy = { id:"d", name:"Director", standing_chat_id:"old", chats:[{id:"new",name:"Other"}] } as any;

test("Director is separately selectable and never duplicated among regular agents", () => {
  const art = { id:"art", name:"Art Director" } as any;
  const peers = [legacy,mira,art];
  assert.deepEqual(peerNavigation(peers,"d"), { director:legacy, agents:[mira,art], selected:legacy });
  assert.equal(peerNavigation(peers,"art").selected,art);
  const only = {...legacy,name:"  DIRECTOR "};
  assert.deepEqual(peerNavigation([only],null), { director:only, agents:[], selected:only });
  assert.equal(peerNavigation(peers,null).selected,mira);
  assert.equal(peerNavigation(peers,"removed").selected,mira);
  assert.equal(peerNavigation([],null).selected,null);
  assert.deepEqual(matchingPeers(peerNavigation(peers,null).agents,"","Other"),[]);
  assert.equal(peers.length,3);
});
test("agent threads include older standing and id-only records once and route to the right host", () => {
  const threads = agentThreads({...legacy,chat_ids:["new","spare","old"]},"host");
  assert.deepEqual(threads.map(c=>c.chatId), ["host~new","host~spare","host~old"]);
  assert.equal(threads[2].standing,true);
});
test("search opens the actual owning agent for an inactive thread", () => {
  const [match] = matchingPeers([legacy,mira],"", " LIBRARY ");
  assert.equal(match.agent,mira);
  assert.equal(match.thread?.chatId,"two");
  assert.equal(matchingPeers([mira],"","music")[0].agent,mira);
});
test("activity describes concurrent work, including blocked jobs and paused agents", () => {
  const tasks = ["running","verifying","queued","done","blocked"].map(state=>({state,agent_id:"a"})) as any;
  assert.equal(activityLine(mira,tasks),"2 running · 1 queued · 1 blocked");
  assert.equal(activityLine({...mira,paused:true},tasks),"Paused");
  assert.equal(activityLine(mira,[]),"Music");
});
