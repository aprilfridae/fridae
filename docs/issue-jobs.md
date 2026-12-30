# Assign an issue to a Bot

Open a connected tracker in the project, choose an issue and use **Give to Bot**. With multiple project Bots, select the one that should own the work. No Bot is created. Assignment reads the issue again, keeps its source with the job and starts the usual worker. Tracker text is supplied as reference material. Assignment leaves external status and comments alone.

Reopen or refresh the issue to see its job, worker chat, branch and PR when available. The PR must be recorded in Fridae under that worker. A paired worker can report its branch even if its PR is known only on the other machine. The lead sees the issue in its jobs overview.

## Optional routines

A Bot can use an existing signed webhook routine for automatic assignment. For example, filter to the intended GitHub repository and issue events, then give the Bot this instruction.

> For a newly opened issue in example/widgets, use the existing start action with issueProvider github, issueScope example/widgets and issueId set to the issue number. Include a short task and the tests that must pass. Do not process pull requests or other repositories.

The same fields work with GitLab, Linear and Jira. Use the connected scope. To find an older Linear or Jira item, supply issueQuery to narrow the current result page. A missing item fails closed. A repeated assignment reuses the job while it remains on the Bot, including after restart. A stopped job can be reassigned. The tracker provider, scope, Jira host and item ID distinguish otherwise identical issue numbers.
