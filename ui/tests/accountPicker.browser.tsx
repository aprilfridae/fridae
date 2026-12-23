import { render } from "preact";
import { AccountSection, accountChoice } from "../src/chat/AccountChip";
import { C } from "../src/chat/compose";
import { Picker } from "../src/chat/Composer";
import { setChatHost } from "../src/chat/host";
import { readStatus } from "../src/remote/remote";
import { withM } from "../src/remote/route";
import { store } from "../src/store";

const ai = "gemini";
const remote = { accounts: { gemini: { accounts: [
  { id: "g2", name: "second", n: 2, ready: true },
  { id: "g3", name: "third", n: 3, ready: false }
] } }, sign_in: { g2: { who: "Studio" } } };
const local = { status: { ai: {} }, agents: new Map(), current: "", AIS: [[ai, "Antigravity"]], aiName: () => "Antigravity", isHelper: () => false, chatAi: () => ai, caps: () => ({}) };
store.set({ machines: [{ id: "dockert1", name: "dockert1", addr: "", port: 0, fp: "", online: true }] });
/** A new chat in a project of the paired server, so the box is about that computer's accounts. */
const onServer = { ...local, draftOn: true, curProj: withM("dockert1", "/work/game") };
async function check() {
  setChatHost(local);
  window.fetch = async () => Response.json({ai: remote});
  await readStatus("dockert1");
  if (accountChoice(null, ai)) throw Error("remote leaked into local");
  setChatHost(onServer);
  const choice = accountChoice(null, ai);
  if (choice?.list.length !== 2) throw Error("missing ready account on dockert1");
  C.pop = "model";
  const box = document.querySelector(".picker")!;
  render(<Picker p={null} />, box);
  const button = document.querySelector<HTMLButtonElement>('[data-account="second"]');
  if (!button?.offsetHeight || !button.textContent?.includes("Studio") || document.querySelector('[data-account="third"]')) throw Error("account rows");
  button.click();
  if (C.draftAccount?.name !== "second") throw Error("pick");
  setChatHost({ ...local, status: { ai: { sign_in: { gemini: { state: "in", who: "Studio" } } } } });
  if (!accountChoice(null, ai)) throw Error("signed-in primary hidden");
  setChatHost({ ...onServer, status: { ai: { models: { gemini: [["m", "Model"]] } } } });
  render(null, box);
  render(<><AccountSection p={null} ai={ai} /><Picker p={null} /></>, box);
  if (!document.querySelector<HTMLButtonElement>('#effort-wrap [data-account="second"]')?.offsetHeight) throw Error("hidden with effort");
  document.title = "PASS";
}
check().catch(e => document.title = e.stack);
