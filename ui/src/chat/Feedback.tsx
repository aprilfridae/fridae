/* One app message (`say` in app/nav.ts): its words, the Coffee Break look when they tell of something that failed,
   and the action that may follow them. The message box grows it out of its top edge (Composer.tsx); the chat's bar
   drops it out of its bottom edge (Head.tsx). */
import { errorCopy } from "../ui/Coffee";

export type Feedback = { text: string; more?: HTMLElement };

const FAILED = /can’t|cannot|couldn.t|could not|failed|error|unable|went wrong|didn.t|not available|too (large|big)|try again|offline|not connected/i;
export const feedbackClass = (text: string) => "composer-feedback" + (FAILED.test(text) ? " coffee-inline" : "");

export function FeedbackText({ text, more }: Feedback) {
  return (
    <div role="status" aria-live="polite" data-error-icon={errorCopy(text).icon} class={feedbackClass(text)}>
      {text}
      {more && <span ref={(el) => { if (el) el.replaceChildren(more); }} />}
    </div>
  );
}
