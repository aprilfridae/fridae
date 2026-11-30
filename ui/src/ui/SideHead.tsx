/* The top of the sidebar while it has turned into Settings or Usage: where the Fridae mark was, a way back ("‹ Settings")
   that closes it. The same height as the mark, and it moves the window like the mark does. */
import { Chevron } from "./icons";

export function SideHead({ title, back }: { title: string; back: () => void }) {
  return (
    <div class="side-head" data-drag>
      <button class="side-back" aria-label={"Close " + title} title={"Back to your chats"} onClick={back}><span class="side-back-i">{Chevron}</span><span>{title}</span></button>
    </div>
  );
}
