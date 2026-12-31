import { useState } from "preact/hooks";
import { copyText, post } from "../util";
import { at } from "./route";
import { createLogin, LoginError } from "./webLogin";

export function LoginButton({ machine, open, done }: { machine: string; open?: boolean; done?: () => void }) {
  const [state, set] = useState("");
  const run = async () => {
    if (state === "Creating…") return;
    set("Creating…");
    try {
      const link = await createLogin(crypto, digest => post(at(machine, "/api/web-grant"), { digest }));
      const ok = open ? (await post("/api/open-url", { url: link }))?.ok : await copyText(link);
      if (!ok) throw new LoginError(open ? "Could not open your browser." : "Could not write to the clipboard.");
      set(open ? "Opened" : "Copied");
      done?.();
    } catch (e) { set(e instanceof LoginError ? e.message : "Could not generate a secure login link."); }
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
