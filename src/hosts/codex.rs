use super::{codex_response, should_wrap};
use serde_json::Value;

pub fn handle(input: &str) -> Result<String, String> {
    if input.trim().is_empty() {
        return Ok(String::new());
    }
    let value: Value = serde_json::from_str(input).map_err(|e| e.to_string())?;

    if let Some(tool_name) = value.get("tool_name").and_then(Value::as_str) {
        if tool_name != "Bash" && tool_name != "exec_command" {
            return Ok(String::new());
        }
    }

    let command = value
        .get("tool_input")
        .and_then(|v| v.get("command"))
        .and_then(Value::as_str)
        .or_else(|| value.get("command").and_then(Value::as_str));

    let Some(cmd) = command else {
        return Ok(String::new());
    };

    let is_tty = value
        .get("tool_input")
        .and_then(|v| v.get("tty"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let cwd = value.get("cwd").and_then(Value::as_str);

    if !should_wrap(cmd, is_tty, cwd) {
        return Ok(String::new());
    }

    Ok(codex_response(cmd))
}
