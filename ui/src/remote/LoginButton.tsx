import { useState } from "preact/hooks";
import { copyText, post } from "../util";
import { at } from "./route";
import { createLogin } from "./webLogin";

export function LoginButton({ machine, open, done }: { machine: string; open?: boolean; done?: () => void }) {
  const [state, set] = useState("");
  const run = async () => {
    if (state === "Creating…") return;
    set("Creating…");
    let error = "Check the server’s web login address and try again.";
    try {
      const link = await createLogin(crypto, async digest => {
        const r = await post(at(machine, "/api/web-grant"), { digest });
        if (!r?.ok && r?.error?.includes?.("outstanding")) error = "Wait for an existing link to expire.";
        return r;
      });
      const ok = open ? (await post("/api/open-url", { url: link }))?.ok : await copyText(link);
      if (!ok) throw Error();
      set(open ? "Opened" : "Copied");
      done?.();
    } catch { set(error); }
    setTimeout(() => set(""), 4500);
  };
  const failed = state.length > 12;
  return <span class="login-action">
    <button class={"pill sm" + (open ? " main" : "")} disabled={!!state && !failed} onClick={run}>
      {failed ? "Try again" : state || (open ? "Open web UI" : "Copy login link")}
    </button>
    {failed && <small role="alert">{state}</small>}
  </span>;
}
