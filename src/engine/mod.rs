mod budget;
mod builtins;
mod clean;

use crate::config::{env_raw_bypass, Config};
use crate::rules::CompiledRule;
use crate::spill;
pub use clean::clean_text;
use regex::Regex;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct FilterResult {
    pub output: String,
    pub changed: bool,
    pub spill_path: Option<String>,
    pub original_bytes: usize,
    pub output_bytes: usize,
    pub elapsed: Duration,
}

pub fn filter(input: &[u8], exit_code: i32, rule: &CompiledRule) -> FilterResult {
    let cfg = Config::from_env();
    filter_with_config(input, exit_code, rule, &cfg)
}

pub fn filter_with_config(
    input: &[u8],
    exit_code: i32,
    rule: &CompiledRule,
    cfg: &Config,
) -> FilterResult {
    let start = Instant::now();
    let original = String::from_utf8_lossy(input).to_string();

    if env_raw_bypass() || input.is_empty() {
        return FilterResult {
            output: original,
            changed: false,
            spill_path: None,
            original_bytes: input.len(),
            output_bytes: input.len(),
            elapsed: start.elapsed(),
        };
    }

    // Fast-path passthrough: exact raw bytes untouched when output is small, successful,
    // has no ultra-long single lines (>500 chars), and has no bare `\r` progress spam.
    let raw_lines: Vec<&str> = original.lines().collect();
    let has_long_line = raw_lines.iter().any(|l| l.chars().count() > 500);
    let has_cr_progress = original.replace("\r\n", "\n").contains('\r');
    let fast_pass = exit_code == 0
        && raw_lines.len() <= rule.rule.passthrough_below_lines
        && input.len() <= rule.rule.passthrough_below_bytes
        && !has_long_line
        && !has_cr_progress;

    if fast_pass {
        return FilterResult {
            output: original,
            changed: false,
            spill_path: None,
            original_bytes: input.len(),
            output_bytes: input.len(),
            elapsed: start.elapsed(),
        };
    }

    let mut text = if rule.rule.strip_ansi || rule.rule.collapse_cr || rule.rule.dedup_consecutive {
        clean_text(
            &original,
            rule.rule.strip_ansi,
            rule.rule.collapse_cr,
            rule.rule.dedup_consecutive,
        )
    } else {
        original.clone()
    };

    let branch = if exit_code == 0 {
        &rule.rule.on_success
    } else {
        &rule.rule.on_failure
    };

    // Apply branch `skip` regexes first.
    if !branch.skip.is_empty() {
        let skips: Vec<Regex> = branch
            .skip
            .iter()
            .filter_map(|p| Regex::new(p).ok())
            .collect();
        if !skips.is_empty() {
            let kept: Vec<&str> = text
                .lines()
                .filter(|line| !skips.iter().any(|re| re.is_match(line)))
                .collect();
            text = kept.join("\n");
        }
    }

    // Apply optional structured built-in stage.
    text = builtins::apply(&text, rule.rule.builtin.as_deref(), exit_code);

    // Apply branch `keep` / `head` / `tail` selection on success (or explicit head/tail on failure).
    if exit_code == 0 && !branch.keep.is_empty() {
        let keeps: Vec<Regex> = branch
            .keep
            .iter()
            .filter_map(|p| Regex::new(p).ok())
            .collect();
        if !keeps.is_empty() {
            let all_lines: Vec<&str> = text.lines().collect();
            let mut selected: Vec<String> = all_lines
                .iter()
                .filter(|line| keeps.iter().any(|re| re.is_match(line)))
                .map(|l| (*l).to_string())
                .collect();
            if selected.is_empty() && branch.tail > 0 {
                let start_idx = all_lines.len().saturating_sub(branch.tail);
                selected.extend(all_lines[start_idx..].iter().map(|l| (*l).to_string()));
            }
            text = selected.join("\n");
        }
    } else if branch.head > 0 || branch.tail > 0 {
        let all_lines: Vec<&str> = text.lines().collect();
        let total = all_lines.len();
        if branch.head > 0 && branch.tail > 0 && total > branch.head + branch.tail {
            let mut out: Vec<&str> = Vec::new();
            out.extend_from_slice(&all_lines[..branch.head]);
            out.push("... [rspill: middle lines omitted] ...");
            out.extend_from_slice(&all_lines[total - branch.tail..]);
            text = out.join("\n");
        } else if branch.head > 0 && total > branch.head {
            text = all_lines[..branch.head].join("\n");
        } else if branch.tail > 0 && total > branch.tail {
            text = all_lines[total - branch.tail..].join("\n");
        }
    }

    if exit_code == 0 && text.trim().is_empty() {
        if let Some(ref fallback) = branch.fallback_output {
            text = fallback.clone();
        }
    }

    if original.ends_with('\n') && !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }

    let max_lines = if branch.max_lines == 0 {
        cfg.max_lines
    } else {
        branch.max_lines.min(cfg.max_lines)
    };
    let hard_max_bytes = if branch.max_bytes == 0 {
        cfg.max_bytes
    } else {
        branch.max_bytes.min(cfg.max_bytes)
    };

    // Reserve headroom for the 1-line spill footer when budgeting.
    let footer_reserve = 140usize;
    let body_byte_budget = hard_max_bytes.saturating_sub(footer_reserve).max(256);

    let (bounded, truncated) = if text.len() > hard_max_bytes || text.lines().count() > max_lines {
        budget::bound(&text, max_lines, body_byte_budget)
    } else {
        (text, false)
    };
    text = bounded;

    let changed = truncated || text.as_bytes() != input;
    let should_spill = match rule.rule.spill.as_str() {
        "always" => true,
        "on_failure" => exit_code != 0,
        "never" => false,
        _ => changed, // "on_change"
    };

    let mut spill_path = None;
    if should_spill {
        if let Ok(path) = spill::spill_bytes(input, cfg) {
            let trimmed_body = text.trim_end_matches('\n');
            let out_line_count = if trimmed_body.is_empty() {
                0
            } else {
                trimmed_body.lines().count()
            };
            let suffix = format!(
                "\n[rspill: {} lines ({}) -> {} lines; full output: {}]\n",
                raw_lines.len(),
                human_bytes(input.len()),
                out_line_count,
                path.display()
            );

            let mut final_body = trimmed_body.to_string();
            if final_body.len() + suffix.len() > cfg.max_bytes {
                let avail = cfg.max_bytes.saturating_sub(suffix.len()).max(128);
                let (rebound, _) = budget::bound(&final_body, max_lines, avail);
                final_body = rebound.trim_end_matches('\n').to_string();
            }
            text = format!("{final_body}{suffix}");
            spill_path = Some(path.display().to_string());
        }
    }

    FilterResult {
        output_bytes: text.len(),
        output: text,
        changed,
        spill_path,
        original_bytes: input.len(),
        elapsed: start.elapsed(),
    }
}

fn human_bytes(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    } else {
        format!("{:.2} MiB", bytes as f64 / (1024.0 * 1024.0))
    }
}
