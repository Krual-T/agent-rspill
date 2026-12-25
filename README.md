<div align="center">

# agent-rspill (`rspill`)

**Your agent host silently truncates tool output. `rspill` keeps the failing stack trace, distills passing runs, and spills the untouched log to disk.**

A single-binary Rust output refinery for **Codex CLI**, **Antigravity (`agy`)**, and **Claude Code** — declarative TOML rules, readable `~/.rspill/sh` shell shim, zero-loss `0600` spill files, and zero-install SSH passthrough.

[English](README.md) · [简体中文](README.zh-CN.md) · [Host Hook Contracts](docs/host-contracts.md)

<p>
  <img alt="Rust 2021" src="https://img.shields.io/badge/Rust-2021-111827?style=flat-square&logo=rust&logoColor=F97316">
  <img alt="Hosts" src="https://img.shields.io/badge/Hosts-Codex%20%7C%20AGY%20%7C%20Claude-111827?style=flat-square">
  <img alt="7-Day Dogfooding" src="https://img.shields.io/badge/7--Day%20Measured-69.6%25%20Saved-064E3B?style=flat-square">
  <a href="LICENSE"><img alt="MIT License" src="https://img.shields.io/badge/License-MIT-111827?style=flat-square"></a>
</p>

<br />

<img src="assets/hero-before-after.svg" alt="agent-rspill before and after comparison with 7-day dogfooding metrics" width="100%" />

</div>

---

## What Makes `rspill` Different

Every coding agent burns context on verbose passing test suites and loses the actual assertion when a host hard-truncates a failing run (e.g., 2,000 tokens in Codex, 10 KiB in Antigravity). `rspill` solves this inside `PreToolUse` without sacrificing readability or safety:

- **Multi-call `~/.rspill/sh` POSIX shell shim**: Most hook wrappers Base64-encode rewritten commands, turning agent UI activity cards into unreadable gibberish. `rspill` symlinks `~/.rspill/sh` (outside `PATH`) and rewrites matched commands to `~/.rspill/sh -c '<single-quoted>'`, so UIs like Agent Yard still render native `Read ...`, `Searched for ...`, and `... on <host>` labels.
- **One idempotent installer across 3 different hook formats**: Handles Codex (marked TOML block), Antigravity (merged `hooks.json`), and Claude Code (`settings.json` hook array) with `--dry-run` previews, automatic `.rspill.bak` backups, and `--uninstall`.
- **Deep shell & SSH unwrapping with zero remote install**: Locally strips `ssh <host> '...'` wrappers (`set -o pipefail`, `cd &&`, `env -C`, `timeout`, `bash -lc`) to classify and refine remote output without installing anything on the remote host. Safely bypasses interactive `ssh -t` and commands with stdout file redirection (`> out.json`).
- **6 domain-aware Rust builtins + declarative TOML rules**:
  - `stack_compact` — keeps assertions and in-project stack frames while folding third-party frames (`site-packages`, `node_modules`).
  - `diag_group` — groups compiler and linter diagnostics by file (`tsc`, `ruff`, `eslint`).
  - `git_diff_compact` & `git_status_compact` — preserves business source hunks while collapsing lockfiles and minified bundles.
  - `search_group` & `clip_long_lines` — groups search hits and clips only single minified lines (`> 500` chars) without touching source comments or line numbers.
- **Zero-loss `0600` spill files**: Whenever output is modified or compressed, the full raw log lands in `/tmp/rspill/runs/` (`0700` dir / `0600` files) with a 1-line retrieval footer. Small clean outputs (`<= 40` lines and `<= 3 KiB`) pass through byte-for-byte untouched. Never swallows `stderr` or non-zero exit codes, and never calls an LLM in the hot path.

---

## 7-Day Real-World Measurements

Measured on live local + SSH coding sessions on Linux x64 via `rspill stats --days 7` (**9,315 runs**, **103.94 MB → 31.58 MB**, **5.58 s total processing overhead ≈ 0.6 ms/run**):

| Rule | Runs | Raw Output | Refined Output | Saved | Spills |
| --- | ---: | ---: | ---: | ---: | ---: |
| `js-test` (`vitest`, `node --test`, `jest`) | 70 | 1.74 MB | 58.8 KB | **96.6%** | 46 |
| `typecheck-lint` (`tsc`, `ruff`, `eslint`) | 113 | 3.34 MB | 162.4 KB | **95.1%** | 35 |
| `pytest` | 221 | 2.13 MB | 515.6 KB | **75.8%** | 114 |
| `generic` (fallback / compound commands) | 5,842 | 74.10 MB | 19.54 MB | **73.6%** | 2,095 |
| `search` (`rg`, `grep`, `find`) | 969 | 8.60 MB | 2.34 MB | **72.8%** | 308 |
| `build-install` (`npm`, `cargo`, `uv`) | 20 | 10.8 KB | 3.0 KB | **72.0%** | 3 |
| `git` (`diff`, `show`, `status`, `log`) | 192 | 1.21 MB | 572.5 KB | **52.6%** | 83 |
| `read` (`sed`, `cat`, `head`) | 1,888 | 12.82 MB | 8.39 MB | **34.6%** | 789 |
| **Total** | **9,315** | **103.94 MB** | **31.58 MB** | **69.6% (~18.1M tok)** | **3,473 (37%)** |

> **Honest tradeoff**: Test runners (`75–97%`) and typecheckers (`95%`) deliver the biggest wins. File reads (`read`) are intentionally conservative (`34.6%`) to preserve code fidelity, and ~37% of runs spill to disk and append a 1-line `[rspill: ...]` footer.

---

## Install & Hook Setup

### 1. Build / install the binary (requires Rust / `cargo`)

```bash
cargo install --git https://github.com/Krual-T/agent-rspill.git
```

<details>
<summary>Or compile from a local clone into <code>~/.local/bin/rspill</code></summary>

```bash
git clone https://github.com/Krual-T/agent-rspill.git
cd agent-rspill
cargo build --release
cp target/release/rspill ~/.local/bin/rspill
```

</details>

### 2. Preview and install for your host

```bash
# Preview exact config edits (no files written)
rspill install codex --dry-run
rspill install agy --dry-run
rspill install claude --dry-run

# Apply (auto-creates .rspill.bak before editing)
rspill install codex     # or: agy / claude
```

Remove or bypass anytime:

```bash
rspill install codex --uninstall        # revert host hook
RAW=1 rspill run -- uv run pytest -v    # single-command bypass
```

---

## Everyday Commands & Custom Rules

```bash
# Wrap any command directly (works without hooks too)
rspill run -- uv run pytest -q

# Debug rules offline against a saved log
cat failure.log | rspill filter --cmd "npm run typecheck" --exit-code 2

# Inspect or override TOML rules (.rspill/rules/ > ~/.config/rspill/rules/ > built-in)
rspill rules list
rspill rules show pytest
rspill rules init            # export to ~/.config/rspill/rules/
rspill rules init --project  # export to ./.rspill/rules/

# View savings ledger & prune expired spill files
rspill stats --days 7
rspill clean --hours 24
```

<details>
<summary>Environment variables, host contracts &amp; development checks</summary>

| Variable | Default | Purpose |
| --- | --- | --- |
| `RAW` / `RSPILL_RAW` | unset | Set `1` to bypass all filtering |
| `RSPILL_MAX_BYTES` | `6656` | Soft byte budget (`6.5 KiB`) per output |
| `RSPILL_MAX_LINES` | `160` | Soft line budget per output |
| `RSPILL_KEEP_HOURS` | `24` | Retention window for `/tmp/rspill/runs/` |
| `RSPILL_SPILL_DIR` | `/tmp/rspill/runs` | Custom raw spill directory (`0600` files) |
| `RSPILL_STATE_DIR` | `~/.local/state/rspill` | Metrics ledger directory (`metrics.jsonl`) |

Exact JSON payloads for Codex, Antigravity, and Claude Code hooks live in [docs/host-contracts.md](docs/host-contracts.md).

```bash
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

</details>

---

*Part of **Krual Agent Stack**: [Agent Yard](https://github.com/Krual-T/agent-yard) · [Mneme](https://github.com/Krual-T/mneme) · **agent-rspill** · [Krual-Skills](https://github.com/Krual-T/Krual-Skills)*
