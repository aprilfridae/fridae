import type { Chat } from "../store";
import { inOrder, type Job, type Manager, type Ask } from "./model";

type Row = ReturnType<typeof inOrder>[number];
type Info = {words:string;target:string;attention:boolean;url?:string;label?:string};

export function explain({job:j,now}:Row,jobs:readonly Job[],ask?:Ask):Info {
  const info=(words:string,attention=false,target=j.chat):Info=>({words,attention,target});
  const proof=j.verification;
  const ci=(p:Job, words:string, attention=false):Info=>{
    const v=p.verification;
    return {...info(words,attention,p.chat),...(v?.url?.startsWith("https://")?{url:v.url,label:"PR #"+v.number}:{})};
  };
  if(now.state==="needs") {
    if(ask?.kind==="secret")return info("Open the private card to continue",true);
    return info(ask ? "Answer the open card to continue" : now.words,true);
  }
  if(j.far?.asleep && (now.state==="waiting"||now.state==="working"))
    return info(`Resumes when ${j.far.name} reconnects`,true);
  if(now.state==="waiting") {
    const blockers=j.after.map(id=>jobs.find(p=>p.id===id));
    const p=blockers.find(p=>p && (p.state!=="done" || p.checked===false || (p.verification && p.verification.state!=="passed")));
    if(!p)return blockers.includes(undefined)?info("Missing prerequisite. Ask the Bot to check the plan.",true):info("Starts when a worker is free");
    if(p.state==="failed"||p.state==="stopped")return ci(p,`${p.title} ${p.state}. Review it before retrying.`,true);
    if(p.state==="needs")return info(`Starts after you answer ${p.title} and it finishes`,true,p.chat);
    if(p.verification?.state==="ci")return ci(p,`“${p.title}” needs green CI on #${p.verification.number} and Bot review`);
    if(p.verification?.state==="testing")return info(`Starts after ${p.title} passes tests and review`,false,p.chat);
    if(p.far?.asleep)return info(`${p.title} resumes when ${p.far.name} reconnects`,true,p.chat);
    if(p.state==="done")return info(`Waiting for the Bot to review ${p.title}`,false,p.chat);
    return info(now.words,false,p.chat);
  }
  if(now.state==="failed")return ci(j,`${now.words} · Review the failure before retrying`,true);
  if(now.state==="working") {
    if(proof?.state==="testing")return info("Running tests before Bot review");
    if(proof?.state==="ci")return ci(j,`Waiting for green CI on #${proof.number}, then Bot review`);
    if(proof?.state==="repairing")return ci(j,proof.result||"Original worker repairing CI");
  }
  if(now.state==="done" && j.checked===false)return info("Waiting for Bot review");
  return info(now.words);
}

export function attentionRows(all: Manager[],chats:readonly Chat[]) {
  return all.filter(m=>m.on).flatMap(m=>inOrder(m.jobs,chats,m.asks).map(row=>({
    ...row, owner:m,info:explain(row,m.jobs,m.asks.find(a=>a.job===row.job.id))
  })).filter(r=>r.info.attention));
}
