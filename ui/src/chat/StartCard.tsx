import { api } from "../api";
import { H } from "./host";
import { effortOf, kickoffChat, modelOf } from "./compose";
import { draftTargetFor } from "../remote/remote";
import { nameOf } from "../remote/route";

export function StartCard({ p }: { p: any }) {
  const st = p.start, pr = p.project;
  if (!st || !pr || st.step === "folder" || st.step === "new") return null;
  const dt = p.draft ? draftTargetFor(p.key) : null;
  const getPane = async () => {
    const id = p.draft ? await H.ensureChat(p.key) : p.id;
    return id ? H.agents.get(id) : null;
  };
  const runBusy = async (fn: (q: any) => Promise<void>) => {
    if (st.busy) return;
    st.busy = true; st.paint();
    try { const q = await getPane(); if (q) await fn(q); } catch {} finally { st.busy = false; st.paint(); }
  };

  let body;
  if (st.step === "kind") {
    body = <>
      <h4>Is this a new game, or one you are already working on?</h4><p>{(pr?.name || "") + (pr?.git ? " · git repository" : "")}</p>
      {dt && <p class="sub">{`Its files will be copied from ${nameOf(dt.from)} to ${nameOf(dt.to)} when you start.`}</p>}
      <div class="act"><button class="pill main" onClick={() => void runBusy(async (q) => kickoffChat(q, "new"))}>New game</button><button class="pill" onClick={() => void runBusy(async (q) => kickoffChat(q, "existing"))}>Already working on it</button></div>
      <p class="sub">New game: I ask about the idea before building. Already working on it: I read the place and the folder first.</p>
    </>;
  } else {
    body = <>
      <h4>{pr?.name || "Project"}</h4><p>{pr?.bible ? "PROJECT.md is read first. Say what you want to work on." : "Say what you want to work on."}</p>
      {dt && <p class="sub">{`Its files will be copied from ${nameOf(dt.from)} to ${nameOf(dt.to)} when you start.`}</p>}
      <div class="act">
        {!H.plainProj(pr)
          ? <button class="pill" onClick={() => void runBusy(async (q) => kickoffChat(q, "existing"))}>Read through the game again</button>
          : <button class="pill" onClick={() => void runBusy(async (q) => { await api("/api/send", { agent: q.id, text: "Read through this project and get up to speed: what it is, how it is built and run, and its tests.", model: modelOf(q) || null, effort: effortOf(q), selftest: false, gemini: false, attachments: [] }); })}>Read through the project</button>}
      </div>
    </>;
  }
  return <div class="ask start">{body}{st.msg && <p class="sub warn">{st.msg}</p>}</div>;
}
