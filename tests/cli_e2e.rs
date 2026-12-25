use base64::{engine::general_purpose::STANDARD, Engine as _};
use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};

fn rspill_bin() -> &'static str {
    env!("CARGO_BIN_EXE_rspill")
}

#[test]
fn cli_run_preserves_exit_code_stderr_and_records_metrics() {
    let base = std::env::temp_dir().join(format!("rspill-e2e-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let spill_dir = base.join("runs");
    let state_dir = base.join("state");

    // Non-zero exit code + stderr preservation
    let cmd = "printf 'out-line\\n'; printf 'err-detail\\n' >&2; exit 7";
    let b64 = STANDARD.encode(cmd.as_bytes());
    let out = Command::new(rspill_bin())
        .args(["run", "--b64", &b64, "--host", "codex"])
        .env("RSPILL_SPILL_DIR", &spill_dir)
        .env("RSPILL_STATE_DIR", &state_dir)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(7));
    assert!(String::from_utf8_lossy(&out.stdout).contains("out-line"));
    assert!(String::from_utf8_lossy(&out.stderr).contains("err-detail"));

    // Exit 0 MUST NOT swallow stderr warnings!
    let out_warn = Command::new(rspill_bin())
        .args([
            "run",
            "--",
            "printf 'ok-line\\n'; printf 'warning: keep me\\n' >&2",
        ])
        .env("RSPILL_SPILL_DIR", &spill_dir)
        .env("RSPILL_STATE_DIR", &state_dir)
        .output()
        .unwrap();
    assert_eq!(out_warn.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out_warn.stdout), "ok-line\n");
    assert_eq!(
        String::from_utf8_lossy(&out_warn.stderr),
        "warning: keep me\n"
    );

    // `rspill stats --json` reports recorded metrics
    let stats_out = Command::new(rspill_bin())
        .args(["stats", "--json"])
        .env("RSPILL_STATE_DIR", &state_dir)
        .output()
        .unwrap();
    assert!(stats_out.status.success());
    let stats_json: serde_json::Value = serde_json::from_slice(&stats_out.stdout).unwrap();
    assert_eq!(stats_json["runs"], 2);

    // `RAW=1` bypass on `filter`
    let mut child = Command::new(rspill_bin())
        .args(["filter", "--cmd", "pytest -q", "--exit-code", "0"])
        .env("RAW", "1")
        .env("RSPILL_SPILL_DIR", &spill_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let sample = include_bytes!("fixtures/pytest_pass.txt");
    child.stdin.as_mut().unwrap().write_all(sample).unwrap();
    let raw_out = child.wait_with_output().unwrap();
    assert_eq!(raw_out.stdout, sample);

    // `rspill rules list` and `show`
    let rules_out = Command::new(rspill_bin())
        .args(["rules", "list"])
        .output()
        .unwrap();
    assert!(rules_out.status.success());
    let rules_text = String::from_utf8_lossy(&rules_out.stdout);
    assert!(rules_text.contains("pytest"));
    assert!(rules_text.contains("typecheck-lint"));
    assert!(rules_text.contains("search"));
    assert!(rules_text.contains("git"));

    // `rspill clean --hours 0` cleans created spill files
    let clean_out = Command::new(rspill_bin())
        .args(["clean", "--hours", "0"])
        .env("RSPILL_SPILL_DIR", &spill_dir)
        .output()
        .unwrap();
    assert!(clean_out.status.success());

    let _ = fs::remove_dir_all(&base);
}

#[cfg(unix)]
#[test]
fn multicall_shell_shim_executes_quoted_commands_and_detects_host() {
    let base = std::env::temp_dir().join(format!("rspill-shim-e2e-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let spill_dir = base.join("runs");
    let state_dir = base.join("state");
    let shim_dir = base.join(".rspill");
    fs::create_dir_all(&shim_dir).unwrap();
    let shim = shim_dir.join("sh");
    std::os::unix::fs::symlink(rspill_bin(), &shim).unwrap();

    // Run through /bin/bash -c with single-quoted inner quotes just like Codex/Yard does
    let inner = r#"printf 'hello '\''world'\''\n'; printf 'err-note\n' >&2; exit 5"#;
    let quoted = agent_rspill::hosts::shell_single_quote(inner).unwrap();
    let outer = format!("{} -c {quoted}", shim.display());
    let out = Command::new("/bin/bash")
        .args(["-c", &outer])
        .env("CODEX_THREAD_ID", "thread-test-123")
        .env_remove("RSPILL_HOST")
        .env_remove("ANTIGRAVITY_AGENT")
        .env_remove("ANTIGRAVITY_CONVERSATION_ID")
        .env_remove("CLAUDECODE")
        .env("RSPILL_SPILL_DIR", &spill_dir)
        .env("RSPILL_STATE_DIR", &state_dir)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(5));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "hello 'world'\n");
    assert_eq!(String::from_utf8_lossy(&out.stderr), "err-note\n");

    // Verify metrics attributed host = codex from env
    let stats_out = Command::new(rspill_bin())
        .args(["stats", "--json"])
        .env("RSPILL_STATE_DIR", &state_dir)
        .output()
        .unwrap();
    assert!(stats_out.status.success());
    let stats_json: serde_json::Value = serde_json::from_slice(&stats_out.stdout).unwrap();
    assert_eq!(stats_json["runs"], 1);
    assert_eq!(stats_json["by_host"]["codex"]["runs"], 1);

    // Also verify `rspill run -c <cmd>` works directly
    let direct = Command::new(rspill_bin())
        .args(["run", "-c", "printf 'direct-c\\n'"])
        .env("RSPILL_SPILL_DIR", &spill_dir)
        .env("RSPILL_STATE_DIR", &state_dir)
        .output()
        .unwrap();
    assert!(direct.status.success());
    assert_eq!(String::from_utf8_lossy(&direct.stdout), "direct-c\n");

    let _ = fs::remove_dir_all(&base);
}
