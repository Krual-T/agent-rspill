# agent-rspill Development Guide

1. **Repository & Branch**: standalone Rust CLI crate (`agent-rspill`, binary `rspill`), default branch `main`.
2. **Toolchain & Required Checks**:
   - Ensure `cargo` / `rustc` (stable) is on `PATH` (e.g. `export PATH="$HOME/.cargo/bin:$PATH"`).
   - Run after changing code or embedded `rules/*.toml`:
     ```bash
     cargo fmt --check
     cargo clippy --all-targets -- -D warnings
     cargo test
     cargo build --release
     ```
3. **Services & External State**: stateless local CLI; default spill directory `/tmp/rspill/runs/` (`0700` dir / `0600` files) and metrics ledger `~/.local/state/rspill/metrics.jsonl`.
4. **Layout**: single Rust crate with embedded default TOML rules under `rules/*.toml`.
5. **Hard Invariants (Respect)**:
   - Byte-for-byte passthrough on small clean outputs; never strip source comments/line numbers; never swallow `stderr` or non-zero exit codes; always spill raw output (`0600`) when modified/truncated.
   - Tests must never modify real user configs (`~/.codex/config.toml`, `~/.gemini/config/hooks.json`, `~/.claude/settings.json`) and must isolate spill/state paths via `RSPILL_SPILL_DIR` / `RSPILL_STATE_DIR`.
