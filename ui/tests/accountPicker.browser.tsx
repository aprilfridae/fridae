import { render } from "preact";
import { setChatHost } from "../src/chat/host";
import { AccountSection, accountChoice } from "../src/chat/AccountChip";
import { ModelPickerPanel } from "../src/chat/Composer";
import { readStatus } from "../src/remote/remote";

const ai = "gemini";
const remote = { accounts: { gemini: { accounts: [
  { id: "g2", name: "second", n: 2, ready: true },
  { id: "g3", name: "third", n: 3, ready: false }
] } }, sign_in: { g2: { who: "Studio" } } };
async function check() {
  setChatHost({ status: { ai: {} }, aiName: () => "Antigravity", isHelper: () => false });
  window.fetch = async () => Response.json({ai: remote});
  await readStatus("dockert1");
  if (accountChoice(null, ai, undefined, "")) throw Error("remote leaked into local");
  const choice = accountChoice(null, ai, undefined, "dockert1");
  if (choice?.list.length !== 2) throw Error("missing ready account on dockert1");
  let picked = "";
  const extra = <AccountSection p={null} ai={ai} machine="dockert1" onPicked={a => picked = a.name} />;
  const props = { ais: [[ai, "Antigravity"]], ai, have: {}, list: [], chosen: "", eff: null, effortExtra: extra };
  render(<ModelPickerPanel {...props as any} />, document.querySelector(".picker")!);
  const button = document.querySelector<HTMLButtonElement>('[data-account="second"]');
  if (!button?.offsetHeight || !button.textContent?.includes("Studio") || document.querySelector('[data-account="third"]')) throw Error("account rows");
  button.click();
  if (picked !== "second") throw Error("pick");
  const single = { sign_in: { gemini: { state: "in", who: "Studio" } } };
  if (!accountChoice(null, ai, single)) throw Error("signed-in primary hidden");
  const eff = { levels: [["high", "High"]] as [string, string][], on: "high", pick() {} };
  render(<ModelPickerPanel {...props as any} eff={eff} />, document.querySelector(".picker")!);
  if (!document.querySelector<HTMLButtonElement>('[data-account="second"]')?.offsetHeight) throw Error("hidden with effort");
  document.title = "PASS";
}
check().catch(e => document.title = e.stack);
