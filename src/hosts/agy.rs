use super::{agy_response, should_wrap};
use serde_json::Value;

pub fn handle(input: &str) -> Result<String, String> {
    if input.trim().is_empty() {
        return Ok(String::new());
    }
    let value: Value = serde_json::from_str(input).map_err(|e| e.to_string())?;

    // Antigravity PreToolUse protojson contract:
    // { "toolCall": { "id": "...", "name": "run_command", "args": { "CommandLine": "...", "IsDaemon": false } }, "cwd": "..." }
    if let Some(name) = value
        .get("toolCall")
        .and_then(|tc| tc.get("name"))
        .and_then(Value::as_str)
    {
        if name != "run_command" {
            return Ok(String::new());
        }
    }

    let args = value.get("toolCall").and_then(|tc| tc.get("args"));

    let command = args
        .and_then(|a| a.get("CommandLine"))
        .and_then(Value::as_str)
        .or_else(|| value.get("CommandLine").and_then(Value::as_str));

    let Some(cmd) = command else {
        return Ok(String::new());
    };

    let is_daemon = args
        .and_then(|a| a.get("IsDaemon"))
        .and_then(Value::as_bool)
        .or_else(|| value.get("IsDaemon").and_then(Value::as_bool))
        .unwrap_or(false);

    let cwd = value.get("cwd").and_then(Value::as_str);

    if !should_wrap(cmd, is_daemon, cwd) {
        return Ok(String::new());
    }

    Ok(agy_response(cmd))
}
