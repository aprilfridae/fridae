/* The server's page, Logs: what the server wrote, newest at the end, and the errors chats showed since it started. */
import { useEffect, useLayoutEffect, useRef } from "preact/hooks";
import { Group } from "../ui/Group";
import { SettingsRow } from "../ui/SettingsRow";
import { CopyBtn, Press } from "../ui/controls";
import { loadLog, log, type LogLine } from "./data";

const stamp = (at: number | null) => at === null ? "" : new Date(at * 1000).toLocaleString(undefined, { day: "2-digit", month: "short", hour: "2-digit", minute: "2-digit", second: "2-digit", hour12: false });
export const logText = (lines: readonly LogLine[]) => lines.map((l) => [stamp(l.at), l.text].filter(Boolean).join("  ")).join("\n");

function Lines({ lines, id }: { lines: LogLine[]; id: string }) {
  const box = useRef<HTMLDivElement>(null), atEnd = useRef(true), newest = lines[lines.length - 1];
  // it follows what comes, unless the user reads further up
  useLayoutEffect(() => { const el = box.current; if (el && atEnd.current) el.scrollTop = el.scrollHeight; }, [lines.length, newest?.at, newest?.text]);
  return <div class="cn-log" id={id} ref={box} tabIndex={0} role="log" aria-label="The server's log"
    onScroll={() => { const el = box.current!; atEnd.current = el.scrollHeight - el.scrollTop - el.clientHeight < 24; }}>
    {lines.map((l, i) => <div key={i} class={l.level}>{l.at !== null && <time>{stamp(l.at)}</time>}<span>{l.text}</span></div>)}
  </div>;
}

export function Logs({ onReady }: { onReady?: () => void }) {
  const l = log.use();
  useEffect(() => { if (l) onReady?.(); }, [!l]);
  useEffect(() => {
    void loadLog();
    const t = setInterval(() => { if (!document.hidden) void loadLog(); }, 5000);
    return () => clearInterval(t);
  }, []);
  if (!l) return <p class="sub" role="status">Reading the log…</p>;
  const act = (lines: LogLine[]) => <><Press cls="pill sm" onPress={loadLog}>Refresh</Press><CopyBtn text={logText(lines)} /></>;
  return <>
    {l.from === "journal" ? <Group id="cn-log" title="Server log" bare act={act(l.lines)}><Lines id="cn-log-lines" lines={l.lines} /></Group>
      : <Group id="cn-log" title="Server log"><SettingsRow title="This server keeps no log of its own" desc="It does not run as a system service, so what it writes goes to where it was started: a terminal, or the container's own log." /></Group>}
    <Group id="cn-errors" title="Errors since it started" bare={l.errors.length > 0} act={l.errors.length > 0 && <CopyBtn text={logText(l.errors)} />}>
      {l.errors.length > 0 ? <Lines id="cn-error-lines" lines={l.errors} /> : <SettingsRow title="No errors" />}
    </Group>
    <p class="st-note">Keys, tokens, email addresses and your home folder are taken out before anything is shown here.</p>
  </>;
}
