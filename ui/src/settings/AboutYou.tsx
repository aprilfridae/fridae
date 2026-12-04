/* Settings › Knowledge › About you: a short profile every AI reads before it starts, with a 1,500-character gauge. */
import { useEffect, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { at } from "../remote/route";
import { post } from "../util";
import { Group } from "../ui/Group";
import { SettingsRow } from "../ui/SettingsRow";
import { resolvePage, whenOpened } from "./state";
import "./AboutYou.css";

const DEFAULT_CAP = 1500;
let refreshIfOpen: (() => void) | null = null;
whenOpened((page) => { if (resolvePage(page) === "memory" && refreshIfOpen) refreshIfOpen(); });

export function AboutYou({ machine = "" }: { machine?: string } = {}) {
  const [text, setText] = useState("");
  const [saved, setSaved] = useState("");
  const [cap, setCap] = useState(DEFAULT_CAP);
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const [said, setSaid] = useState("");
  const [err, setErr] = useState("");
  const dirtyRef = useRef(false);
  const savedRef = useRef("");
  const taRef = useRef<HTMLTextAreaElement>(null);

  const fit = () => {
    const ta = taRef.current;
    if (!ta) return;
    ta.style.height = "auto";
    ta.style.height = Math.max(132, Math.min(ta.scrollHeight + 2, 320)) + "px";
  };

  useEffect(() => { fit(); }, [text]);

  const load = async (force?: boolean) => {
    try {
      const r = await api(at(machine, "/api/about-you"));
      if (r && typeof r.text === "string") {
        setCap(Number(r.cap) || DEFAULT_CAP);
        savedRef.current = r.text;
        setSaved(r.text);
        if (force || !dirtyRef.current) {
          setText(r.text);
          dirtyRef.current = false;
        }
      }
    } catch (e) {}
    setLoading(false);
  };

  useEffect(() => {
    refreshIfOpen = () => { load(false); };
    setLoading(true);
    load(true);
    return () => { refreshIfOpen = null; };
  }, [machine]);

  const save = async () => {
    if (saving || loading) return;
    setSaving(true);
    setErr("");
    setSaid("");
    const r = await post(at(machine, "/api/about-you"), { text });
    setSaving(false);
    if (!r || !r.ok) {
      setErr((r && (r.why || r.error)) || "About you could not be saved.");
      return;
    }
    const next = typeof r.text === "string" ? r.text : text;
    if (r.cap) setCap(Number(r.cap) || DEFAULT_CAP);
    savedRef.current = next;
    dirtyRef.current = false;
    setText(next);
    setSaved(next);
    setSaid("Saved");
  };

  const n = text.length;
  const pct = Math.min(100, (n / cap) * 100);
  const near = n > cap * 0.85;
  const over = n > cap;
  const dirty = text !== saved;

  return (
    <Group id="set-about-you" find="about you profile" title="About you">
      <SettingsRow
        id="set-about-you-row"
        find="about you profile"
        labelFor="ay-text"
        title="What every AI knows about you"
        desc="Facts you told Fridae about yourself. Every AI reads this before it starts. AIs add to it when you tell them something that matters in every chat; they never guess."
        after={
          <div class="ay">
            <textarea
              id="ay-text"
              ref={taRef}
              spellcheck={false}
              value={text}
              disabled={loading || saving}
              placeholder="- Prefers short replies&#10;- Works on a school laptop: keep playtests short"
              onInput={(e) => {
                const v = (e.target as HTMLTextAreaElement).value;
                dirtyRef.current = v !== savedRef.current;
                setText(v);
                if (said) setSaid("");
                if (err) setErr("");
              }}
              onKeyDown={(e) => {
                if ((e.metaKey || e.ctrlKey) && e.key === "Enter" && dirty && !saving) {
                  e.preventDefault();
                  save();
                }
              }}
            />
            <div class={"gauge" + (over ? " over" : near ? " near" : "")} id="ay-gauge">
              <span class="bar" aria-hidden="true"><i style={{ width: pct + "%" }} /></span>
              <span id="ay-n">{n.toLocaleString()} of {cap.toLocaleString()} characters</span>
              <span class="sp" />
              {said && <span class="ay-said" role="status">{said}</span>}
              <button class="pill sm" id="ay-save" disabled={loading || saving || !dirty} onClick={save}>
                {saving ? "Saving..." : "Save"}
              </button>
            </div>
            <p class="sub sk-err" id="ay-err" role="status">{err}</p>
          </div>
        }
      />
    </Group>
  );
}
