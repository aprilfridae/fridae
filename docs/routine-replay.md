# Reusable Bot routines

Ask the Bot for a recurring report, or save one for manual use. The usual chat remains the place to create and adjust it.

| Request | `cronjob` template | What the Bot reports |
| --- | --- | --- |
| “Triage failing CI on release PRs every morning.” | `ci_triage` | The current failing step, evidence and original owner. CI repair stays with the existing owner. |
| “Save a PR review for the desktop app.” | `pr_review` | Regressions by PR and line, impact and suggested tests. |
| “Which jobs are blocked each weekday at 9?” | `blockers` | Blockers, owners and next steps. |

Use `create` with a name, template and optional prompt for scope. The default schedule is manual. The resulting prompt is editable like any other routine. Templates ask for a report only. Normal agent permissions still apply.

## Run now or replay

- **Run now** uses the current prompt, notes, upstream results, monitors and checks. Use `run` with an optional instruction.
- **Replay** uses the earlier input. In the owning chat use `get`, select a completed run marked `replayable`, then pass `action: "replay"`, the routine `id` and the original `run_id`. Its own new history entry links back through `replay_of`. An occupied worker finishes its turn first.

The replay includes the original timestamp, trigger, instructions and framed evidence, including any one-off input. It skips preliminary commands, URL fetches and webhook redelivery. It leaves the live cursor, repeat count, failure counter and schedule intact. Reports return to the owner. The replay uses current permissions, tools and checkout. AI outputs can differ, and unchanged pipeline verification commands can run again. It asks the worker to check for prior effects. It cannot roll back external changes or guarantee an agent will perform no writes.

Only the last 25 runs are retained. Inputs are masked for known secrets, stored privately with the routine and omitted from API listings. Clearing history removes the associated inputs. Runs without an owning chat, script-only or skipped runs, replays, older runs without saved inputs and inputs over 64 KiB cannot be replayed. Changing the project, owner, delivery target, worktree mode or stages invalidates the input. A failed lookup never substitutes a fresh run.
