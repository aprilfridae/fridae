/* PROJECT.md, read inside the app (Project details > PROJECT.md). The file comes over the API from the project's own
   computer and shows in the chat's expanded-preview dialog with the chat's Markdown look: asking that computer to open
   it in its Markdown app showed nothing to anyone looking from another one (a server has no screen, and a paired
   computer may not open things there). */
import "./projectDoc.css";
import { api } from "../api";
import { md } from "../chat/md";
import { wireChips } from "../chat/appTools";
import { copyText } from "../chat/compose";

let shown: HTMLDialogElement | null = null;

export function openProjectDoc(path: string, project: string) {
  if (shown) { shown.querySelector<HTMLElement>(".md-reader-scroll")?.focus(); return; }
  const back = document.activeElement as HTMLElement | null;
  const card = document.createElement("dialog");
  card.className = "html-preview md-reader";
  // said outright, as the app's other overlays do: the top drawer under it (chat/PullBar.tsx) takes a press inside a
  // [role=dialog] for one inside an overlay, not for a press outside the drawer that closes it
  card.setAttribute("role", "dialog");
  card.setAttribute("aria-label", project ? `PROJECT.md of ${project}` : "PROJECT.md");

  const bar = document.createElement("div");
  bar.className = "html-bar";
  const title = document.createElement("span");
  title.className = "md-reader-title";
  const file = document.createElement("b");
  file.textContent = "PROJECT.md";
  title.append(file);
  if (project) {
    const where = document.createElement("i");
    where.textContent = project;
    title.append(where);
  }
  bar.append(title);
  const pill = (name: string, run: () => void) => {
    const b = document.createElement("button");
    b.className = "pill sm";
    b.type = "button";
    b.textContent = name;
    b.onclick = run;
    bar.append(b);
    return b;
  };
  let text = "";
  const copy = pill("Copy", async () => {
    copy.textContent = (await copyText(text)) ? "Copied" : "Copy failed";
    setTimeout(() => { copy.textContent = "Copy"; }, 1300);
  });
  copy.disabled = true;
  pill("Close", () => leave());

  const scroll = document.createElement("div");
  scroll.className = "md-reader-scroll";
  scroll.tabIndex = -1;
  const body = document.createElement("div");
  body.className = "prose md-reader-body";
  scroll.append(body);
  card.append(bar, scroll);
  const say = (words: string) => {
    const p = document.createElement("p");
    p.className = "md-reader-note";
    p.textContent = words;
    body.replaceChildren(p);
  };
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
    e.preventDefault();
    e.stopPropagation();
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
    const r = await api("/api/project", { action: "read", path }).catch(() => null);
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
      const o = await api("/api/project", { action: "open", path, what: "bible" }).catch(() => null);
      if (gone) return;
      if (o?.ok) { leave(); return; }
      say("The Fridae on this project's computer is too old to show PROJECT.md here. It will once that Fridae updates.");
      return;
    }
    say(r?.error || "PROJECT.md could not be read. Check that the project's computer is on, then try again.");
  })();
}
