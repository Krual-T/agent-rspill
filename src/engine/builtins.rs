use std::collections::HashMap;

pub fn apply(text: &str, builtin: Option<&str>, exit_code: i32) -> String {
    match builtin {
        Some("stack_compact") => stack_compact(text, exit_code),
        Some("diag_group") => diag_group(text, exit_code),
        Some("search_group") => search_group(text),
        Some("git_smart") => git_smart(text),
        Some("git_diff") => git_diff_compact(text),
        Some("git_status") => git_status_compact(text),
        Some("clip_long_lines") => clip_long_lines(text),
        _ => text.to_string(),
    }
}

fn is_third_party_frame(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    lower.contains("site-packages/")
        || lower.contains("dist-packages/")
        || lower.contains("node_modules/")
        || lower.contains(".cargo/registry/")
        || lower.contains("/usr/lib/python")
        || lower.contains("node:internal/")
        || lower.contains("internal/modules/")
}

fn is_passing_test_row(line: &str) -> bool {
    let t = line.trim();
    if t.is_empty() {
        return false;
    }
    if t.contains("FAILED") || t.contains("ERROR") || t.contains("FAIL ") {
        return false;
    }
    // pytest verbose pass row: `tests/test_a.py::test_x PASSED [ 12%]`
    if t.contains(" PASSED") || t.ends_with("PASSED") {
        return true;
    }
    // cargo test pass row: `test foo::bar ... ok`
    if t.starts_with("test ") && t.ends_with("... ok") {
        return true;
    }
    // vitest / jest / node --test passing item
    if t.starts_with("✓ ")
        || t.starts_with("✔ ")
        || t.starts_with("PASS ")
        || t.starts_with("ok ") && !t.contains("test result:")
    {
        return true;
    }
    false
}

fn is_test_summary_line(line: &str) -> bool {
    let t = line.trim();
    let lower = t.to_ascii_lowercase();
    if t.starts_with("===")
        && (lower.contains("passed")
            || lower.contains("failed")
            || lower.contains("skipped")
            || lower.contains("error")
            || lower.contains("warning")
            || lower.contains("no tests ran"))
    {
        return true;
    }
    if lower.starts_with("test result:")
        || t.starts_with("Test Files")
        || t.starts_with("Tests ")
        || t.starts_with("Test Suites:")
        || t.starts_with("Duration ")
        || t.starts_with("# tests ")
        || t.starts_with("# pass ")
        || t.starts_with("# fail ")
        || t.starts_with("# skipped ")
        || t.starts_with("ℹ tests ")
        || t.starts_with("ℹ pass ")
        || t.starts_with("ℹ fail ")
        || t.starts_with("ℹ duration_ms ")
    {
        return true;
    }
    // Compact pytest line like `12 passed in 0.42s`
    let first_is_digit = t
        .chars()
        .next()
        .map(|c| c.is_ascii_digit())
        .unwrap_or(false);
    first_is_digit
        && (lower.contains(" passed") || lower.contains(" skipped") || lower.contains(" warning"))
}

fn stack_compact(text: &str, exit_code: i32) -> String {
    if exit_code == 0 {
        let kept: Vec<&str> = text
            .lines()
            .filter(|l| !is_passing_test_row(l) && is_test_summary_line(l))
            .collect();
        return kept.join("\n");
    }

    // Failure mode: strip individual passing test rows and fold consecutive third-party stack frames
    // (including their indented source-snippet continuation lines), while keeping EVERY failure title,
    // assertion, project frame, and summary intact.
    let mut out: Vec<String> = Vec::new();
    let mut skipped_tp = 0usize;
    let mut skipped_pass = 0usize;
    let mut in_third_party_frame = false;

    for line in text.lines() {
        if is_passing_test_row(line) {
            skipped_pass += 1;
            continue;
        }
        if is_third_party_frame(line) {
            skipped_tp += 1;
            in_third_party_frame = true;
            continue;
        }
        if in_third_party_frame {
            let trimmed = line.trim_start();
            let is_indented_body = (line.starts_with("    ") || line.starts_with('\t'))
                && !trimmed.is_empty()
                && !trimmed.starts_with("E ")
                && !trimmed.starts_with("FAILED")
                && !trimmed.starts_with("AssertionError")
                && extract_diag_file(trimmed).is_none();
            if is_indented_body {
                continue;
            }
            in_third_party_frame = false;
        }
        if skipped_tp > 0 {
            out.push(format!("  ... ({skipped_tp} third-party frames omitted)"));
            skipped_tp = 0;
        }
        out.push(line.to_string());
    }
    if skipped_tp > 0 {
        out.push(format!("  ... ({skipped_tp} third-party frames omitted)"));
    }
    if skipped_pass > 0 && !out.is_empty() {
        out.insert(0, format!("[{skipped_pass} passing test lines omitted]"));
    }
    out.join("\n")
}

fn extract_diag_file(line: &str) -> Option<&str> {
    let t = line.trim();
    // Cargo/rustc arrow: `--> src/main.rs:12:5`
    if let Some(rest) = t.strip_prefix("--> ") {
        return rest.split(':').next().filter(|p| !p.is_empty());
    }
    // TypeScript `src/foo.ts(12,5): error TS2345: ...`
    if let Some((before_paren, after_paren)) = t.split_once('(') {
        if (after_paren.contains("): error")
            || after_paren.contains("): warning")
            || after_paren.contains("): "))
            && !before_paren.is_empty()
            && !before_paren.contains(' ')
        {
            return Some(before_paren);
        }
    }
    // Standard `path/to/file.ext:line:col: ...` or `path/to/file.ext:line: ...`
    let mut parts = t.splitn(3, ':');
    let file = parts.next()?;
    let line_num = parts.next()?;
    let _rest = parts.next()?;
    if !file.is_empty()
        && !file.contains(' ')
        && (file.contains('/') || file.contains('.'))
        && !line_num.is_empty()
        && line_num.chars().all(|c| c.is_ascii_digit())
    {
        return Some(file);
    }
    None
}

fn diag_group(text: &str, exit_code: i32) -> String {
    if exit_code == 0 {
        let summary: Vec<&str> = text
            .lines()
            .filter(|l| {
                let low = l.to_ascii_lowercase();
                low.contains("warning")
                    || low.contains("0 errors")
                    || low.contains("found 0")
                    || low.contains("all checks passed")
                    || low.contains("success")
                    || low.contains("finished ")
            })
            .collect();
        return summary.join("\n");
    }

    const MAX_PER_FILE: usize = 10;
    const MAX_FILES: usize = 25;

    let lines: Vec<&str> = text.lines().collect();
    let diag_count = lines
        .iter()
        .filter(|l| extract_diag_file(l).is_some())
        .count();
    // If output doesn't have many structured file diagnostics, preserve it untouched for safety.
    if diag_count <= 20 {
        return text.to_string();
    }

    let mut file_order: Vec<String> = Vec::new();
    let mut per_file_count: HashMap<String, usize> = HashMap::new();
    let mut out: Vec<String> = Vec::new();
    let mut active_file: Option<String> = None;
    let mut suppressing_current = false;

    for line in &lines {
        if let Some(file) = extract_diag_file(line) {
            let fkey = file.to_string();
            if !per_file_count.contains_key(&fkey) {
                file_order.push(fkey.clone());
            }
            let file_idx = file_order.iter().position(|f| f == &fkey).unwrap_or(0);
            let count = per_file_count.entry(fkey.clone()).or_insert(0);
            *count += 1;
            active_file = Some(fkey);

            if file_idx >= MAX_FILES {
                suppressing_current = true;
                continue;
            }
            if *count <= MAX_PER_FILE {
                suppressing_current = false;
                out.push((*line).to_string());
            } else {
                suppressing_current = true;
            }
        } else {
            // Keep summary footer lines even if we were suppressing noisy diagnostics above.
            let low = line.to_ascii_lowercase();
            let is_footer = low.starts_with("found ")
                || low.starts_with("error: could not compile")
                || low.contains("errors in ")
                || low.contains("problems (");
            if is_footer || !suppressing_current || active_file.is_none() {
                out.push((*line).to_string());
            }
        }
    }

    let mut omitted_notes: Vec<String> = Vec::new();
    for file in file_order.iter().take(MAX_FILES) {
        let count = per_file_count.get(file).copied().unwrap_or(0);
        if count > MAX_PER_FILE {
            omitted_notes.push(format!(
                "... (+{} more diagnostics in {})",
                count - MAX_PER_FILE,
                file
            ));
        }
    }
    if file_order.len() > MAX_FILES {
        omitted_notes.push(format!(
            "... (+{} more files with diagnostics omitted)",
            file_order.len() - MAX_FILES
        ));
    }
    if !omitted_notes.is_empty() {
        out.extend(omitted_notes);
    }
    out.join("\n")
}

fn search_group(text: &str) -> String {
    const MAX_PER_FILE: usize = 8;
    const MAX_FILES: usize = 30;

    let mut order: Vec<String> = Vec::new();
    let mut groups: HashMap<String, Vec<&str>> = HashMap::new();
    let mut ungrouped: Vec<&str> = Vec::new();

    for line in text.lines() {
        if let Some((file, rest)) = line.split_once(':') {
            if !file.is_empty() && !file.contains(' ') && !rest.is_empty() {
                let key = file.to_string();
                if !groups.contains_key(&key) {
                    order.push(key.clone());
                }
                groups.entry(key).or_default().push(line);
                continue;
            }
        }
        ungrouped.push(line);
    }

    if order.is_empty() {
        return text.to_string();
    }
    if order.len() <= MAX_FILES && groups.values().all(|v| v.len() <= MAX_PER_FILE) {
        return text.to_string();
    }

    let mut out: Vec<String> = Vec::new();
    let mut omitted_files = 0usize;
    for (idx, file) in order.iter().enumerate() {
        if idx >= MAX_FILES {
            omitted_files += 1;
            continue;
        }
        if let Some(lines) = groups.get(file) {
            out.extend(lines.iter().take(MAX_PER_FILE).map(|l| (*l).to_string()));
            if lines.len() > MAX_PER_FILE {
                out.push(format!(
                    "... (+{} more in {})",
                    lines.len() - MAX_PER_FILE,
                    file
                ));
            }
        }
    }
    if omitted_files > 0 {
        out.push(format!("... (+{omitted_files} more files omitted)"));
    }
    if !ungrouped.is_empty() {
        out.extend(ungrouped.into_iter().take(5).map(str::to_string));
    }
    out.join("\n")
}

fn git_smart(text: &str) -> String {
    if text.contains("diff --git ") {
        return git_diff_compact(text);
    }
    if looks_like_git_status(text) {
        return git_status_compact(text);
    }
    text.to_string()
}

struct DiffSection<'a> {
    path: String,
    lines: Vec<&'a str>,
    added: usize,
    removed: usize,
    fold_reason: Option<&'static str>,
}

fn classify_diff_fold(path: &str, hunk_lines: usize, is_binary: bool) -> Option<&'static str> {
    let base = path.rsplit('/').next().unwrap_or(path);
    let lower = path.to_ascii_lowercase();
    if is_binary {
        return Some("binary");
    }
    if matches!(
        base,
        "package-lock.json"
            | "yarn.lock"
            | "pnpm-lock.yaml"
            | "Cargo.lock"
            | "uv.lock"
            | "poetry.lock"
            | "composer.lock"
            | "Gemfile.lock"
            | "Pipfile.lock"
            | "bun.lockb"
            | "bun.lock"
    ) {
        return Some("lockfile");
    }
    if lower.ends_with(".min.js")
        || lower.ends_with(".min.css")
        || lower.ends_with(".map")
        || lower.ends_with(".snap")
    {
        return Some("minified/generated");
    }
    if hunk_lines > 250
        && (lower.ends_with(".json")
            || lower.ends_with(".svg")
            || lower.ends_with(".csv")
            || lower.ends_with(".sql")
            || lower.ends_with(".lock")
            || lower.ends_with(".pb.go")
            || lower.ends_with("_pb2.py")
            || lower.contains("/generated/")
            || lower.contains("/dist/"))
    {
        return Some("large generated/data file");
    }
    if hunk_lines > 400 {
        return Some("very large hunk (>400 lines)");
    }
    None
}

fn parse_diff_path(header: &str) -> String {
    // `diff --git a/foo/bar.rs b/foo/bar.rs`
    let rest = header.strip_prefix("diff --git ").unwrap_or(header);
    if let Some((_, b_part)) = rest.rsplit_once(" b/") {
        return b_part.trim().trim_matches('"').to_string();
    }
    rest.split_whitespace()
        .last()
        .unwrap_or(rest)
        .trim_start_matches("b/")
        .to_string()
}

fn git_diff_compact(text: &str) -> String {
    let mut preamble: Vec<&str> = Vec::new();
    let mut sections: Vec<DiffSection<'_>> = Vec::new();
    let mut current: Option<DiffSection<'_>> = None;

    for line in text.lines() {
        if line.starts_with("diff --git ") {
            if let Some(sec) = current.take() {
                sections.push(sec);
            }
            let path = parse_diff_path(line);
            current = Some(DiffSection {
                path,
                lines: vec![line],
                added: 0,
                removed: 0,
                fold_reason: None,
            });
            continue;
        }
        if let Some(ref mut sec) = current {
            if line.starts_with('+') && !line.starts_with("+++") {
                sec.added += 1;
            } else if line.starts_with('-') && !line.starts_with("---") {
                sec.removed += 1;
            }
            sec.lines.push(line);
        } else {
            preamble.push(line);
        }
    }
    if let Some(sec) = current {
        sections.push(sec);
    }

    if sections.is_empty() {
        return text.to_string();
    }

    let mut any_folded = false;
    let mut total_added = 0usize;
    let mut total_removed = 0usize;
    for sec in &mut sections {
        let is_binary = sec
            .lines
            .iter()
            .any(|l| l.starts_with("Binary files ") || l.starts_with("GIT binary patch"));
        sec.fold_reason = classify_diff_fold(&sec.path, sec.lines.len(), is_binary);
        if sec.fold_reason.is_some() {
            any_folded = true;
        }
        total_added += sec.added;
        total_removed += sec.removed;
    }

    let total_lines = text.lines().count();
    let include_stat = any_folded || (sections.len() >= 2 && total_lines > 40);
    if !any_folded && !include_stat {
        return text.to_string();
    }

    let mut out: Vec<String> = Vec::new();
    for line in preamble {
        out.push(line.to_string());
    }

    if include_stat {
        out.push(format!(
            "[git diff stat: {} files, +{} -{}]",
            sections.len(),
            total_added,
            total_removed
        ));
        for sec in sections.iter().take(30) {
            let note = sec
                .fold_reason
                .map(|r| format!(" [{r}: omitted]"))
                .unwrap_or_default();
            out.push(format!(
                "  {} | +{} -{}{}",
                sec.path, sec.added, sec.removed, note
            ));
        }
        if sections.len() > 30 {
            out.push(format!("  ... (+{} more files)", sections.len() - 30));
        }
        out.push(String::new());
    }

    for sec in sections {
        if let Some(reason) = sec.fold_reason {
            out.push(format!(
                "[omitted: {} (+{}/-{} lines, {}) — inspect full output or run: git diff -- {}]",
                sec.path, sec.added, sec.removed, reason, sec.path
            ));
        } else {
            for line in sec.lines {
                out.push(line.to_string());
            }
        }
    }

    out.join("\n")
}

fn looks_like_git_status(text: &str) -> bool {
    let lines: Vec<&str> = text.lines().collect();
    if lines.is_empty() {
        return false;
    }
    if lines[0].starts_with("## ") || lines[0].starts_with("On branch ") {
        return true;
    }
    let short_status_count = lines
        .iter()
        .take(20)
        .filter(|l| is_short_status_line(l))
        .count();
    short_status_count >= 5
}

fn is_short_status_line(line: &str) -> bool {
    let bytes = line.as_bytes();
    if bytes.len() < 4 || bytes[2] != b' ' {
        return false;
    }
    let valid = |b: u8| {
        matches!(
            b,
            b' ' | b'M' | b'A' | b'D' | b'R' | b'C' | b'U' | b'?' | b'!'
        )
    };
    valid(bytes[0]) && valid(bytes[1]) && !(bytes[0] == b' ' && bytes[1] == b' ')
}

fn git_status_compact(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let status_lines: Vec<&str> = lines
        .iter()
        .copied()
        .filter(|l| is_short_status_line(l))
        .collect();
    if status_lines.len() <= 40 {
        return text.to_string();
    }

    let mut out: Vec<String> = Vec::new();
    for line in &lines {
        if line.starts_with("## ") || line.starts_with("On branch ") {
            out.push((*line).to_string());
        }
    }

    let mut dir_order: Vec<String> = Vec::new();
    let mut by_dir: HashMap<String, Vec<&str>> = HashMap::new();
    for line in &status_lines {
        let path = line[3..].trim();
        let dir = path
            .split_once('/')
            .map(|(d, _)| format!("{d}/"))
            .unwrap_or_else(|| "./".to_string());
        if !by_dir.contains_key(&dir) {
            dir_order.push(dir.clone());
        }
        by_dir.entry(dir).or_default().push(line);
    }

    out.push(format!(
        "[git status grouped: {} entries across {} directories]",
        status_lines.len(),
        dir_order.len()
    ));
    for dir in dir_order {
        if let Some(items) = by_dir.get(&dir) {
            out.push(format!("  {dir} ({} files):", items.len()));
            for sample in items.iter().take(5) {
                out.push(format!("    {sample}"));
            }
            if items.len() > 5 {
                out.push(format!("    ... (+{} more in {dir})", items.len() - 5));
            }
        }
    }
    out.join("\n")
}

fn clip_long_lines(text: &str) -> String {
    const MAX_LINE_CHARS: usize = 500;
    const KEEP_PREFIX_CHARS: usize = 200;

    let mut any_clipped = false;
    let lines: Vec<String> = text
        .lines()
        .map(|line| {
            let char_count = line.chars().count();
            if char_count > MAX_LINE_CHARS {
                any_clipped = true;
                let prefix: String = line.chars().take(KEEP_PREFIX_CHARS).collect();
                format!("{prefix}... [line clipped: {char_count} chars total]")
            } else {
                line.to_string()
            }
        })
        .collect();

    if !any_clipped {
        return text.to_string();
    }
    let mut out = lines.join("\n");
    if text.ends_with('\n') && !out.is_empty() {
        out.push('\n');
    }
    out
}
