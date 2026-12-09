# XRack Agent Workbench

Agent Workbench is a native XRack desktop app for local Codex sessions. It streams replies, supports stopping a turn, and resumes the same Codex thread when you reopen a conversation. Its project sidebar lets you browse and search sessions across registered directories and known Git worktrees.

## Run locally

Install and sign in to the Codex CLI, then run the workbench from the repository root. Pass `--codex /absolute/path/to/codex` after the target arguments if the executable is outside your PATH.

```sh
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false //examples/agent-workbench:agent_workbench -- \
  --workspace "$PWD"
```

Add a project with the folder button next to the sidebar selector, then open an existing session or start a new one. You can keep a session in the selected directory or start it in a worktree. A session handoff keeps the Codex thread when switching directories. The interface preserves drafts and attachments when you return to a project.

See the [detailed guide in Chinese](guide.zh-CN.md) for session management, worktree setup, desktop packaging, and screenshots. The [desktop guide](../../docs/desktop.md) covers the XRack windows, async callbacks, and native dialogs used by the app.
