import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { sendOpts } from "../chat/compose";
import { H } from "../chat/host";
import { cacheUrl, fetchDiff } from "./state";
import { classify, reviewFor, sendReview, type Note } from "./reviewNotes";

function location(n: Note) {
  return <span class="cr-where" title={n.path + " · " + n.after}>{n.path.split("/").pop()}{n.range && " · " + n.range}</span>;
}

function Sent({ chat, note, latest, busy, change }: {
  chat:string; note:Note; latest:string; busy?:boolean; change(next?:Note):void;
}) {
  const [status, set] = useState("Sent");
  useEffect(() => {
    if (note.addressed) return;
    if (latest === note.after) { set("Sent"); return; }
    let live = true;
    set("Checking edits…");
    fetchDiff(cacheUrl(chat, note.after, latest)).then(
      files => { if (live) set(classify(note, files)); },
      () => { if (live) set("Check location"); }
    );
    return () => { live = false; };
  }, [chat, latest, note]);
  return <div class="cr-line">
    {location(note)}<span class="cr-text">{note.text}</span>
    <small>{note.addressed ? "Addressed" : status}</small>
    <button class="linkish" disabled={busy} onClick={() => change({...note, addressed:!note.addressed})}>
      {note.addressed ? "Reopen" : "Mark addressed"}
    </button>
    {note.addressed && <button class="linkish" disabled={busy} onClick={() => change()}>Dismiss</button>}
  </div>;
}

export function Review({chat, latest}: {chat:string; latest:string}) {
  const book = reviewFor(chat), state = book.use();
  const { drafts, editing, busy, error, sent } = state;
  const editor = useRef<HTMLTextAreaElement>(null);
  useLayoutEffect(() => {
    if (editing) {
      editor.current?.focus({preventScroll:true});
      editor.current?.scrollIntoView({block:"nearest"});
    }
  }, [editing?.index]);
  if (!drafts.length && !editing && !sent?.length) return null;
  function save() {
    if (!editing || !editing.note.text.trim()) return;
    const next = drafts.slice();
    next[editing.index < 0 ? next.length : editing.index] = { ...editing.note, text:editing.note.text.trim() };
    book.set({drafts:next, sent});
  }
  function send() {
    const p = H.agents?.get(chat);
    if (!p || p.id !== chat) {
      book.set({...state, error:"Reopen the original chat to send this review."});
      return;
    }
    void sendReview(chat, sendOpts(p), body => api("/api/send", body));
  }
  return <section class="cr" aria-label="Review comments">
    {editing && <div class="cr-edit">
      <label>{editing.note.path}{editing.note.range && " · " + editing.note.range}
        <textarea ref={editor} value={editing.note.text} rows={2} maxLength={4000} placeholder="What should change?"
          onInput={e => book.set({...state, editing:{ ...editing, note:{ ...editing.note, text:e.currentTarget.value } }})}
          onKeyDown={e => {
            if (e.key === "Escape") { e.stopPropagation(); book.set({...state, editing:undefined}); }
            if ((e.metaKey || e.ctrlKey) && e.key === "Enter") { e.preventDefault(); save(); }
          }} />
      </label>
      <div class="cr-end"><button class="linkish" onClick={() => book.set({...state, editing:undefined})}>Cancel</button>
        <button class="pd-btn sm primary" disabled={!editing.note.text.trim()} onClick={save}>{editing.index < 0 ? "Save comment" : "Save changes"}</button>
      </div>
    </div>}
    {!!drafts.length && <>
      <div class="cr-line"><b class="cr-text">Review · {drafts.length} {drafts.length === 1 ? "comment" : "comments"}</b>
        <small>To the original worker</small>
        <button class="pd-btn sm primary" onClick={send} disabled={busy || !!editing}>{busy ? "Sending…" : state.receipt ? "Retry review" : "Send review"}</button>
      </div>
      {error && <span role="alert">{error}</span>}
      {drafts.map((n,i) => <div class="cr-line" key={i}>
        {location(n)}<span class="cr-text">{n.text}</span>
        {n.after !== latest && <small>Earlier snapshot</small>}
        <button class="linkish" disabled={busy || !!editing} onClick={() => book.set({...state, editing:{ index:i, note:n }})}>Edit</button>
        <button class="linkish" disabled={busy || !!editing} onClick={() => book.set({sent, drafts:drafts.filter(d => d !== n)})}>Remove</button>
      </div>)}
    </>}
    {!!sent?.length && <details>
      <summary>Sent for review · {sent.length}</summary>
      {sent.map((n,i) => <Sent key={i} chat={chat} note={n} latest={latest} busy={busy} change={next => {
        book.set({...state, sent: next ? sent.map(d => d === n ? next : d) : sent.filter(d => d !== n)});
      }} />)}
    </details>}
  </section>;
}
