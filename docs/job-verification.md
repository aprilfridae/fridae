# Verified Bot jobs

When a worker reports completion, Fridae checks the files in its own checkout. For code changes it runs the first project script named Verify or Test from the usual project and local scripts. Otherwise it detects Cargo, Go, npm, Python test suites and the Fridae UI and Rust subprojects. Each command gets up to 15 minutes. Report-only work and documentation changes can finish without running commands.

For a project with a custom build, add a concrete check in `fridae.json`.

```json
{"scripts":[{"name":"Verify","command":"npm run typecheck && npm test"}]}
```

If no local test is available, the worker needs a project check or a linked GitHub PR with passing checks. Every linked GitHub PR also needs readable, completed CI for its exact commit, with at least one success and no failures. The shared project refresh supplies these results. A pending or unreadable result leaves the job waiting. Push all changes to the linked branch before reporting completion.

The job retains a verification record with the command, exit status, bounded masked output, tested snapshot, revision and PR when available. The paired worker reports it to the lead. A new turn supersedes the previous result. Missing tests, changed files during a test, failed checks and a changed PR revision block dependent jobs. Send corrections to the same worker. A lead must still review a successful job. A waiting job keeps its prerequisites until it starts or is stopped.
