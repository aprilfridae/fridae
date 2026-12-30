/* The manager's jobs, over its message box: one line that says how it stands, and under it one row for each job. A row
   is a chat, never a chat's steps; pressing it opens that chat. Finished ones fold into one line. */
import { useState } from "preact/hooks";
import { price, explain as explainCost } from "./jobCost";
import { host } from "../host";
import { useStore } from "../store";
import { AiLogo, AI_NAME } from "../ui/AiLogo";
import { Chevron, Check, Dots, stroke } from "../ui/icons";
import { flipRowMenu } from "../sidebar/ProjectMenu";
import { Stars, useTook } from "../chat/Twinkle";
import { AccountMark, BrowserMark, MailMark } from "../ui/BotMark";
import { remember, remembered } from "../saved";
import { Computer } from "../remote/Computer";
import { spell } from "../util";
import { countJobs, countWords, inOrder, managerByChat, managers, type JobState } from "./model";
import { projectName, type Manager } from "./model";
import { attentionRows, explain } from "./supervision";
import { Segmented } from "../ui/Segmented";
import "./manager.css";

const FEW_DONE = 3;
const CLOCK = stroke(14, 16, 1.5, <><circle cx="8" cy="8" r="5.6" /><path d="M8 5v3.2l2 1.3" /></>);
const STOP = stroke(14, 16, 1.5, <><circle cx="8" cy="8" r="5.6" /><path d="M5.6 8h4.8" /></>);
const FAIL = stroke(14, 16, 1.5, <><circle cx="8" cy="8" r="5.6" /><path d="M8 5.2v3.4M8 10.9v.1" /></>);
const mark = (s: JobState) =>
  s === "working" ? <Stars variant="mini" size={16} /> : s === "needs" ? <span class="mg-dot" /> : s === "waiting" ? CLOCK : s === "failed" ? FAIL : s === "stopped" ? STOP : Check;
const SAY: Record<JobState, string> = { working: "Working", needs: "Needs you", waiting: "Waiting", stopped: "Stopped", failed: "Failed", done: "Done" };
const Took = ({ since }: { since: number }) => <span class="mg-time">{useTook(true, since, spell)}</span>;

const OWN = { browser: [BrowserMark, "The Bot does this itself, in its browser"], mail: [MailMark, "The Bot does this itself, in your mail"], account: [AccountMark, "The Bot does this itself, in an account you connected to it"] } as const;

function Row({ r, owner, across }: { r: ReturnType<typeof inOrder>[number]; owner: Manager; across?: boolean }) {
  const { job, chat, now } = r, ai = chat?.ai || "";
  const saved = useStore((s) => (chat ? "" : (s.saved.chats || []).find((c: any) => c.id === job.chat)?.ai || ""));
  const ask = owner.asks.find(a=>a.job===job.id);
  const info = explain(r,owner.jobs,ask);
  const target = (ask && now.state==="needs" ? owner.chat : info.target) || (info.attention ? owner.chat : "");
  const latest = job.decisions?.at(-1);
  const title = across ? projectName(owner.project)+" · "+job.title : job.title;
  const known = !!job.chat && !!(chat || saved);
  return (
    <li onContextMenu={(ev) => { if (known && flipRowMenu("c:" + job.chat, { x: ev.clientX, y: ev.clientY })) ev.preventDefault(); }}>
      <button type="button" class={"mg-job is-" + now.state} disabled={!target} title={`${title}${job.far ? ` on ${job.far.name}` : ""}. ${SAY[now.state]}: ${info.words}`} onClick={() => host.openChatById(target)}>
        <span class="mg-mark" aria-hidden="true">{mark(now.state)}</span>
        <span class="mg-t"><b>{title}</b><small>{info.words}</small>
          {latest && <small>Question {latest.state}{latest.after?.length ? " · Affects "+latest.after.map(id=>owner.jobs.find(j=>j.id===id)?.title||id).join(", ") : ""}</small>}</span>
        {price(job.cost?.total) && <small class="mg-value" title={explainCost(job.cost?.total)}>{price(job.cost?.total)}</small>}
        {job.far && <Computer name={job.far.name} />}
        {now.since > 0 ? <Took since={now.since} /> : null}
        {job.own && <span class="mg-ai" role="img" aria-label={OWN[job.own][1]} title={OWN[job.own][1]}>{OWN[job.own][0]}</span>}
        {!job.own && (ai || saved) && <span class="mg-ai" title={AI_NAME[ai || saved] || ai || saved}><AiLogo ai={ai || saved} size={14} /></span>}
      </button>
      {info.url && <a class="mg-pr" href={info.url} target="_blank" rel="noopener noreferrer">{info.label} ↗</a>}
      {known && <button type="button" class="icon mg-dots p-more" aria-label={"More for " + job.title} title="More" aria-haspopup="menu" onClick={(ev) => flipRowMenu("c:" + job.chat, ev.currentTarget)}>{Dots}</button>}
    </li>
  );
}

export function Jobs({ chat }: { chat: string }) {
  const byKey=managers.use(), m = managerByChat(byKey, chat), chats = useStore("chats");
  const [filter,pick]=useState<"jobs"|"attention">("jobs");
  const urgent = attentionRows(Object.values(byKey),chats);
  const across = filter==="attention";
  const [open, setOpen] = useState(remembered("manager-jobs") !== "shut"), [all, setAll] = useState(false);
  if (!m || (!m.jobs.length && !urgent.length && !m.requests?.some(q=>q.total.turns))) return null;
  const rows = inOrder(m.jobs, chats, m.asks), going = rows.filter((r) => r.now.state !== "done"), done = rows.filter((r) => r.now.state === "done");
  const n = countJobs(m, chats), words = across ? urgent.length+" across projects" : countWords(n) || "All done";
  const shownDone = all || !going.length ? (all ? done : done.slice(0, FEW_DONE)) : [];
  const request = m.requests?.find(q=>q.id === m.request);
  const flip = () => { setOpen(!open); remember("manager-jobs", open ? "shut" : "open"); };
  return (
    <section class={"mg-jobs" + (open ? " open" : "")} aria-label="Jobs">
      <button type="button" class="mg-head" aria-expanded={open} aria-controls="mg-list" onClick={flip}>
        <b>Jobs</b><span class={n.needs ? "mg-sum needs" : "mg-sum"}>{words}</span>
        {request && price(request.total) && <span class="mg-value" title={explainCost(request.total)}>Request · {price(request.total)}</span>}
        <span class="mg-chev" aria-hidden="true">{Chevron}</span>
      </button>
      <div class="mg-fold" id="mg-list" inert={!open}><div>
        {m.requests?.some(q=>q.total.turns) && <details class="mg-costs">
          <summary>API value by request</summary>
          {m.requests.slice().reverse().filter(q=>q.total.turns).map(q=><div key={q.id}>
            <b>{q.routine || m.jobs.find(j=>j.cost?.request===q.id)?.title || "Bot request"} · {new Date(q.at*1000).toLocaleString()}</b>
            <div>{explainCost(q.total)} · {q.starts} {q.starts===1?"attempt":"attempts"}</div>
            {m.jobs.filter(j=>j.cost?.request===q.id).map(j=><div key={j.id}>
              {j.title} · {price(j.cost?.total) || "No usage yet"}
              {j.cost && j.cost.attempts.length>1 && j.cost.attempts.map((a,i)=><div key={i}>Attempt {j.cost!.starts-j.cost!.attempts.length+i+1} · {explainCost(a) || "No usage yet"}</div>)}
            </div>)}
          </div>)}
          <small>Includes the Bot and its workers. Estimates are API equivalents, separate from subscription charges.</small>
        </details>}
        {(urgent.length>0 || across) && <div class="mg-filter">
          <Segmented<"jobs"|"attention"> label="Filter jobs" value={filter} onPick={pick}
            options={[{value:"jobs",label:"All jobs"},{value:"attention",label:"Needs attention · "+urgent.length,title:"Across projects"}]} />
        </div>}
        <ul>
          {across ? urgent.map(r=><Row key={r.owner.key+":"+r.job.id} r={r} owner={r.owner} across/>) :
           [...going,...shownDone].map(r=><Row key={r.job.id} r={r} owner={m}/>)}
        </ul>
        {across && !urgent.length && <p class="mg-clear">Nothing needs attention.</p>}
        {!across && (done.length > shownDone.length || all) ? (
          <button type="button" class="mg-more" aria-expanded={all} onClick={() => setAll(!all)}>{all ? "Hide what is done" : `${done.length} done`}</button>
        ) : null}
      </div></div>
    </section>
  );
}
