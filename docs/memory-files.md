# Using Markdown notes

Use `memory_file` from a running chat. Read before editing. Keep the returned `revision` and pass it with the complete replacement text. If the file changed, read again and reconcile the changes. The tool accepts no path, project or job identifier.

| Scope | File | Intended contents | Write limit |
| --- | --- | --- | --- |
| project | PROJECT.md in this checkout | How to run the project, current constraints, the last ten decisions and why | 8 KiB, 100 lines |
| user | USER.md in the app’s private folder | Cross-project preferences the user explicitly asked to save | 4 KiB, 40 lines |
| job | A private Markdown file in jobs/ | Last verified result, blocker and next step | 2 KiB, 20 lines |

For example, send `{"scope":"project","action":"read"}`. Follow a non-null `next` by sending it as `offset` until there are no more pages. Restart if the revision changes between pages. A missing file also has a revision. For an empty new project an initial write could be `{"scope":"project","action":"save","revision":"<from read>","text":"# App\n\nRun tests with cargo test.\n"}`.

An existing GAME.md supplies the first read if PROJECT.md is absent. Saving creates PROJECT.md and leaves GAME.md alone. Long documents stay readable up to 4 MiB. Use an editor for larger documents or to archive overflow before saving. Move older shareable decisions to docs/decisions.md and link to it. Never move private notes into Git. Commit project edits through the usual PR. For non-Git projects edit on the host.

Managers restricted to reading can consult their own project. Jobs and helpers cannot use the personal scope. A job checkpoint is optional. A moved job receives a private copy before work resumes. Read the new checkout again. A dependent job gets its explicit input from the scheduler.

On a desktop with a paired always-on server, USER.md lives on the server. After a successful read the private offline copy is read-only and tied to that server and certificate. Reconnect before editing. No preference text is included in the move payload by the file tool.

This change adds file access. Switching the old readers and retiring background learning depends on a verified export on each host.
