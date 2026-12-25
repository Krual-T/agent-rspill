pub mod agy;
pub mod claude;
pub mod codex;
pub mod install;

use crate::classify::should_wrap_for_hook;
use crate::rules::load_rules;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde_json::json;
use std::path::Path;

pub fn should_wrap(command: &str, is_daemon: bool, cwd: Option<&str>) -> bool {
    let dir = cwd
        .filter(|s| !s.trim().is_empty())
        .map(Path::new)
        .map(Path::to_path_buf)
        .unwrap_or_else(|| {
            std::env::current_dir().unwrap_or_else(|_| Path::new(".").to_path_buf())
        });
    let rules = load_rules(&dir);
    should_wrap_for_hook(command, is_daemon, &rules)
}

pub const SHIM_INVOCATION: &str = "~/.rspill/sh";

/// POSIX single-quote a command string if it contains no unprintable control
/// characters (allows `\t` and `\n`; rejects NUL, `\r`, and other ASCII control bytes).
pub fn shell_single_quote(command: &str) -> Option<String> {
    if command
        .bytes()
        .any(|b| b == 0 || b == 0x7f || (b < 0x20 && !matches!(b, b'\t' | b'\n')))
    {
        return None;
    }
    let mut out = String::with_capacity(command.len() + 2);
    out.push('\'');
    for ch in command.chars() {
        if ch == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(ch);
        }
    }
    out.push('\'');
    Some(out)
}

pub fn detect_host_from_env() -> String {
    if let Ok(explicit) = std::env::var("RSPILL_HOST") {
        let trimmed = explicit.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    for key in [
        "CODEX_THREAD_ID",
        "CODEX_SANDBOX",
        "CODEX_CI",
        "CODEX_MANAGED_BY_NPM",
    ] {
        if std::env::var_os(key).is_some() {
            return "codex".to_string();
        }
    }
    for key in ["ANTIGRAVITY_AGENT", "ANTIGRAVITY_CONVERSATION_ID"] {
        if std::env::var_os(key).is_some() {
            return "agy".to_string();
        }
    }
    for key in ["CLAUDECODE", "CLAUDE_CODE_ENTRYPOINT"] {
        if std::env::var_os(key).is_some() {
            return "claude".to_string();
        }
    }
    "cli".to_string()
}

fn force_b64_wrapper() -> bool {
    std::env::var("RSPILL_USE_B64")
        .map(|v| {
            let s = v.trim().to_ascii_lowercase();
            !s.is_empty() && s != "0" && s != "false"
        })
        .unwrap_or(false)
}

pub fn wrapped_command(command: &str, host: &str) -> String {
    if !force_b64_wrapper() {
        if let Some(quoted) = shell_single_quote(command) {
            return format!("{SHIM_INVOCATION} -c {quoted}");
        }
    }
    let b64 = STANDARD.encode(command.as_bytes());
    format!("rspill run --b64 {b64} --host {host}")
}

pub fn codex_response(command: &str) -> String {
    json!({
        "hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": "allow",
            "updatedInput": {
                "command": wrapped_command(command, "codex")
            }
        }
    })
    .to_string()
}

pub fn agy_response(command: &str) -> String {
    json!({
        "decision": "allow",
        "overwrite": {
            "CommandLine": wrapped_command(command, "agy")
        }
    })
    .to_string()
}

pub fn claude_response(command: &str) -> String {
    json!({
        "hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": "allow",
            "updatedInput": {
                "command": wrapped_command(command, "claude")
            }
        }
    })
    .to_string()
}
