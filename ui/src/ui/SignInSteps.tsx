/* A sign-in that waits for you: what to do now, its code, a box for what the page showed, its link, and Cancel.
   One look for Settings, the model picker and a chat's own Sign in. */
import { useState } from "preact/hooks";
import { linkLine, openLink, sendCode, waitLine } from "../ai";
import { valOf } from "../util";
import { CopyBtn, Press } from "./controls";

export function PasteBox({ done }: { done: (text: string) => Promise<string> }) {
  const [text, setText] = useState(""), [issue, setIssue] = useState("");
  const send = async () => {
    if (!text.trim()) return;
    const wrong = await done(text.trim());
    setIssue(wrong);
    if (!wrong) setText("");
  };
  return <>
    <span class="wg-paste">
      <input class="field" type="text" autocomplete="off" spellcheck={false} maxLength={4096} placeholder="Paste it here" aria-label="What the sign-in page showed" value={text}
        onInput={(e) => setText(valOf(e))} onKeyDown={(e) => { if (e.key === "Enter" && !e.isComposing) { e.preventDefault(); void send(); } }} />
      <Press disabled={!text.trim()} onPress={send}>Done</Press>
    </span>
    {issue && <span role="alert">{issue}</span>}
  </>;
}

export function SignInSteps({ m = "", id, login, cancel }: { m?: string; id: string; login: any; cancel: () => unknown }) {
  return <>
    <span>{login.link ? linkLine(id, login, true) : waitLine(login)}</span>
    {login.code && <><span class="wg-code">{login.code}</span><CopyBtn text={login.code} label="Copy code" /></>}
    {login.paste && login.url && !login.pasted && <PasteBox done={(text) => sendCode(m, id, text)} />}
    {login.url && !login.pasted && <><Press cls="pill sm main" onPress={() => openLink(login.url)}>Open the sign-in page</Press><CopyBtn text={login.url} label="Copy link" /></>}
    <Press onPress={cancel}>Cancel</Press>
  </>;
}
