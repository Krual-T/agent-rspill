# Host Hook Contracts & Shell Shim

This document records the exact `PreToolUse` protocol contracts used by `rspill hook <codex|agy|claude>` and `rspill install <host>`.

## Multi-Call Shell Shim (`~/.rspill/sh`)

By default, hooks rewrite matched shell commands to:

```sh
~/.rspill/sh -c '<single-quoted original command>'
```

- `~/.rspill/sh` is a symlink pointing to `~/.local/bin/rspill` (kept outside `PATH` so it never shadows system `/bin/sh`).
- Because the rewritten command remains valid POSIX shell syntax (`<sh> -c '...'`), frontends such as Agent Yard can reuse their native shell-unwrapping parser to render readable activity summaries (`Searched for ...`, `Read ...`, `... on <host>`) instead of opaque Base64 strings.
- If a command contains control characters that cannot be safely single-quoted, or if the symlink cannot be created, `rspill` falls back automatically to `rspill run --b64 <base64>`.

## Host-Specific Payloads

### Codex CLI (`codex-cli 0.178.0`)

- **Pass-through (no rewrite)**: must exit `0` with **empty stdout**.
- **Rewrite**: returns JSON on stdout with both `permissionDecision: "allow"` and `updatedInput`:
  ```json
  {
    "permissionDecision": "allow",
    "updatedInput": {
      "command": "~/.rspill/sh -c '...'"
    }
  }
  ```

### Antigravity (`agy`)

- **Input**: reads camelCase protojson `toolCall.args.CommandLine` and `toolCall.args.IsDaemon` (daemon commands are never rewritten).
- **Rewrite**: returns:
  ```json
  {
    "decision": "allow",
    "overwrite": {
      "CommandLine": "~/.rspill/sh -c '...'"
    }
  }
  ```

### Claude Code

- **Input**: reads `tool_input.command`.
- **Rewrite**: returns `hookSpecificOutput.updatedInput.command`.

## SSH Unwrapping & Safety Guards

- Local `PreToolUse` hooks unwrap `ssh <host> '...'` invocations (stripping `set -o pipefail`, `repo=...`, `cd ... &&`, `env -C`, `bash -lc`, and path prefixes) to classify the remote command without installing `rspill` on the remote host.
- Multi-segment mixed pipelines and heredocs fall back to the `generic` rule to avoid misclassifying structured output.
- Interactive `ssh` sessions (bare `ssh <host>`, `-t`, `-tt`) pass through untouched.
- Spill directory `/tmp/rspill/runs/` is created with `0700` permissions; spill files are written with `0600` permissions.
