use crate::config::env_raw_bypass;
use crate::rules::{select_rule, CompiledRule};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Classification {
    pub original: String,
    /// Full normalized command with wrappers (`ssh`, `set`, `cd`, `env -C`, `timeout`, `bash -lc`)
    /// stripped and executable directory path normalized (e.g. `"$repo/.venv/bin/pytest" -q` -> `pytest -q`).
    pub normalized: String,
    /// First token (basename) of the normalized command.
    pub command: String,
    /// True when the command is a multi-statement batch or heredoc and must fall back to `generic`.
    pub force_generic: bool,
    /// True when the command must never be wrapped/modified (e.g. RAW=1, bare ssh, ssh -t/-tt).
    pub bypass: bool,
    /// True when the outer invocation is an `ssh` call.
    pub is_ssh: bool,
}

const SSH_ARG_FLAGS: &[&str] = &[
    "-B", "-b", "-c", "-D", "-E", "-e", "-F", "-I", "-i", "-J", "-L", "-l", "-m", "-O", "-o", "-p",
    "-Q", "-R", "-S", "-W", "-w",
];

const INTERACTIVE_BINS: &[&str] = &[
    "vim", "vi", "nvim", "nano", "emacs", "less", "more", "top", "htop", "btop", "watch", "tmux",
    "screen", "man", "fzf",
];

const SHORT_MUTATION_BINS: &[&str] = &[
    "mkdir", "rmdir", "rm", "mv", "cp", "touch", "chmod", "chown", "chgrp", "ln", "cd", "pwd",
    "echo", "printf", "export", "unset", "true", "false", "sleep", "kill", "pkill",
];

const HIGH_OUTPUT_GENERIC_BINS: &[&str] = &[
    "python",
    "python3",
    "node",
    "ls",
    "find",
    "docker",
    "kubectl",
    "alembic",
    "make",
    "just",
    "curl",
    "journalctl",
    "systemctl",
    "strings",
    "wc",
    "du",
    "df",
    "ps",
    "ss",
    "lsof",
    "npm",
    "pnpm",
    "yarn",
    "uv",
    "pip",
    "pip3",
    "cargo",
];

pub fn classify_command(input: &str) -> Classification {
    let original = input.to_string();
    let trimmed = input.trim();
    if trimmed.is_empty() || env_raw_bypass() || has_inline_raw_bypass(trimmed) {
        return Classification {
            original,
            normalized: trimmed.to_string(),
            command: String::new(),
            force_generic: true,
            bypass: true,
            is_ssh: false,
        };
    }

    let outer = strip_outer_wrappers(trimmed);
    let toks = shell_words(&outer);
    let first_bin = toks
        .first()
        .map(|s| basename(s))
        .unwrap_or_default()
        .to_string();

    if first_bin == "ssh" {
        return classify_ssh(original, &outer, &toks);
    }

    let (normalized, force_generic) = normalize_inner(&outer);
    let command = first_token_basename(&normalized);
    Classification {
        original,
        normalized,
        command,
        force_generic,
        bypass: false,
        is_ssh: false,
    }
}

fn classify_ssh(original: String, outer: &str, toks: &[String]) -> Classification {
    let mut i = 1;
    let mut force_tty = false;
    while i < toks.len() {
        let t = &toks[i];
        if t == "--" {
            i += 1;
            break;
        }
        if t.starts_with('-') && t.len() > 1 {
            if t == "-t"
                || t == "-tt"
                || (t.starts_with('-')
                    && !t.starts_with("--")
                    && t.contains('t')
                    && !SSH_ARG_FLAGS.contains(&t.as_str()))
            {
                force_tty = true;
            }
            if SSH_ARG_FLAGS.contains(&t.as_str()) {
                i += 2;
            } else {
                i += 1;
            }
        } else {
            break;
        }
    }

    // Bare `ssh host` (no remote command) or forced TTY (`-t` / `-tt`)
    if force_tty || i + 1 >= toks.len() {
        return Classification {
            original,
            normalized: outer.to_string(),
            command: "ssh".to_string(),
            force_generic: true,
            bypass: true,
            is_ssh: true,
        };
    }

    let remote = toks[i + 1..].join(" ");
    if remote.trim().is_empty() {
        return Classification {
            original,
            normalized: outer.to_string(),
            command: "ssh".to_string(),
            force_generic: true,
            bypass: true,
            is_ssh: true,
        };
    }

    let (normalized, force_generic) = normalize_inner(&remote);
    let command = first_token_basename(&normalized);
    Classification {
        original,
        normalized,
        command,
        force_generic,
        bypass: false,
        is_ssh: true,
    }
}

fn has_inline_raw_bypass(cmd: &str) -> bool {
    let toks = shell_words(cmd);
    for tok in toks.iter().take(4) {
        if let Some(val) = tok
            .strip_prefix("RAW=")
            .or_else(|| tok.strip_prefix("RSPILL_RAW="))
        {
            let v = val.trim().to_ascii_lowercase();
            if !v.is_empty() && v != "0" && v != "false" {
                return true;
            }
        } else if !tok.contains('=') && tok != "env" {
            break;
        }
    }
    false
}

/// Strip leading `timeout <dur>` / `env ...` outside `ssh` so `timeout 30 ssh host '...'` works.
fn strip_outer_wrappers(s: &str) -> String {
    let mut cur = s.trim().to_string();
    loop {
        let next = strip_single_prefix(&cur);
        if next == cur {
            break;
        }
        cur = next;
    }
    cur
}

fn strip_single_prefix(s: &str) -> String {
    let trimmed = s.trim();
    if let Some(rest) = strip_timeout_prefix(trimmed) {
        return rest;
    }
    if let Some(rest) = strip_env_prefix(trimmed) {
        return rest;
    }
    trimmed.to_string()
}

/// Normalize a command string (either local or unwrapped from `ssh`):
/// strips setup statements (`set -o pipefail`, `var=...`, `cd ... &&`, `env -C ...`, `timeout ...`,
/// `bash -lc '...'`), normalizes path-prefixed executables (`"$repo/.venv/bin/pytest"` -> `pytest`),
/// and marks multi-statement batches or heredocs as `force_generic = true`.
fn normalize_inner(raw: &str) -> (String, bool) {
    let mut s = raw.trim().to_string();
    if s.contains("<<") {
        return (s, true);
    }

    // Unwrap outer `bash -lc '...'` / `sh -c '...'` up to 3 levels.
    for _ in 0..3 {
        let statements = split_top_level_statements(&s);
        let mut remaining: Vec<String> = Vec::new();
        for stmt in statements {
            let st = stmt.trim();
            if st.is_empty() || is_setup_statement(st) {
                continue;
            }
            remaining.push(st.to_string());
        }

        if remaining.is_empty() {
            return (s, true);
        }
        if remaining.len() > 1 {
            // Multiple substantive statements (e.g. `printf "BACKEND"; git ...; printf "FRONTEND"; git ...`)
            return (remaining.join("; "), true);
        }

        let single = strip_leading_command_wrappers(&remaining[0]);
        if let Some(unwrapped) = unwrap_subshell(&single) {
            s = unwrapped;
            if s.contains("<<") {
                return (s, true);
            }
            continue;
        }
        s = single;
        break;
    }

    // Inspect pipelines within the single remaining statement.
    let pipe_stages = split_top_level_pipes(&s);
    if pipe_stages.len() > 1 {
        let first = strip_leading_command_wrappers(&pipe_stages[0]);
        let last = strip_leading_command_wrappers(pipe_stages.last().unwrap_or(&pipe_stages[0]));
        let first_bin = first_token_basename(&first);
        let last_bin = first_token_basename(&last);

        // Common single-intent read/search pipelines like `nl -ba file | sed -n "1,120p"` or `rg -n foo | head -n 40`
        if matches!(first_bin.as_str(), "nl" | "cat" | "sed" | "head" | "tail")
            && matches!(last_bin.as_str(), "sed" | "head" | "tail" | "nl" | "cat")
        {
            return (normalize_executable_prefix(&first), false);
        }
        if matches!(first_bin.as_str(), "rg" | "grep")
            && matches!(last_bin.as_str(), "head" | "tail" | "sort" | "uniq" | "cut")
        {
            return (normalize_executable_prefix(&first), false);
        }
        // Any other pipeline: keep generic unless primary is obviously a single formatter
        return (normalize_executable_prefix(&first), true);
    }

    let normalized = normalize_executable_prefix(&s);
    let first_bin = first_token_basename(&normalized);
    if matches!(first_bin.as_str(), "printf" | "echo") {
        return (normalized, true);
    }
    (normalized, false)
}

fn is_setup_statement(stmt: &str) -> bool {
    let t = stmt.trim();
    if t.starts_with("set ") || t == "set" {
        return true;
    }
    if t.starts_with("cd ") || t == "cd" {
        return true;
    }
    if t.starts_with("export ") || t.starts_with("unset ") || t.starts_with("umask ") {
        return true;
    }
    if t.starts_with("source ") || t.starts_with(". ") {
        return true;
    }
    // Pure shell variable assignment `repo=/path/to/dir` or `FOO="bar"` (no command after it)
    let toks = shell_words(t);
    !toks.is_empty() && toks.iter().all(|tok| is_env_assignment(tok))
}

fn is_env_assignment(tok: &str) -> bool {
    let Some((name, _)) = tok.split_once('=') else {
        return false;
    };
    !name.is_empty()
        && name
            .chars()
            .next()
            .map(|c| c.is_ascii_alphabetic() || c == '_')
            .unwrap_or(false)
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn strip_leading_command_wrappers(s: &str) -> String {
    let mut cur = s.trim().to_string();
    loop {
        let next = if let Some(r) = strip_env_prefix(&cur) {
            r
        } else if let Some(r) = strip_timeout_prefix(&cur) {
            r
        } else if let Some(r) = strip_leading_env_assignments(&cur) {
            r
        } else {
            break;
        };
        if next == cur {
            break;
        }
        cur = next;
    }
    cur
}

fn strip_leading_env_assignments(s: &str) -> Option<String> {
    let spans = shell_word_spans(s);
    let mut idx = 0;
    while idx < spans.len() && is_env_assignment(&spans[idx].2) {
        idx += 1;
    }
    if idx == 0 || idx >= spans.len() {
        return None;
    }
    Some(s[spans[idx].0..].trim().to_string())
}

fn strip_env_prefix(s: &str) -> Option<String> {
    let spans = shell_word_spans(s);
    if spans.is_empty() || basename(&spans[0].2) != "env" {
        return None;
    }
    let mut idx = 1;
    while idx < spans.len() {
        let tok = &spans[idx].2;
        if tok == "--" {
            idx += 1;
            break;
        }
        if tok == "-C" || tok == "-u" || tok == "--chdir" || tok == "--unset" {
            idx += 2;
            continue;
        }
        if tok.starts_with('-') || is_env_assignment(tok) {
            idx += 1;
            continue;
        }
        break;
    }
    if idx >= spans.len() {
        return None;
    }
    Some(s[spans[idx].0..].trim().to_string())
}

fn strip_timeout_prefix(s: &str) -> Option<String> {
    let spans = shell_word_spans(s);
    if spans.is_empty() || basename(&spans[0].2) != "timeout" {
        return None;
    }
    let mut idx = 1;
    while idx < spans.len() {
        let tok = &spans[idx].2;
        if tok == "-s" || tok == "-k" || tok == "--signal" || tok == "--kill-after" {
            idx += 2;
            continue;
        }
        if tok.starts_with('-') {
            idx += 1;
            continue;
        }
        // Skip the duration positional argument
        idx += 1;
        break;
    }
    if idx >= spans.len() {
        return None;
    }
    Some(s[spans[idx].0..].trim().to_string())
}

fn unwrap_subshell(s: &str) -> Option<String> {
    let spans = shell_word_spans(s);
    if spans.len() < 3 {
        return None;
    }
    let bin = basename(&spans[0].2);
    if !matches!(bin, "bash" | "sh" | "zsh" | "dash") {
        return None;
    }
    let mut idx = 1;
    while idx < spans.len() {
        let tok = &spans[idx].2;
        if !tok.starts_with('-') || tok == "-" {
            return None;
        }
        if tok.len() >= 2 && tok[1..].chars().all(|c| c.is_ascii_alphabetic()) && tok.ends_with('c')
        {
            return spans.get(idx + 1).map(|sp| sp.2.clone());
        }
        idx += 1;
    }
    None
}

/// Replace path-prefixed first executable (`"$repo/.venv/bin/pytest" -q` -> `pytest -q`)
/// while preserving all subsequent subcommands and arguments verbatim.
fn normalize_executable_prefix(s: &str) -> String {
    let spans = shell_word_spans(s);
    if spans.is_empty() {
        return s.trim().to_string();
    }
    let (start, end, ref first_val) = spans[0];
    let base = basename(first_val);
    if base.is_empty() {
        return s.trim().to_string();
    }
    let rest = &s[end..];
    if start == 0 && first_val == base {
        s.trim().to_string()
    } else {
        format!("{base}{rest}").trim().to_string()
    }
}

fn first_token_basename(s: &str) -> String {
    shell_words(s)
        .first()
        .map(|t| basename(t).to_string())
        .unwrap_or_default()
}

fn basename(tok: &str) -> &str {
    let trimmed = tok.trim_matches(['\'', '"']);
    trimmed.rsplit('/').next().unwrap_or(trimmed)
}

/// Check if a command has a top-level stdout file redirection (`>`, `>>`, `1>`, `&>`) or `| tee`
/// outside quotes, while ignoring stderr-only redirections like `2>&1` or `2>/dev/null`.
pub fn has_stdout_file_redirection(cmd: &str) -> bool {
    let bytes = cmd.as_bytes();
    let mut i = 0;
    let mut quote: Option<u8> = None;
    let mut escaped = false;

    while i < bytes.len() {
        let b = bytes[i];
        if escaped {
            escaped = false;
            i += 1;
            continue;
        }
        if quote == Some(b'\'') {
            if b == b'\'' {
                quote = None;
            }
            i += 1;
            continue;
        }
        if b == b'\\' {
            escaped = true;
            i += 1;
            continue;
        }
        if quote == Some(b'"') {
            if b == b'"' {
                quote = None;
            }
            i += 1;
            continue;
        }
        if b == b'\'' || b == b'"' {
            quote = Some(b);
            i += 1;
            continue;
        }
        if b == b'>' {
            // Check preceding character for fd number (`2>` is stderr-only, ignore!)
            let prev = if i > 0 { Some(bytes[i - 1]) } else { None };
            let prev2 = if i > 1 { Some(bytes[i - 2]) } else { None };
            let is_stderr_only = prev == Some(b'2')
                && prev2
                    .map(|c| c.is_ascii_whitespace() || c == b';' || c == b'&' || c == b'|')
                    .unwrap_or(true);
            if !is_stderr_only {
                // Ignore `>&2` / `1>&2` (redirecting to stderr, not a file)
                let after = &cmd[i + 1..];
                if !after.starts_with("&2") && !after.starts_with("&1") {
                    return true;
                }
            }
        }
        i += 1;
    }

    // Check top-level `| tee`
    let stages = split_top_level_pipes(cmd);
    stages
        .iter()
        .skip(1)
        .any(|stage| first_token_basename(stage) == "tee")
}

/// Decide whether a `PreToolUse` hook should rewrite `command` into `rspill run --b64 ...`.
pub fn should_wrap_for_hook(command: &str, is_daemon: bool, rules: &[CompiledRule]) -> bool {
    let trimmed = command.trim();
    if trimmed.is_empty() || is_daemon || env_raw_bypass() || has_inline_raw_bypass(trimmed) {
        return false;
    }
    if trimmed.contains("rspill") {
        return false;
    }
    if has_stdout_file_redirection(trimmed) {
        return false;
    }

    let c = classify_command(trimmed);
    if c.bypass {
        return false;
    }

    let cmd_bin = c.command.as_str();
    if INTERACTIVE_BINS.contains(&cmd_bin) {
        return false;
    }

    // `tail -f` / `--follow` or `docker exec -it` / `kubectl exec -it`
    let norm_lower = c.normalized.to_ascii_lowercase();
    if cmd_bin == "tail"
        && (norm_lower.contains(" -f")
            || norm_lower.contains(" --follow")
            || norm_lower.ends_with(" -f"))
    {
        return false;
    }
    if matches!(cmd_bin, "docker" | "kubectl")
        && (norm_lower.contains(" -it") || norm_lower.contains(" -ti"))
    {
        return false;
    }

    // Non-interactive `ssh <host> <remote_cmd>` is always eligible unless remote is a short mutation.
    if SHORT_MUTATION_BINS.contains(&cmd_bin) && !c.force_generic {
        return false;
    }

    // Git write/navigation subcommands should pass through unmodified.
    if cmd_bin == "git" && !c.force_generic {
        if let Some(sub) = git_subcommand(&c.normalized) {
            if matches!(
                sub.as_str(),
                "add"
                    | "commit"
                    | "push"
                    | "pull"
                    | "fetch"
                    | "checkout"
                    | "switch"
                    | "merge"
                    | "rebase"
                    | "reset"
                    | "stash"
                    | "tag"
                    | "init"
                    | "clone"
                    | "rm"
                    | "mv"
                    | "clean"
                    | "cherry-pick"
                    | "revert"
                    | "worktree"
            ) {
                return false;
            }
        }
    }

    // Check if an enabled non-generic rule matches.
    let matched = select_rule(rules, &c.normalized, c.force_generic);
    if matched.rule.name != "generic" && matched.rule.enabled {
        return true;
    }

    // For generic commands: wrap non-interactive ssh commands or known high-output tools.
    if c.is_ssh {
        return true;
    }
    HIGH_OUTPUT_GENERIC_BINS.contains(&cmd_bin)
}

fn git_subcommand(norm: &str) -> Option<String> {
    let toks = shell_words(norm);
    if toks.first().map(|s| basename(s)) != Some("git") {
        return None;
    }
    let mut i = 1;
    while i < toks.len() {
        let t = &toks[i];
        if matches!(t.as_str(), "-C" | "-c" | "--git-dir" | "--work-tree") {
            i += 2;
            continue;
        }
        if t.starts_with('-') {
            i += 1;
            continue;
        }
        return Some(t.clone());
    }
    None
}

fn split_top_level_statements(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let bytes = s.as_bytes();
    let mut last = 0;
    let mut i = 0;
    let mut quote: Option<u8> = None;
    let mut escaped = false;
    let mut paren_depth: usize = 0;

    while i < bytes.len() {
        let b = bytes[i];
        if escaped {
            escaped = false;
            i += 1;
            continue;
        }
        if quote == Some(b'\'') {
            if b == b'\'' {
                quote = None;
            }
            i += 1;
            continue;
        }
        if b == b'\\' {
            escaped = true;
            i += 1;
            continue;
        }
        if quote == Some(b'"') {
            if b == b'"' {
                quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'\'' | b'"' => quote = Some(b),
            b'(' => paren_depth += 1,
            b')' => paren_depth = paren_depth.saturating_sub(1),
            b';' | b'\n' if paren_depth == 0 => {
                out.push(s[last..i].to_string());
                last = i + 1;
            }
            b'&' if paren_depth == 0 && i + 1 < bytes.len() && bytes[i + 1] == b'&' => {
                out.push(s[last..i].to_string());
                i += 1;
                last = i + 1;
            }
            b'|' if paren_depth == 0 && i + 1 < bytes.len() && bytes[i + 1] == b'|' => {
                out.push(s[last..i].to_string());
                i += 1;
                last = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    if last <= s.len() {
        out.push(s[last..].to_string());
    }
    out
}

fn split_top_level_pipes(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let bytes = s.as_bytes();
    let mut last = 0;
    let mut i = 0;
    let mut quote: Option<u8> = None;
    let mut escaped = false;
    let mut paren_depth: usize = 0;

    while i < bytes.len() {
        let b = bytes[i];
        if escaped {
            escaped = false;
            i += 1;
            continue;
        }
        if quote == Some(b'\'') {
            if b == b'\'' {
                quote = None;
            }
            i += 1;
            continue;
        }
        if b == b'\\' {
            escaped = true;
            i += 1;
            continue;
        }
        if quote == Some(b'"') {
            if b == b'"' {
                quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'\'' | b'"' => quote = Some(b),
            b'(' => paren_depth += 1,
            b')' => paren_depth = paren_depth.saturating_sub(1),
            b'|' if paren_depth == 0 => {
                if i + 1 < bytes.len() && bytes[i + 1] == b'|' {
                    i += 1;
                } else {
                    out.push(s[last..i].to_string());
                    if i + 1 < bytes.len() && bytes[i + 1] == b'&' {
                        i += 1;
                    }
                    last = i + 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    if last <= s.len() {
        out.push(s[last..].to_string());
    }
    out
}

pub fn shell_words(s: &str) -> Vec<String> {
    shell_word_spans(s).into_iter().map(|(_, _, w)| w).collect()
}

fn shell_word_spans(s: &str) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut start: Option<usize> = None;
    let mut quote: Option<char> = None;
    let mut escaped = false;

    for (i, ch) in s.char_indices() {
        if escaped {
            if start.is_none() {
                start = Some(i);
            }
            cur.push(ch);
            escaped = false;
            continue;
        }
        if quote == Some('\'') {
            if ch == '\'' {
                quote = None;
            } else {
                cur.push(ch);
            }
            continue;
        }
        if ch == '\\' {
            if start.is_none() {
                start = Some(i);
            }
            escaped = true;
            continue;
        }
        if quote == Some('"') {
            if ch == '"' {
                quote = None;
            } else {
                cur.push(ch);
            }
            continue;
        }
        match ch {
            '\'' | '"' => {
                if start.is_none() {
                    start = Some(i);
                }
                quote = Some(ch);
            }
            c if c.is_whitespace() => {
                if let Some(st) = start.take() {
                    out.push((st, i, std::mem::take(&mut cur)));
                }
            }
            c => {
                if start.is_none() {
                    start = Some(i);
                }
                cur.push(c);
            }
        }
    }
    if let Some(st) = start {
        out.push((st, s.len(), cur));
    }
    out
}
