# Retrying a Bot job

Use the same job and chat after a confirmed failure. The worker keeps its branch and uncommitted changes. Check the last result and the checkout before continuing, especially if the work involved an external service. A timeout alone cannot tell you whether the service acted.

The existing manager overview includes the current attempt and the last 20 attempts. The job ID stays fixed. The attempt number advances when a finished worker starts again. Each entry names the chat, computer, branch, starting commit when available, time, state and short report. A move keeps the job ID. A branch or revision can be empty for a job outside Git or an older peer.

If the other computer goes offline or stops reporting, the job waits. The manager keeps its slot and dependencies blocked. Check the worker on its original machine before taking over. Late reports cannot replace the current branch, reply or completion status. The latest stale report is kept separately. A paired worker records which failure it retried before accepting another delivery of the same request.

Cleanup checks saved chats as well as open ones. It keeps worktrees for unsettled jobs until completion or release. Existing checks for uncommitted work, active chats and merged branches still apply.
