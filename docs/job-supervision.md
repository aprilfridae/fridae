# Following a Bot's jobs

Open **Jobs** above the message box. A waiting row names the work it depends on. Select it to open the prerequisite chat. Read the next step in the row or open a linked GitHub check from the PR link. A finished worker may still be waiting for Bot review. With a verification-capable worker, local testing, CI and repair are shown separately.

**Needs attention** collects open requests, failures, broken dependencies and offline workers across connected project Bots. Selecting a question opens its Bot for the original card. A private card keeps its value out of the filter. Switch to **All jobs** to return to the current Bot.

When a question is answered or skipped, the server records the original card ID, outcome, time and directly affected waiting jobs. The answer stays in the worker chat. This record cannot approve work or release a dependent job.
