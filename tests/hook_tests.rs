use agent_rspill::hosts::{agy, claude, codex, install, shell_single_quote, wrapped_command};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde_json::Value;
use std::fs;

fn decode_wrapped_shim(wrapped: &str) -> String {
    let rest = wrapped
        .strip_prefix("~/.rspill/sh -c ")
        .unwrap_or_else(|| panic!("expected shim prefix, got: {wrapped}"));
    assert!(rest.starts_with('\'') && rest.ends_with('\''));
    rest[1..rest.len() - 1].replace("'\\''", "'")
}

fn decode_wrapped_b64(wrapped: &str) -> String {
    let mut parts = wrapped.split_whitespace();
    assert_eq!(parts.next(), Some("rspill"));
    assert_eq!(parts.next(), Some("run"));
    assert_eq!(parts.next(), Some("--b64"));
    let b64 = parts.next().expect("missing b64");
    String::from_utf8(STANDARD.decode(b64).unwrap()).unwrap()
}

#[test]
fn codex_hook_contract_and_bypass_rules() {
    let payload =
        r#"{"tool_name":"Bash","tool_input":{"command":"uv run pytest -q"},"cwd":"/tmp"}"#;
    let out = codex::handle(payload).unwrap();
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["hookSpecificOutput"]["hookEventName"], "PreToolUse");
    assert_eq!(v["hookSpecificOutput"]["permissionDecision"], "allow");
    let cmd = v["hookSpecificOutput"]["updatedInput"]["command"]
        .as_str()
        .unwrap();
    assert_eq!(cmd, "~/.rspill/sh -c 'uv run pytest -q'");
    assert_eq!(decode_wrapped_shim(cmd), "uv run pytest -q");

    // Bypass cases must produce EMPTY stdout (never unsupported permissionDecision:allow without updatedInput)
    for bypass_cmd in [
        "git commit -m 'msg'",
        "mkdir -p /tmp/x",
        "ssh devbox",
        "ssh -tt devbox 'bash'",
        "git diff > /tmp/d.patch",
        "pytest | tee out.log",
        "RAW=1 pytest -q",
        "tail -f app.log",
        "rspill stats",
        "~/.rspill/sh -c 'uv run pytest -q'",
    ] {
        let p = serde_json::json!({"tool_name":"Bash","tool_input":{"command": bypass_cmd}})
            .to_string();
        assert_eq!(
            codex::handle(&p).unwrap(),
            "",
            "expected bypass for `{bypass_cmd}`"
        );
    }

    // TTY exec_command bypass
    let tty_payload = r#"{"tool_name":"Bash","tool_input":{"command":"pytest","tty":true}}"#;
    assert_eq!(codex::handle(tty_payload).unwrap(), "");
}

#[test]
fn agy_hook_reads_protojson_tool_call_and_respects_is_daemon() {
    let payload = r#"{
        "conversationId": "conv-1",
        "hookEventName": "PreToolUse",
        "cwd": "/tmp",
        "toolCall": {
            "id": "toolu_01",
            "name": "run_command",
            "args": {
                "CommandLine": "ssh devbox 'cd /srv/app && npm run typecheck'",
                "IsDaemon": false
            }
        }
    }"#;
    let out = agy::handle(payload).unwrap();
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["decision"], "allow");
    let cmd = v["overwrite"]["CommandLine"].as_str().unwrap();
    assert_eq!(
        cmd,
        "~/.rspill/sh -c 'ssh devbox '\\''cd /srv/app && npm run typecheck'\\'''"
    );
    assert_eq!(
        decode_wrapped_shim(cmd),
        "ssh devbox 'cd /srv/app && npm run typecheck'"
    );

    // IsDaemon=true MUST bypass!
    let daemon_payload = r#"{
        "toolCall": {
            "name": "run_command",
            "args": {
                "CommandLine": "npm run build",
                "IsDaemon": true
            }
        }
    }"#;
    assert_eq!(agy::handle(daemon_payload).unwrap(), "");

    // Non-run_command tools MUST bypass!
    let other_tool = r#"{"toolCall":{"name":"read_file","args":{"Path":"/etc/hosts"}}}"#;
    assert_eq!(agy::handle(other_tool).unwrap(), "");
}

#[test]
fn claude_hook_contract() {
    let payload = r#"{"tool_name":"Bash","tool_input":{"command":"rg -n foo src/"}}"#;
    let out = claude::handle(payload).unwrap();
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["hookSpecificOutput"]["hookEventName"], "PreToolUse");
    assert_eq!(v["hookSpecificOutput"]["permissionDecision"], "allow");
    let cmd = v["hookSpecificOutput"]["updatedInput"]["command"]
        .as_str()
        .unwrap();
    assert_eq!(cmd, "~/.rspill/sh -c 'rg -n foo src/'");
    assert_eq!(decode_wrapped_shim(cmd), "rg -n foo src/");
}

#[test]
fn shell_quoting_and_control_char_b64_fallback() {
    assert_eq!(
        shell_single_quote("echo 'a' && rg -n \"$FOO\"").as_deref(),
        Some("'echo '\\''a'\\'' && rg -n \"$FOO\"'")
    );
    // Multiline and tab stay readable
    assert!(shell_single_quote("python3 -c '\nprint(1)\n'").is_some());
    // Carriage return / control chars safely fall back to --b64
    assert!(shell_single_quote("echo hi\r\n").is_none());
    let fallback = wrapped_command("pytest\r-q", "codex");
    assert_eq!(decode_wrapped_b64(&fallback), "pytest\r-q");
    assert!(fallback.ends_with("--host codex"));
}

#[cfg(unix)]
#[test]
fn shim_symlink_creation_is_idempotent() {
    let base = std::env::temp_dir().join(format!("rspill-shim-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).unwrap();
    let target = base.join("fake-rspill");
    fs::write(&target, b"#!/bin/sh\n").unwrap();
    let shim = base.join(".rspill/sh");

    assert!(install::ensure_shim_at(&shim, &target).unwrap());
    assert_eq!(fs::read_link(&shim).unwrap(), target);
    // Second call is a no-op
    assert!(!install::ensure_shim_at(&shim, &target).unwrap());

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn installer_merges_and_uninstalls_idempotently_preserving_existing_config() {
    let base = std::env::temp_dir().join(format!("rspill-install-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).unwrap();

    // 1. Codex TOML merge + idempotent + uninstall
    let codex_cfg = base.join("config.toml");
    fs::write(
        &codex_cfg,
        "model = \"gpt-6.1-sol\"\ntool_output_token_limit = 2000\n",
    )
    .unwrap();
    let dry = install::install_at_path("codex", &codex_cfg, true, false).unwrap();
    assert!(dry.contains("[dry-run:install]"));
    assert!(dry.contains("tool_output_token_limit = 2000"));
    assert!(dry.contains("rspill hook codex"));

    install::install_at_path("codex", &codex_cfg, false, false).unwrap();
    let after = fs::read_to_string(&codex_cfg).unwrap();
    assert!(after.contains("model = \"gpt-6.1-sol\""));
    assert!(after.contains("rspill hook codex"));
    assert!(base.join("config.toml.rspill.bak").exists());

    // Re-running install is a no-op
    let noop = install::install_at_path("codex", &codex_cfg, false, false).unwrap();
    assert!(noop.contains("[no-op]"));

    // Uninstall restores clean config without touching user keys
    install::install_at_path("codex", &codex_cfg, false, true).unwrap();
    let removed = fs::read_to_string(&codex_cfg).unwrap();
    assert!(removed.contains("model = \"gpt-6.1-sol\""));
    assert!(!removed.contains("rspill hook codex"));

    // 2. AGY hooks.json merge + uninstall preserves existing hooks
    let agy_cfg = base.join("hooks.json");
    fs::write(&agy_cfg, r#"{"existing-hook":{"Stop":[]}}"#).unwrap();
    install::install_at_path("agy", &agy_cfg, false, false).unwrap();
    let agy_v: Value = serde_json::from_str(&fs::read_to_string(&agy_cfg).unwrap()).unwrap();
    assert!(agy_v.get("existing-hook").is_some());
    assert_eq!(agy_v["rspill"]["PreToolUse"][0]["matcher"], "run_command");
    install::install_at_path("agy", &agy_cfg, false, true).unwrap();
    let agy_after: Value = serde_json::from_str(&fs::read_to_string(&agy_cfg).unwrap()).unwrap();
    assert!(agy_after.get("existing-hook").is_some());
    assert!(agy_after.get("rspill").is_none());

    // 3. Claude settings.json merge + uninstall preserves other settings and hooks
    let claude_cfg = base.join("settings.json");
    fs::write(
        &claude_cfg,
        r#"{"theme":"dark","hooks":{"PreToolUse":[{"matcher":"Edit","hooks":[{"type":"command","command":"echo hi"}]}]}}"#,
    )
    .unwrap();
    install::install_at_path("claude", &claude_cfg, false, false).unwrap();
    let cl_v: Value = serde_json::from_str(&fs::read_to_string(&claude_cfg).unwrap()).unwrap();
    assert_eq!(cl_v["theme"], "dark");
    assert_eq!(cl_v["hooks"]["PreToolUse"].as_array().unwrap().len(), 2);
    install::install_at_path("claude", &claude_cfg, false, true).unwrap();
    let cl_after: Value = serde_json::from_str(&fs::read_to_string(&claude_cfg).unwrap()).unwrap();
    assert_eq!(cl_after["theme"], "dark");
    assert_eq!(cl_after["hooks"]["PreToolUse"].as_array().unwrap().len(), 1);

    let _ = fs::remove_dir_all(&base);
}
