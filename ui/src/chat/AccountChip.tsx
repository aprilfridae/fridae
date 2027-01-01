import { api } from "../api";
import { H } from "./host";
import { poke } from "./chatStore";
import { C } from "./compose";
import { boxMachine, boxStatus } from "../remote/remote";
import { stroke } from "../ui/icons";
import { managerByChat, managers } from "../manager/model";
import { bots, homeOf } from "../settings/bots";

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

/** A server's Bot answers in this chat (app-rs/src/openmausbot). It runs on the account that was picked for it and on no other. */
export function onEngine(p: any): boolean {
  const m = p && managerByChat(managers.get(), p.id);
  return !!p && (m ? m.by === "openmausbot" && m.there : homeOf(bots.get(), p.id)?.kind === "openmausbot");
}

/** `lost`: the account that was picked for a Bot can't be used now, so the Bot doesn't start before another one is picked. */
type Choice = { list: Acct[]; n: number; bot?: boolean; lost?: boolean };
function botChoice(p: any, ai: string, list: Acct[], host: any): Choice | null {
  // (with its other AIs a Bot has the server's own sign-in: there is nothing to pick)
  if (ai !== "gemini") return null;
  const name: string | undefined = p.accountPickName, picked = name !== undefined || p.accountPick > 0;
  const on = picked ? list.find((a) => (name !== undefined ? a.name === name : a.n === p.accountPick)) : undefined;
  const out = on?.name === "" && ["out", "failed"].includes(host.sign_in?.[ai]?.state);
  const lost = picked && (!on || out);
  return host.sign_in?.[ai]?.state !== "in" && list.length < 2 && !picked ? null : { list, n: on?.n || 0, bot: true, lost };
}

export function accountChoice(p: any, ai: string): Choice | null {
  if (H.isHelper(p)) return null;
  const m = boxMachine(), host = hostAi(), list = pickable(ai, host);
  if (m && !boxStatus(m)) return null;
  if (onEngine(p)) return botChoice(p, ai, list, host);
  const draft = !p && C.draftAccount && C.draftAccount.ai === ai ? list.find((a) => a.name === C.draftAccount!.name) : null;
  const n: number = p ? p.accountPick || p.account || (p.started ? 1 : 0) : draft ? draft.n : 0;
  const signedInPrimary = ai === "gemini" && host.sign_in?.gemini?.state === "in";
  return !signedInPrimary && list.length < 2 && n < 2 ? null : { list, n };
}

export function AccountSection({ p, ai }: { p: any; ai: string }) {
  const got = accountChoice(p, ai);
  if (!got) return null;
  const { list, n, bot, lost } = got;
  const choose = async (a: Acct) => {
    if (!p) { C.draftAccount = { ai, name: a.name }; poke(); return; }
    const r = await api("/api/chat-account", { agent: p.id, account: a.name }).catch(() => ({ ok: false }));
    if (!r.ok) H.say(r.error || "Couldn't switch the account. Try again in a moment.");
  };
  const missing: number[] = (hostAi().accounts?.[ai]?.accounts || []).filter((a: any) => !a.ready).map((a: any) => a.n);
  return (
    <div class="pk-acct">
      <div class="pk-eh"><span>Account</span><em class={lost ? "lost" : undefined}>{lost ? "Can't be used" : n ? title(n).replace("Your own account", "Yours") : "Auto"}</em></div>
      <div class="pk-er-list" id="account-pick" role="radiogroup" aria-label={"Which " + H.aiName(ai) + " account it uses"}>
        {list.map((a) => {
          const small = [a.who, usedLine(a.used)].filter(Boolean).join(" · ");
          return (
            <button type="button" class="pk-er" role="radio" data-account={a.name} aria-checked={a.n === n} title={(small ? small + ". " : "") + "From your next message."} onClick={() => choose(a)}>
              <span><b>{title(a.n).replace("Your own account", "Your account")}</b>{small && <small>{small}</small>}</span>{TICK}
            </button>
          );
        })}
      </div>
      {lost && <p class="ac-note lost" role="status">The account picked for this Bot {n ? "is signed out" : "isn't signed in or was removed"}. The Bot won't start until you pick another one or sign it in again.</p>}
      <p class="ac-note">{"From your next message."
        + (bot ? " For this Bot only. It never moves to another account by itself." : list.length > 1 ? " If it runs out of usage, the chat moves on to your next account by itself." : "")
        + (missing.length ? " " + (missing.length === 1 ? "Account " + missing[0] + " isn't" : "Accounts " + missing.join(", ") + " aren't") + " signed in yet: Settings, Connections." : "")}</p>
    </div>
  );
}
