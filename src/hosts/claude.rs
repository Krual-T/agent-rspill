use super::{claude_response, should_wrap};
use serde_json::Value;

pub fn handle(input: &str) -> Result<String, String> {
    if input.trim().is_empty() {
        return Ok(String::new());
    }
    let value: Value = serde_json::from_str(input).map_err(|e| e.to_string())?;

    if let Some(tool_name) = value.get("tool_name").and_then(Value::as_str) {
        if tool_name != "Bash" {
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

    let cwd = value.get("cwd").and_then(Value::as_str);
    if !should_wrap(cmd, false, cwd) {
        return Ok(String::new());
    }

    Ok(claude_response(cmd))
}
