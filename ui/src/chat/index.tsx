/* The chat: the bar over the tabs, the bar above the conversation, the conversation itself and the message box.
   `chat` is what the old page (ui/index.html) reaches it through, as fridae.chat. */
import { setChatHost, H } from "./host";
import { calm, closed, draft, event, frontTl, goWaiting, leadLine, opened, placeWaiting, poke, showDraft, snapStreamingProse, changed, toLatest, tlOf } from "./chatStore";
import { closeAllBtw } from "./Btw";
import { C, addClips, addFile, attachedHere, closePops, draftKey, drafts, focusBox, keepDrafts, moveDraft, pressStop, moveOpenCodePick, setGeminiMode, setText } from "./compose";
import { ChatHead, TopBar, closeTopNote, head, noteShown, showTopNote } from "./Head";
import { changesClose } from "../changes/state";
import { Timeline } from "./Timeline";
import { Dock } from "./Composer";
import { stripOpen } from "../project/strip";
import { voice } from "./voice";
import { V } from "./voiceNote";
import { setMultiHost, setMultiNotifier } from "./multiModel";
import "./chat.css";
import "./multiModel.css";

setMultiNotifier(poke);
setMultiHost(() => H);

export { TopBar };
/* Find in this chat and what the chat changed both grow out of the chat bar's tab (Head.tsx, PullBar.tsx) */
export const ChatMain = () => <><ChatHead /><Timeline /><Dock /></>;

export const chat = {
  init: setChatHost,
  poke,                                   /* something the chat's bars or the message box show has changed */
  opened, closed, event,                  /* a chat was made; a chat was closed; an agent's event (chatStore.ts) */
  draft: showDraft,                       /* the empty page of a project with no chat yet */
  draftKey, moveDraft, keepDrafts, hasDraft: (id: string) => drafts.waiting().includes(id),        /* each chat's unsent message: whose is in the box, a new chat's gets its id, all are written down */
  /* a chat came to the front: it is simply there (nothing fades in), and the keyboard goes to the message box */
  front(focus: boolean) { calm(); snapStreamingProse(frontTl()); poke(); if (focus) focusBox(); },
  calm,
  toLatest() { const tl = frontTl(); if (tl) toLatest(tl); },
  refreshed() { moveOpenCodePick(); poke(); },   /* the app's status was asked for again */
  /* where the reader is in the chat in front, counted from its end (a page that loads has only the latest turns); null at the end */
  place() { const tl = frontTl(), at = tl && !tl.follow && tl.anchor ? tl.rows.indexOf(tl.anchor.row) : -1; return at < 0 ? null : { back: tl!.rows.length - 1 - at, dy: tl!.anchor!.dy }; },
  goPlace(to: { back: number; dy: number }) { const tl = frontTl(), row = tl?.rows[tl.rows.length - 1 - to.back]; if (tl && row) { tl.follow = false; tl.anchor = { row, dy: to.dy }; changed(tl); } },
  /* something in the message box that would be gone with the page: a recording, a file */
  holds: () => voice.get().on || V.get().on || drafts.files(),
  line: leadLine,                         /* one line in a chat's turn that leads to Promos or to what waits */
  waiting: placeWaiting,                  /* what waits for the user was looked at again: each project's box to its chat */
  goWaiting,                              /* to what waits on a project (and one thing in it) */
  setGemini: setGeminiMode, addClips, attached: attachedHere, addFile, setBox: (v: string) => setText(v, true), focus: focusBox,
  closePops: () => { closePops(); closeAllBtw(); }, closeBtw: closeAllBtw, closeConv: () => head.closeConv(), closeRun: () => head.closeRun(),
  /* an app message dropped out of the chat's bar (sayTop in app/nav.ts); false when the bar can't show it now */
  sayTop: showTopNote,
  /* Escape: the menus close, and one of the message box's that had the keyboard hands it back to its button.
     Answers whether there was anything to close. */
  escape(): boolean {
    const m = C.pop && document.getElementById({ add: "add-menu", model: "settings-panel", mode: "mode-menu", machine: "machine-menu" }[C.pop as "add"]);
    const had = m && m.contains(document.activeElement) ? C.pop : "";
    const pop = !!C.pop, noted = noteShown(), conv = head.closeConv(), changes = changesClose();
    closePops(); closeTopNote();
    if (had) document.getElementById(had)?.focus();
    return pop || noted || conv || changes;
  },
  /* something Escape closes that is gone by the time `escape` is asked */
  escHeld: () => !!stripOpen.get() || voice.get().on || V.get().on,
  pressStop,                              /* Escape with nothing to close: twice stops the turn */
  /* for the harness and the curious: how many rows a chat has */
  rows: (id: string) => { const p = H.agents.get(id); return p ? tlOf(p).rows.length : draft.tl ? draft.tl.rows.length : 0; },
};
