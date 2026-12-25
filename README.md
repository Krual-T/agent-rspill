<div align="center">

# agent-rspill (`rspill`)

**Save 70%+ AI coding-agent context without losing a single failing stack trace.**

A single-binary Rust output refinery and disk spiller for **Codex CLI**, **Antigravity (`agy`)**, and **Claude Code** — declarative TOML rules, zero-loss `0600` spill files, and zero-install SSH passthrough.

[English](README.md) · [简体中文](README.zh-CN.md) · [Host Hook Contracts](docs/host-contracts.md)

<p>
  <img alt="Rust 2021" src="https://img.shields.io/badge/Rust-2021-111827?style=flat-square&logo=rust&logoColor=F97316">
  <img alt="Hosts" src="https://img.shields.io/badge/Hosts-Codex%20%7C%20AGY%20%7C%20Claude-111827?style=flat-square">
  <img alt="Rules" src="https://img.shields.io/badge/Rules-Declarative%20TOML-111827?style=flat-square">
  <img alt="Overhead" src="https://img.shields.io/badge/Overhead-~0.6ms%2Frun-064E3B?style=flat-square">
</p>

<br />

<img src="assets/hero-before-after.svg" alt="agent-rspill before and after comparison with 7-day dogfooding metrics" width="100%" />

</div>

---

## Why `rspill`?

Every time a coding agent runs `pytest`, `vitest`, `tsc`, `cargo test`, or `rg`, two bad things happen:

1. **Passing runs burn context**: 400 lines of framework banners, progress dots, and passing suites flood the window just to say "everything passed."
2. **Failing runs get hard-truncated**: Hosts cap tool output (e.g., 2,000 tokens in Codex, 10 KiB in Antigravity), slicing off the actual assertion or project frame at the end of a noisy traceback.

**`rspill` sits quietly in your host's `PreToolUse` hook** and fixes both without mutating your code:

- **Distill passing runs** to 1–5 lines (`pytest`, `vitest`, `node --test`, `cargo test`, `tsc`, `ruff`, `eslint`, builds).
- **Keep failing signal, spill raw logs**: retains assertions and in-project stack frames while folding third-party noise, and writes the untouched full output (`0600`) to `/tmp/rspill/runs/` with a 1-line retrieval path.
- **Respect your code**: small clean reads, searches, and diffs (`<= 40` lines and `<= 3 KiB`, no minified long lines) pass through byte-for-byte untouched. Never strips comments or alters line numbers.
- **Work over SSH with zero remote install**: unwraps local `ssh <host> '...'` invocations (stripping `set -o pipefail`, `cd &&`, `env -C`, `bash -lc`), refines stdout locally, and leaves interactive `ssh` / `-t` untouched.
- **Stay under host truncation ceilings**: default soft budget of `6.5 KiB` / `160` lines prevents double truncation.

> **Non-goals**: `rspill` never rewrites source code, never swallows `stderr` or non-zero exit codes, and never calls an LLM in the hot path.

---

## Quick Start (60 seconds)

### 1. Install the binary

Requires a Rust toolchain (`cargo`).

```bash
cargo install --git https://github.com/Krual-T/agent-rspill.git
```

<details>
<summary>Or build from a local clone into <code>~/.local/bin/rspill</code></summary>

```bash
git clone https://github.com/Krual-T/agent-rspill.git
cd agent-rspill
cargo build --release
cp target/release/rspill ~/.local/bin/rspill
```

</details>

### 2. Preview and install the hook for your agent host

`rspill install` creates a `.rspill.bak` backup automatically before touching any host config. Always preview with `--dry-run` first:

```bash
# Preview changes (no files written)
rspill install codex --dry-run
rspill install agy --dry-run
rspill install claude --dry-run

# Apply for your host(s)
rspill install codex
rspill install agy
rspill install claude
```

**Expected result**: Your host's `PreToolUse` hook now routes matching shell commands through `~/.rspill/sh -c '<cmd>'`, and future noisy outputs show a `[rspill: ...]` footer with the exact spill path when compressed.

**Reversible anytime**:

```bash
rspill install codex --uninstall        # remove hook cleanly
RAW=1 rspill run -- uv run pytest -v    # bypass filtering for one command
```

<details>
<summary><strong>Let your AI agent install it for you</strong></summary>

Paste this into Codex, Antigravity, or Claude Code:

```text
Install agent-rspill from https://github.com/Krual-T/agent-rspill using cargo, run `rspill install <my-host> --dry-run` first so I can review the diff, then apply it after my confirmation.
```

</details>

---

## Real-World Savings (7-Day Dogfooding)

Measured on live local + SSH agent workloads via `rspill stats --days 7` (**9,315 runs**, **103.9 MB → 31.6 MB**, **5.58 s total overhead**):

| Rule | Runs | Raw Output | Refined Output | Saved | Spills |
| --- | ---: | ---: | ---: | ---: | ---: |
| `js-test` (`vitest`, `node --test`, `jest`) | 70 | 1.74 MB | 58.8 KB | **96.6%** | 46 |
| `typecheck-lint` (`tsc`, `ruff`, `eslint`) | 113 | 3.34 MB | 162.4 KB | **95.1%** | 35 |
| `pytest` | 221 | 2.13 MB | 515.6 KB | **75.8%** | 114 |
| `generic` (fallback / multi-command) | 5,842 | 74.10 MB | 19.54 MB | **73.6%** | 2,095 |
| `search` (`rg`, `grep`, `find`) | 969 | 8.60 MB | 2.34 MB | **72.8%** | 308 |
| `build-install` (`npm`, `cargo`, `uv`) | 20 | 10.8 KB | 3.0 KB | **72.0%** | 3 |
| `git` (`diff`, `show`, `status`, `log`) | 192 | 1.21 MB | 572.5 KB | **52.6%** | 83 |
| `read` (`sed`, `cat`, `head`) | 1,888 | 12.82 MB | 8.39 MB | **34.6%** | 789 |
| **Total** | **9,315** | **103.94 MB** | **31.58 MB** | **69.6% (~18.1M tok)** | **3,473** |

---

## Everyday CLI & Custom TOML Rules

```bash
# Run any command directly (works in normal terminals or hosts without hooks)
rspill run -- uv run pytest -q

# Test a rule offline against a saved log
cat failure.log | rspill filter --cmd "npm run typecheck" --exit-code 2

# Inspect or override built-in TOML rules
# Precedence: .rspill/rules/ > ~/.config/rspill/rules/ > built-in defaults
rspill rules list
rspill rules show pytest
rspill rules init            # export to ~/.config/rspill/rules/
rspill rules init --project  # export to ./.rspill/rules/

# Inspect context savings & prune old spill files
rspill stats --days 7
rspill stats --days 7 --json
rspill clean --hours 24
```

<details>
<summary>Environment variables &amp; host hook internals</summary>

| Variable | Default | Purpose |
| --- | --- | --- |
| `RAW` / `RSPILL_RAW` | unset | Set `1` to bypass all filtering and pass raw output through |
| `RSPILL_MAX_BYTES` | `6656` | Soft byte budget (`6.5 KiB`) per refined output |
| `RSPILL_MAX_LINES` | `160` | Soft line budget per refined output |
| `RSPILL_KEEP_HOURS` | `24` | Retention window for `/tmp/rspill/runs/` |
| `RSPILL_SPILL_DIR` | `/tmp/rspill/runs` | Custom directory for full raw spill files (`0600`) |
| `RSPILL_STATE_DIR` | `~/.local/state/rspill` | Metrics ledger directory (`metrics.jsonl`) |

For the multi-call `~/.rspill/sh` shell shim and exact Codex / Antigravity / Claude Code JSON hook payloads, see [docs/host-contracts.md](docs/host-contracts.md).

</details>

---

## Development

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

---

## Part of the Krual Agent Stack

| Project | Role |
| --- | --- |
| [**Agent Yard**](https://github.com/Krual-T/agent-yard) | Self-hosted browser workspace for local & SSH Codex sessions |
| [**OpenRelay**](https://github.com/Krual-T/OpenRelay) | Remote coding-agent control surface over Feishu threads |
| [**Mneme**](https://github.com/Krual-T/mneme) | Local-first Markdown + Git long-term memory via MCP |
| **agent-rspill** *(this repo)* | Rust output refinery & disk spiller that saves 70%+ agent context |
| [**Krual-Skills**](https://github.com/Krual-T/Krual-Skills) | 15 composable `SKILL.md` workflows for Antigravity & Codex |
