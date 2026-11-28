# Chat compaction, the T3 way, for every AI

Date: 2026-11-28. The user asked for: T3 Code's context meter, compact command and idle compaction, a setting
to make the context smaller (compact sooner, to save tokens), and all of it for Gemini, Cursor, OpenCode and Codex
too, not only Claude. Port of T3 Code (MIT, already credited in THIRD_PARTY.md); never T3's name, logos or theme.

## What the user gets
1. **A context meter** per chat: how full the AI's context is, `{used} / {max}` with a thin bar, a tick where it
   compacts by itself, amber at 80 %, red at 90 %. Tooltip: "Context: {pct}% used", "{used} of {max} tokens",
   "Compacts automatically at about {tokens} tokens." or "Context compacts automatically when needed.". Shown only
   when the AI reported a number; never a made-up one (no number: no meter).
2. **Compact**: a button beside the meter (and `/compact` typed alone in the message box does the same). Not while
   the AI is replying ("Wait for the reply to finish, then compact."), not on an empty chat ("Start a conversation
   before compacting this chat.").
3. **Compaction rows** in the chat (one centred divider row, T3's): "Compacting context" while it runs, "Context
   compacted {before} → {after} tokens" (or "Context compacted"), "Context compaction failed · {why}", "Context
   compaction stopped". The AI's own automatic compaction mid-reply shows the same row inside that reply.
   Variants by reason: before sending "Context compacted before sending …", idle "Auto-compacted before the
   cache expired …".
4. **Settings → Chats** (or the nearest existing page):
   - "Compact idle chats": When you return (default) / Before the cache expires (beta) / Never. "When to compact an
     idle chat over 200,000 tokens: after you return, just before its cache expires, or never."
   - "Compact after": empty = the AI's default, else 100,000 to 1,000,000 tokens. "Compact sooner to use fewer
     tokens on long chats. The AI keeps a summary of what came before, so it may forget small details."

## How each AI does it
| AI | Meter source | Compact | "Compact after" |
|---|---|---|---|
| Claude | each API message's `usage` (input + cache_creation + cache_read + output; last `iterations` entry of type "message" when present), max from `result.modelUsage[model].contextWindow`; after `compact_boundary` used = `compact_metadata.post_tokens` | its own `/compact` (a turn whose text is exactly `/compact`, nothing appended) | env `CLAUDE_CODE_AUTO_COMPACT_WINDOW=<n>` on launch; threshold shown = n − 33,000 |
| Gemini (agy over ACP) | `session/update` `usage_update {used, size}` | its own `/compact`, if listed | Fridae checks after each reply |
| OpenCode | the last step's tokens, if reported; max only if the model list gives it | its own `/compact` | Fridae checks after each reply |
| Cursor | only if reported; otherwise no meter | its own `/compress` | only with a meter |
| Codex | only if reported | not available with `codex exec` | only with a meter |

**Each AI's own command, exactly as T3 does it** (the user: "do it exactly how T3 does it"; this replaces the
earlier plan of Fridae's own summary for the others): Claude `/compact`; Cursor `/compress`; Gemini/agy and other
ACP agents `/compact` when the agent lists a compact command; OpenCode `/compact`; Codex only the T3 way
(`thread/compact/start`), so not with Fridae's `codex exec` path: Compact is unavailable there and says so. Each
AI's own compaction output maps to the `compact` event the way T3 maps it to its compaction item.

**Claude rows** from its stream: `system`/`status` with `status:"compacting"` → running; `system`/`status` with
`compact_result` → done / failed (`compact_error`) / stopped; `system`/`compact_boundary` → done with
`pre_tokens` → `post_tokens`. Claude's echo "Not enough messages to compact." is not shown as a reply.

## Idle compaction (T3's two modes)
Threshold: 200,000 used tokens. Cache time: Claude's `cache_creation.ephemeral_1h_input_tokens > 0` → 1 h, else
`ephemeral_5m_input_tokens > 0` → 5 min, counted from the last request; unknown → 70 min.
- **When you return** (default): when the cache time has passed and the chat is over the threshold, the send button
  reads "Compact and send" (tooltip "Summarize {tokens} tokens of history, then send") with a toggle beside it
  "Compact {tokens}" / "Keep {tokens}". Sending compacts first, then sends. Opening the chat does nothing.
- **Before the cache expires (beta)**: 2 minutes before the cache runs out, if the chat is idle, its last reply
  finished, nothing is waiting on the user and it is over the threshold, Fridae compacts it once. Only for Claude
  (the only AI here whose cache time is known).
- **Never**.

## Events and API (the contract between back and front)
- event `context` `{used, max|null, threshold|null, cache_until|null (unix s), at (unix s)}`: latest wins; kept in
  the chat log so it is there on reopen.
- event `compact` `{cid, state:"running"|"done"|"failed"|"stopped", why:"manual"|"auto"|"before_send"|"idle",
  before|null, after|null, error|null}`: one row per `cid`, later events update it.
- `POST /api/compact {agent}` → `{ok:true}` or `{error}`.
- `POST /api/send` gains `compact_first: true` (When you return).
- settings: config keys `compact_idle` ("on_return"|"before_cache_expires"|"off", default on_return) and
  `compact_after` (null or 100000..1000000); `POST /api/compact-settings {idle?, after?}`; both in `/api/status`.

## Not doing
No per-model window table (only reported numbers). No compaction while the AI is replying. Nothing for chats with no
conversation yet.
