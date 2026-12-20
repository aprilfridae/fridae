import test from "node:test";
import assert from "node:assert/strict";
import { draftFrom, indexDeliveries, projectDrafts, pairedCard } from "../src/promos/drafts";
import { shelf } from "../src/promos/library";
import { lib, promoSrc, upsert, hideLocal, loadPromos } from "../src/promos/lib";
import { store } from "../src/store";

const local = { path: "/projects/film", projectId:"p1", name:"Film", shorts:true, shorts_set:true };
const machine="abc123";
const remote = {...local, path:machine+"~"+local.path, machine};
const file = "attachment:Review/Snow%20Day.mp4";
const url = "/att/"+"1".repeat(32)+".mp4", next=url.replace(/1/g,"2");
const card = () => draftFrom(local,"c1",file,url)!;

test("only assistant video deliveries inside opted-in Shorts projects qualify", () => {
  const c=card();
  assert.equal(c.title,"Snow Day");
  assert.equal(draftFrom(local,"c1","attachment:./Review/./Snow%20Day.mp4",url)?.id,c.id);
  assert.equal(promoSrc(c,"video"),url);
  for (const p of [{...local,shorts:false},{...local,shorts_set:false},{...local,plugin_access:{shorts:false}}])
    assert.ok(!draftFrom(p,"c1",file,url));
  for (const key of ["attachment:../../x.mp4","attachment:%2e%2e/x.mp4","attachment:photo.jpg","a.mp4","attachment:/tmp/test.mp4"])
    assert.ok(!draftFrom(local,"c1",key,url),key);
  for (const u of ["https://invalid.example/movie.mp4","/att/../x.mp4","/att/file.exe","/m/foreign"+url,"/att/x.mp4?x=y"])
    assert.ok(!draftFrom(local,"c1",file,u),u);
});
test("paired computers keep separate identities and media links",()=>{
  const there=draftFrom(remote,machine+"~c1",file,"/m/"+machine+url)!;
  assert.notEqual(there.id,card().id);
  assert.equal(promoSrc(there,"video"),"/m/"+machine+url);
  assert.ok(!draftFrom(remote,machine+"~c1",file,url));
  assert.ok(!draftFrom(remote,machine+"~c1",file,"/m/elsewhere"+url));
  const other=pairedCard(machine,{id:"render-1",agent:"c1",title:"Clip"})!;
  assert.equal(other.agent,"abc123~c1");
  assert.match(promoSrc(other,"cover"),/^\/m\/abc123\/media\/promo\/render-1\/cover\?/);
  assert.ok(!pairedCard(machine,{id:".."}));
  assert.ok(!pairedCard(machine,{id:"bad",video:7} as any));
});
test("replaying chat history does not duplicate, downgrade or revive a removed draft",async()=>{
  const memory=new Map<string,string>();
  Object.assign(localStorage,{getItem:(k:string)=>memory.get(k)??null,setItem:(k:string,v:string)=>memory.set(k,v),removeItem:(k:string)=>memory.delete(k)});
  store.set({projects:[local]});
  const send=(src:string,older=false)=>indexDeliveries(local,"c1",{[file]:src},older);
  send(url);send(url);send(next);send(url,true);
  const id=card().id;
  assert.equal(projectDrafts.get().size,1);
  const c=projectDrafts.get().get(id)!;
  assert.equal(promoSrc(c,"video"),next);
  const old=globalThis.fetch;
  try {
    globalThis.fetch=async()=>new Response(JSON.stringify({cards:[]}));
    await loadPromos();
    assert.equal(hideLocal(c,true),true);
    send(next);await loadPromos();
    assert.equal(lib.get().get(id),c);
    assert.equal(hideLocal(c,false),true);
    const native={id:'render1',agent:'c1',video:local.path+'/Review/Snow Day.mp4'};
    globalThis.fetch=async()=>new Response(JSON.stringify({cards:[native]}));
    await loadPromos();
    assert.deepEqual([...lib.get().keys()],["render1"]);
  }finally{globalThis.fetch=old}
});
test("drafts are searchable and kept out of the ready, scheduled and posted sections",()=>{
  const c=card(), native={id:"ready"}, remoteCard=pairedCard(machine,{id:"ready"})!;
  const cards=new Map([c,native,remoteCard].map(x=>[x.id,x]));
  const s=shelf(cards,[],"","");
  assert.deepEqual(s.drafts.map(e=>e.card.id),[c.id]);
  assert.deepEqual(s.ready.map(e=>e.card.id),["ready"]);
  assert.equal(s.paired.length,1);
  assert.equal(shelf(cards,[],"","snow").all.length,1);
  assert.equal(shelf(cards,[],"account","").drafts.length,0);
});

import { backfill, rememberEarlier } from "../src/promos/drafts";
test("older paired chat pages backfill newest attachment per path without fetching raw footage",async()=>{
  const calls:string[]=[];
  const old=globalThis.fetch;
  const msg=(f:string,u:string)=>({kind:"text",pics:{[f]:u}});
  try {
    store.set({projects:[remote],machines:[{id:machine,name:"Test",online:true} as any]});
    globalThis.fetch=async path=>{
      calls.push(String(path));
      return new Response(JSON.stringify({ok:true,events:calls.length===1?
        [{kind:"history_before",before:40,users:1},msg(file,url),msg(file,next),{kind:"user",pics:{"attachment:input.mp4":url}}]
        :[msg(file,url)]}));
    };
    rememberEarlier(remote,machine+"~c1",{before:260,users:3});
    await backfill();
    await backfill();
    assert.equal(calls.length,2);
    assert.ok(calls.every(x=>x.startsWith("/m/abc123/api/chat-page?chat=c1&before=")));
    const drafts=[...projectDrafts.get().values()].filter(c=>c.delivery?.machine===machine);
    assert.equal(drafts.length,1);assert.equal(drafts[0].delivery?.url,"/m/abc123"+next);
  }finally{globalThis.fetch=old}
});

import { syncDrafts } from "../src/promos/lib";
test("drafts disappear offline, recover on reconnection and stay replaced after a native deletion",()=>{
  const online=store.get().machines;
  const projects=[remote];
  store.set({projects,machines:[]});
  const id=draftFrom(remote,"abc123~c1",file,"/m/abc123"+url)!.id;
  syncDrafts();
  assert.ok(!lib.get().has(id));
  store.set({machines:online});syncDrafts();
  assert.ok(lib.get().has(id));
  const native=pairedCard(machine,{id:"original",agent:"c1",video:local.path+"/Review/Snow Day.mp4"})!;
  upsert(native);
  assert.ok(!lib.get().has(id));
  lib.get().delete(native.id);
  syncDrafts();
  assert.ok(!lib.get().has(id));
  indexDeliveries(remote,"abc123~c1",{[file]:"/m/abc123"+url});
  syncDrafts();
  assert.ok(lib.get().has(id));
});
