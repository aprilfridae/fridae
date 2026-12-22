import { api } from "../api";
import { H } from "./host";
import { poke } from "./chatStore";
import { C } from "./compose";
import { boxMachine, boxStatus } from "../remote/remote";
import { stroke } from "../ui/icons";

export const TICK = <span class="tick">{stroke(10, 10, 1.6, "M1.5 5.5l2.5 2.5 4.5-5.5")}</span>;

type Acct = { name: string; n: number; who: string; used: number | null };
const hostAi = (): any => { const m = boxMachine(); return (m ? boxStatus(m) : H.status)?.ai || {}; };
const who = (host: any, id: string) => host.sign_in?.[id]?.who || "";
function pickable(ai: string, host: any): Acct[] {
  const own = host.accounts?.[ai] || {};
  return [{ name: "", n: 1, who: who(host, ai), used: own.used || null },
    ...(own.accounts || []).filter((a: any) => a.ready).map((a: any) => ({ name: a.name, n: a.n, who: who(host, a.id), used: a.used || null }))];
}
export const accountWord = (n: number) => (n >= 2 ? "account " + n : "your account");
const title = (n: number) => (n >= 2 ? "Account " + n : "Your own account");
const usedLine = (until: number | null) => {
  if (!until) return "";
  const mins = Math.max(1, Math.ceil((until - Date.now() / 1000) / 60));
  return "Out of usage, back in about " + (mins < 90 ? mins + " min" : Math.round(mins / 60) + " h");
};

export function accountChoice(p: any, ai: string): { list: Acct[]; n: number } | null {
  if (H.isHelper(p)) return null;
  const m = boxMachine(), host = hostAi(), list = pickable(ai, host);
  if (m && !boxStatus(m)) return null;
  const draft = !p && C.draftAccount && C.draftAccount.ai === ai ? list.find((a) => a.name === C.draftAccount!.name) : null;
  const n: number = p ? p.accountPick || p.account || (p.started ? 1 : 0) : draft ? draft.n : 0;
  const signedInPrimary = ai === "gemini" && host.sign_in?.gemini?.state === "in";
  return !signedInPrimary && list.length < 2 && n < 2 ? null : { list, n };
}

export function AccountSection({ p, ai }: { p: any; ai: string }) {
  const got = accountChoice(p, ai);
  if (!got) return null;
  const { list, n } = got;
  const choose = async (a: Acct) => {
    if (!p) { C.draftAccount = { ai, name: a.name }; poke(); return; }
    const r = await api("/api/chat-account", { agent: p.id, account: a.name }).catch(() => ({ ok: false }));
    if (!r.ok) H.say(r.error || "Couldn't switch the account. Try again in a moment.");
  };
  const missing: number[] = (hostAi().accounts?.[ai]?.accounts || []).filter((a: any) => !a.ready).map((a: any) => a.n);
  return (
    <div class="pk-acct">
      <div class="pk-eh"><span>Account</span><em>{n ? title(n).replace("Your own account", "Yours") : "Auto"}</em></div>
      <div class="pk-er-list" id="account-pick" role="radiogroup" aria-label={"Which " + H.aiName(ai) + " account it uses"}>
        {list.map((a) => {
          const small = [a.who, usedLine(a.used)].filter(Boolean).join(" · ");
          return (
            <button type="button" class="pk-er" role="radio" data-account={a.name} aria-checked={a.n === n ? "true" : "false"} title={(small ? small + ". " : "") + "From your next message."} onClick={() => choose(a)}>
              <span><b>{title(a.n).replace("Your own account", "Your account")}</b>{small && <small>{small}</small>}</span>{TICK}
            </button>
          );
        })}
      </div>
      <p class="ac-note">{"From your next message."
        + (list.length > 1 ? " If it runs out of usage, the chat moves on to your next account by itself." : "")
        + (missing.length ? " " + (missing.length === 1 ? "Account " + missing[0] + " isn't" : "Accounts " + missing.join(", ") + " aren't") + " signed in yet: Settings, Connections." : "")}</p>
    </div>
  );
}
