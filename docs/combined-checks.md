# Checking related pull requests

The Bot groups PRs under the request that started their jobs. Ask the Bot how the changes fit together. Its existing overview includes each job, its dependencies, branch, target, revision, PR, change size, review note and individual verification result. No sidebar setup is needed.

Once a request has two verified PRs and its jobs are done, the lead computer can test the combination. It checks the recorded heads, resolves their common target (including stacked PRs), merges the commits into a temporary local clone and runs the project's Verify or Test script, or detected tests. It removes the clone when the check ends. Conflicts, missing commits, changed files, failed tests and missing tests prevent a passing result. This check does not publish branches, merge on GitHub or replace the individual CI requirements.

For competing implementations, explicitly ask the Bot for alternatives. The Bot starts separate jobs marked as alternatives and compares their results. After choosing one it requests a combined check with that job and the shared work. Other candidates keep their own branches and checks.

## Manager protocol

- Read `pullGroups` in the existing overview. Each group has the request ID, member jobs and combined evidence. A missing result means the combination is unverified.
- Use `project_manager` action `combine` with any member's `job` to retry or refresh. If the group has alternatives, pass the selected job ID as `choice`. A pending check reports back to the lead. No polling is needed.
- A result applies to the recorded revisions and local base snapshot. The lead needs the commits in its local repository. If a paired computer has the only copy, bring its branch over before retrying. The shared GitHub service still owns current CI and merge decisions.
