use serde_json::{json, Map, Value};
use std::fs;
use std::path::{Path, PathBuf};

const CODEX_START: &str = "# >>> rspill PreToolUse hook >>>";
const CODEX_END: &str = "# <<< rspill PreToolUse hook <<<";

fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn shim_path(home: &Path) -> PathBuf {
    home.join(".rspill/sh")
}

fn resolve_rspill_target(home: &Path) -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Ok(canon) = fs::canonicalize(&exe) {
            return canon;
        }
        return exe;
    }
    home.join(".local/bin/rspill")
}

#[cfg(unix)]
pub fn ensure_shim_at(shim: &Path, target: &Path) -> Result<bool, String> {
    if let Ok(existing_target) = fs::read_link(shim) {
        if existing_target == target && shim.exists() {
            return Ok(false);
        }
    }
    if let Some(parent) = shim.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
    }
    if fs::symlink_metadata(shim).is_ok() {
        fs::remove_file(shim).map_err(|e| format!("failed to replace {}: {e}", shim.display()))?;
    }
    std::os::unix::fs::symlink(target, shim).map_err(|e| {
        format!(
            "failed to symlink {} -> {}: {e}",
            shim.display(),
            target.display()
        )
    })?;
    Ok(true)
}

#[cfg(not(unix))]
pub fn ensure_shim_at(_shim: &Path, _target: &Path) -> Result<bool, String> {
    Err("shell shim symlink is only supported on Unix platforms".to_string())
}

pub fn ensure_default_shim() -> Result<bool, String> {
    let home = home_dir();
    let shim = shim_path(&home);
    let target = resolve_rspill_target(&home);
    ensure_shim_at(&shim, &target)
}

pub fn config_path_for(
    host: &str,
    scope: &str,
    cwd: &Path,
    home: &Path,
) -> Result<PathBuf, String> {
    match (host, scope) {
        ("codex", "project") => Ok(cwd.join(".codex/config.toml")),
        ("codex", "global") => Ok(home.join(".codex/config.toml")),
        ("agy", "project") => Ok(cwd.join(".agents/hooks.json")),
        ("agy", "global") => Ok(home.join(".gemini/config/hooks.json")),
        ("claude", "project") => Ok(cwd.join(".claude/settings.json")),
        ("claude", "global") => Ok(home.join(".claude/settings.json")),
        (h, _) if !matches!(h, "codex" | "agy" | "claude") => Err(format!("unknown host: {h}")),
        (_, s) => Err(format!("unknown scope: {s} (expected global or project)")),
    }
}

pub fn install(host: &str, scope: &str, dry_run: bool, uninstall: bool) -> Result<String, String> {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let home = home_dir();
    let path = config_path_for(host, scope, &cwd, &home)?;
    let mut msg = install_at_path(host, &path, dry_run, uninstall)?;
    if !uninstall {
        let shim = shim_path(&home);
        let target = resolve_rspill_target(&home);
        if dry_run {
            msg.push_str(&format!(
                "[dry-run:shim] {} -> {}\n",
                shim.display(),
                target.display()
            ));
        } else {
            let created = ensure_shim_at(&shim, &target)?;
            if created {
                msg.push_str(&format!(
                    "[ok:shim] {} -> {}\n",
                    shim.display(),
                    target.display()
                ));
            }
        }
    }
    Ok(msg)
}

pub fn install_at_path(
    host: &str,
    path: &Path,
    dry_run: bool,
    uninstall: bool,
) -> Result<String, String> {
    let existing = if path.exists() {
        fs::read_to_string(path).map_err(|e| format!("failed to read {}: {e}", path.display()))?
    } else {
        String::new()
    };

    let (updated, changed) = match host {
        "codex" => merge_codex_toml(&existing, uninstall)?,
        "agy" => merge_agy_json(&existing, uninstall)?,
        "claude" => merge_claude_json(&existing, uninstall)?,
        _ => return Err(format!("unknown host: {host}")),
    };

    let action = if uninstall { "uninstall" } else { "install" };
    if !changed {
        return Ok(format!(
            "[no-op] rspill hook already {} for {} ({})\n",
            if uninstall { "absent" } else { "installed" },
            host,
            path.display()
        ));
    }

    if dry_run {
        return Ok(format!(
            "[dry-run:{action}] target: {}\n--- proposed content ---\n{}\n",
            path.display(),
            updated.trim_end()
        ));
    }

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    if path.exists() {
        let bak = PathBuf::from(format!("{}.rspill.bak", path.display()));
        fs::copy(path, &bak).map_err(|e| format!("failed to backup {}: {e}", path.display()))?;
    }
    fs::write(path, &updated).map_err(|e| format!("failed to write {}: {e}", path.display()))?;
    Ok(format!(
        "[ok:{action}] updated {} (backup: {}.rspill.bak if existed)\n",
        path.display(),
        path.display()
    ))
}

fn codex_block() -> String {
    format!(
        "{CODEX_START}\n[[hooks.PreToolUse]]\nmatcher = \"^Bash$\"\n[[hooks.PreToolUse.hooks]]\ntype = \"command\"\ncommand = \"rspill hook codex\"\ntimeout = 10\n{CODEX_END}\n"
    )
}

fn strip_codex_block(existing: &str) -> (String, bool) {
    let Some(start) = existing.find(CODEX_START) else {
        return (existing.to_string(), false);
    };
    let end = existing[start..]
        .find(CODEX_END)
        .map(|off| start + off + CODEX_END.len())
        .unwrap_or(existing.len());

    let before = existing[..start].trim_end_matches('\n');
    let after = existing[end..].trim_start_matches('\n');
    let merged = match (before.is_empty(), after.is_empty()) {
        (true, true) => String::new(),
        (true, false) => format!("{after}\n"),
        (false, true) => format!("{before}\n"),
        (false, false) => format!("{before}\n\n{after}\n"),
    };
    (merged, true)
}

fn merge_codex_toml(existing: &str, uninstall: bool) -> Result<(String, bool), String> {
    if uninstall {
        return Ok(strip_codex_block(existing));
    }
    if existing.contains("rspill hook codex") {
        return Ok((existing.to_string(), false));
    }
    let block = codex_block();
    let trimmed = existing.trim_end();
    let updated = if trimmed.is_empty() {
        block
    } else {
        format!("{trimmed}\n\n{block}")
    };
    // Validate resulting TOML parses cleanly before writing.
    toml::from_str::<toml::Value>(&updated)
        .map_err(|e| format!("merged Codex TOML failed validation: {e}"))?;
    Ok((updated, true))
}

fn merge_agy_json(existing: &str, uninstall: bool) -> Result<(String, bool), String> {
    let mut root: Value = if existing.trim().is_empty() {
        Value::Object(Map::new())
    } else {
        serde_json::from_str(existing)
            .map_err(|e| format!("existing AGY hooks.json is invalid JSON: {e}"))?
    };

    let obj = root
        .as_object_mut()
        .ok_or_else(|| "AGY hooks.json root must be a JSON object".to_string())?;

    if uninstall {
        let removed = obj.remove("rspill").is_some();
        let text = format!(
            "{}\n",
            serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?
        );
        return Ok((text, removed));
    }

    let entry = json!({
        "PreToolUse": [
            {
                "matcher": "run_command",
                "hooks": [
                    {
                        "type": "command",
                        "command": "rspill hook agy",
                        "timeout": 10
                    }
                ]
            }
        ]
    });

    if obj.get("rspill") == Some(&entry) {
        return Ok((existing.to_string(), false));
    }
    obj.insert("rspill".to_string(), entry);
    let text = format!(
        "{}\n",
        serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?
    );
    Ok((text, true))
}

fn is_claude_rspill_group(group: &Value) -> bool {
    group
        .get("hooks")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter().any(|h| {
                h.get("command")
                    .and_then(Value::as_str)
                    .map(|c| c.contains("rspill hook claude"))
                    .unwrap_or(false)
            })
        })
        .unwrap_or(false)
}

fn merge_claude_json(existing: &str, uninstall: bool) -> Result<(String, bool), String> {
    let mut root: Value = if existing.trim().is_empty() {
        Value::Object(Map::new())
    } else {
        serde_json::from_str(existing)
            .map_err(|e| format!("existing Claude settings.json is invalid JSON: {e}"))?
    };

    let obj = root
        .as_object_mut()
        .ok_or_else(|| "Claude settings.json root must be a JSON object".to_string())?;

    if uninstall {
        let mut changed = false;
        if let Some(pre) = obj
            .get_mut("hooks")
            .and_then(Value::as_object_mut)
            .and_then(|h| h.get_mut("PreToolUse"))
            .and_then(Value::as_array_mut)
        {
            let before = pre.len();
            pre.retain(|g| !is_claude_rspill_group(g));
            changed = pre.len() != before;
        }
        let text = format!(
            "{}\n",
            serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?
        );
        return Ok((text, changed));
    }

    let hooks = obj
        .entry("hooks")
        .or_insert_with(|| Value::Object(Map::new()))
        .as_object_mut()
        .ok_or_else(|| "`hooks` in Claude settings.json must be a JSON object".to_string())?;

    let pre = hooks
        .entry("PreToolUse")
        .or_insert_with(|| Value::Array(Vec::new()))
        .as_array_mut()
        .ok_or_else(|| "`hooks.PreToolUse` in Claude settings.json must be an array".to_string())?;

    if pre.iter().any(is_claude_rspill_group) {
        return Ok((existing.to_string(), false));
    }

    pre.push(json!({
        "matcher": "Bash",
        "hooks": [
            {
                "type": "command",
                "command": "rspill hook claude",
                "timeout": 10
            }
        ]
    }));

    let text = format!(
        "{}\n",
        serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?
    );
    Ok((text, true))
}
