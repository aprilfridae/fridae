/* PROJECT.md, read inside the app (Project details > PROJECT.md). The file comes over the API from the project's own
   computer and shows in the chat's expanded-preview dialog with the chat's Markdown look: asking that computer to open
   it in its Markdown app showed nothing to anyone looking from another one (a server has no screen, and a paired
   computer may not open things there). */
import "./projectDoc.css";
import { api } from "../api";
import { md } from "../chat/md";
import { wireChips } from "../chat/appTools";
import { halt, quiet } from "../util";
import { barButton, copyButton, make } from "../ui/dom";

let shown: HTMLDialogElement | null = null;

export function openProjectDoc(path: string, project: string) {
  if (shown) { shown.querySelector<HTMLElement>(".md-reader-scroll")?.focus(); return; }
  const back = document.activeElement as HTMLElement | null;
  const card = make("dialog", "html-preview md-reader");
  // said outright, as the app's other overlays do: the top drawer under it (chat/PullBar.tsx) takes a press inside a
  // [role=dialog] for one inside an overlay, not for a press outside the drawer that closes it
  card.setAttribute("role", "dialog");
  card.setAttribute("aria-label", project ? `PROJECT.md of ${project}` : "PROJECT.md");

  const bar = make("div", "html-bar"), title = make("span", "md-reader-title"), file = make("b", "", "PROJECT.md");
  title.append(file);
  if (project) title.append(make("i", "", project));
  bar.append(title);
  let text = "";
  const copy = copyButton(bar, () => text);
  copy.disabled = true;
  barButton(bar, "Close", () => leave());

  const scroll = make("div", "md-reader-scroll"), body = make("div", "prose md-reader-body");
  scroll.tabIndex = -1;
  scroll.append(body);
  card.append(bar, scroll);
  const say = (words: string) => body.replaceChildren(make("p", "md-reader-note", words));
  say("Reading PROJECT.md…");

  let gone = false, closed = false;
  function leave() {
    if (gone) return;
    gone = true;
    card.classList.add("leaving");
    const done = () => {
      if (closed) return;
      closed = true;
      card.close();
      card.remove();
      if (shown === card) shown = null;
      if (back?.isConnected) back.focus({ preventScroll: true });
    };
    // its own fade only (a child's animation ending bubbles here too)
    card.addEventListener("animationend", (e) => { if (e.target === card) done(); });
    setTimeout(done, 400);
  }
  // Escape closes the reader only: the page's own Escape (app/board.ts) also closes Project details under it
  card.addEventListener("keydown", (e) => {
    if (e.key !== "Escape" || e.isComposing) return;
    halt(e);
    leave();
  });
  card.oncancel = (e) => { e.preventDefault(); leave(); };
  // a press on the dimmed page around it closes it (the dialog's own parts fill it, so only the backdrop is the dialog)
  card.onclick = (e) => { if (e.target === card) leave(); };

  document.body.append(card);
  shown = card;
  card.showModal();
  scroll.focus({ preventScroll: true });

  void (async () => {
    const r = await quiet("/api/project", { action: "read", path });
    if (gone) return;
    if (r?.ok && typeof r.text === "string") {
      text = r.text;
      if (r.name && r.name !== "PROJECT.md") file.textContent = r.name;
      if (!text.trim()) { say("PROJECT.md is empty."); return; }
      body.innerHTML = md(text);
      wireChips(body, path);
      copy.disabled = false;
      scroll.scrollTop = 0;
      return;
    }
    if (r?.error === "Unknown action.") {
      // a Fridae from before this reader, on the project's computer: open it there, the old way
      const o = await quiet("/api/project", { action: "open", path, what: "bible" });
      if (gone) return;
      if (o?.ok) { leave(); return; }
      say("The Fridae on this project's computer is too old to show PROJECT.md here. It will once that Fridae updates.");
      return;
    }
    say(r?.error || "PROJECT.md could not be read. Check that the project's computer is on, then try again.");
  })();
}
