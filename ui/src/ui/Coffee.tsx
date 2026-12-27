import type { ComponentChildren } from "preact";
import { useState } from "preact/hooks";

type ErrorIcon = "credits" | "hourglass" | "key" | "chat" | "size" | "busy" | "clock" | "offline" | "lock" | "find" | "model" | "unknown" | "action" | "compact" | "side" | "director" | "changes";

export function errorCopy(raw: string, ai = "The model", signIn = false) {
  const text = raw.trim();
  const issue = (icon: ErrorIcon, title: string, body: string, switchable = false, credits = false) =>
    ({ icon, title, body, switchable, credits });
  if (/out of (usage )?credits|insufficient (credit|balance)|credit balance.*low|no credits left/i.test(text))
    return issue("credits", ai + " is on pause", "You’re out of credits. Try another model to keep chatting.", true, ai === "Claude");
  if (/rate.?limit|usage limit|quota|too many requests|\b429\b|^(?:(?:daily|weekly|monthly|message) )?limit reached/i.test(text))
    return issue("hourglass", ai + " needs a break", "You’ve reached a limit. Wait for it to reset or switch models.", true);
  if (signIn || /not (logged|signed) in|session (has )?expired|sign in again|login required/i.test(text))
    return issue("key", "Let’s get you signed back in", "Sign in again to continue this chat.");
  if (/context (window|length|limit)|prompt is too long|too many tokens/i.test(text))
    return issue("chat", "This chat is getting long", "Compact the chat or start a new one to make room.");
  if (/(file|attachment).{0,40}(too (big|large)|size limit)|payload too large|exceeds.{0,30}(mb|gb)|\b413\b/i.test(text)) {
    const limit = text.match(/(?:limit|maximum|up to|exceeds|smaller than|under)[^\d]{0,22}(\d+(?:\.\d+)?\s*[kmg]b)/i)?.[1];
    return issue("size", "That file’s a little too big", limit ? "Choose a file up to " + limit + " or compress this one." : "Try a smaller file or compress this one.");
  }
  if (/overloaded|model.*busy|service unavailable|\b50[23]\b/i.test(text))
    return issue("busy", ai + " needs a minute", "Try again in a moment, or pick another model.", true);
  if (/timed? ?out|timeout|\b504\b/i.test(text))
    return issue("clock", "That took a little too long", "Check where things stopped before trying again.");
  if (/network error|offline|connection (lost|refused|reset|closed)|failed to (fetch|connect)|not connected|could not reach|econnreset/i.test(text))
    return issue("offline", "We lost the connection", "Check your connection and try again.");
  if (/permission denied|access denied|not authorized|\b403\b/i.test(text))
    return issue("lock", "Access is restricted", "Check which account you’re using and what it can access.");
  if (/no such file|file (does not exist|not found)|enoent/i.test(text))
    return issue("find", "We couldn’t find that file", "Check whether it was moved or renamed.");
  if (/model.*(not found|unavailable|does not exist|not available)/i.test(text))
    return issue("model", "That model isn’t available", "Choose another model to keep chatting.", true);
  return issue("unknown", "That didn’t go through", text && text.length < 140 && !/https?:|[{}\n]|\S{42}|stack trace/i.test(text)
    ? text : "Check the details before trying again.");
}

export function Coffee({ icon, title, body, raw, children, steps, extra = "" }: {
  icon: ErrorIcon; title: string; body: string; raw?: string; children?: ComponentChildren; steps?: ComponentChildren; extra?: string;
}) {
  const [open, setOpen] = useState(false);
  const details = raw?.trim() && raw.trim() !== body;
  return <div class={"coffee" + extra} role="status">
    <span class="coffee-icon" data-error-icon={icon} aria-hidden="true" />
    <div class="coffee-copy">
      <strong>{title}</strong>
      <div>{body}</div>
      {steps && <div class="coffee-steps">{steps}</div>}
      {(children || details) && <div class="coffee-actions">
        {children}
        {details && <button type="button" class="coffee-more" aria-expanded={open} onClick={() => setOpen(!open)}>{open ? "Hide details" : "Details"}</button>}
      </div>}
      {details && open && <pre tabIndex={0}>{raw}</pre>}
    </div>
  </div>;
}
