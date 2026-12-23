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

pub fn wrapped_command(command: &str, host: &str) -> String {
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
