use agent_rspill::config::Config;
use agent_rspill::engine::{clean_text, filter_with_config};
use agent_rspill::rules::{load_rules_with_user_dir, select_rule};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

fn test_config(tag: &str) -> Config {
    let dir = std::env::temp_dir().join(format!("rspill-eng-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    Config {
        max_bytes: 6656,
        max_lines: 160,
        keep_hours: 24,
        spill_dir: dir.join("runs"),
        state_dir: dir.join("state"),
    }
}

#[test]
fn small_read_and_search_pass_through_byte_for_byte_without_spill() {
    let cfg = test_config("passthrough");
    let rules = load_rules_with_user_dir(Path::new("/nonexistent"), None);

    // 20-line source code read MUST NOT be clipped or spilled!
    let code: String = (1..=20)
        .map(|i| format!("    let v{i} = compute({i}); // keep comments"))
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    let read_rule = select_rule(&rules, "sed -n '1,20p' src/main.rs", false);
    let res = filter_with_config(code.as_bytes(), 0, read_rule, &cfg);
    assert_eq!(res.output.as_bytes(), code.as_bytes());
    assert!(!res.changed);
    assert!(res.spill_path.is_none());

    let _ = fs::remove_dir_all(cfg.spill_dir.parent().unwrap());
}

#[test]
fn pytest_pass_condenses_and_spills_verbatim_raw_output() {
    let cfg = test_config("pytest-pass");
    let rules = load_rules_with_user_dir(Path::new("/nonexistent"), None);
    let rule = select_rule(&rules, "uv run pytest", false);
    let raw = include_bytes!("fixtures/pytest_pass.txt");

    let res = filter_with_config(raw, 0, rule, &cfg);
    assert!(res.changed);
    assert!(res.output.contains("12 passed, 2 warnings"));
    assert!(!res.output.contains("test_01 PASSED"));
    assert!(res.output.len() <= cfg.max_bytes);

    let spill_path = res.spill_path.expect("should spill full raw output");
    let meta = fs::metadata(&spill_path).unwrap();
    assert_eq!(meta.permissions().mode() & 0o777, 0o600);
    assert_eq!(fs::read(&spill_path).unwrap(), raw);

    let _ = fs::remove_dir_all(cfg.spill_dir.parent().unwrap());
}

#[test]
fn pytest_fail_preserves_assertions_and_project_frames_while_folding_third_party() {
    let cfg = test_config("pytest-fail");
    let rules = load_rules_with_user_dir(Path::new("/nonexistent"), None);
    let rule = select_rule(&rules, "pytest -v", false);
    let raw = include_bytes!("fixtures/pytest_fail.txt");

    let res = filter_with_config(raw, 1, rule, &cfg);
    assert!(res.changed);
    assert!(res
        .output
        .contains("FAILED tests/test_citations.py::test_deleted_source_fallback"));
    assert!(res.output.contains("app/modules/research/citations.py:142"));
    assert!(res
        .output
        .contains("AssertionError: assert None == 'Document Title'"));
    assert!(res.output.contains("3 third-party frames omitted"));
    assert!(!res.output.contains("site-packages/sqlalchemy"));
    assert!(!res.output.contains("test_ok_1 PASSED"));
    let spill_path = res.spill_path.expect("failure should spill raw log");
    assert_eq!(fs::read(&spill_path).unwrap(), raw);

    let _ = fs::remove_dir_all(cfg.spill_dir.parent().unwrap());
}

#[test]
fn tsc_fail_groups_per_file_and_preserves_error_locations() {
    let cfg = test_config("tsc-fail");
    let rules = load_rules_with_user_dir(Path::new("/nonexistent"), None);
    let rule = select_rule(&rules, "npm run typecheck", false);

    let mut lines = Vec::new();
    for i in 1..=18 {
        lines.push(format!(
            "src/components/Chat.tsx({i},5): error TS2345: Argument of type 'number' is not assignable ({i})."
        ));
    }
    for i in 1..=12 {
        lines.push(format!(
            "src/store/session.ts({i},9): error TS2322: Type 'null' is not assignable ({i})."
        ));
    }
    lines.push("Found 30 errors in 2 files.".to_string());
    let raw = lines.join("\n") + "\n";

    let res = filter_with_config(raw.as_bytes(), 2, rule, &cfg);
    assert!(res.changed);
    assert!(res
        .output
        .contains("src/components/Chat.tsx(1,5): error TS2345"));
    assert!(res
        .output
        .contains("src/components/Chat.tsx(10,5): error TS2345"));
    assert!(!res
        .output
        .contains("src/components/Chat.tsx(18,5): error TS2345"));
    assert!(res
        .output
        .contains("(+8 more diagnostics in src/components/Chat.tsx)"));
    assert!(res
        .output
        .contains("(+2 more diagnostics in src/store/session.ts)"));
    assert!(res.output.contains("Found 30 errors in 2 files."));
    assert!(res.spill_path.is_some());

    let _ = fs::remove_dir_all(cfg.spill_dir.parent().unwrap());
}

#[test]
fn search_group_preserves_order_and_caps_per_file() {
    let cfg = test_config("search-group");
    let rules = load_rules_with_user_dir(Path::new("/nonexistent"), None);
    let rule = select_rule(&rules, "rg -n token src/", false);

    let mut lines = Vec::new();
    // Intentionally z.rs first, a.rs second to verify first-seen order is preserved.
    for i in 1..=14 {
        lines.push(format!("src/z.rs:{i}: let token_{i} = {i};"));
    }
    for i in 1..=35 {
        lines.push(format!("src/a.rs:{i}: let token_a_{i} = {i};"));
    }
    let raw = lines.join("\n") + "\n";

    let res = filter_with_config(raw.as_bytes(), 0, rule, &cfg);
    assert!(res.changed);
    let z_pos = res.output.find("src/z.rs:1:").unwrap();
    let a_pos = res.output.find("src/a.rs:1:").unwrap();
    assert!(z_pos < a_pos, "file order must follow first-seen order");
    assert!(res.output.contains("(+6 more in src/z.rs)"));
    assert!(res.output.contains("(+27 more in src/a.rs)"));
    assert!(res.spill_path.is_some());

    let _ = fs::remove_dir_all(cfg.spill_dir.parent().unwrap());
}

#[test]
fn git_diff_prepends_stat_folds_lockfiles_and_keeps_business_code_verbatim() {
    let cfg = test_config("git-diff");
    let rules = load_rules_with_user_dir(Path::new("/nonexistent"), None);
    let rule = select_rule(&rules, "git diff", false);
    // Pad enough lines so fast-path (<=40 lines) isn't triggered, or test with extra business lines.
    let mut raw = include_str!("fixtures/git_diff_mixed.txt").to_string();
    for i in 0..30 {
        raw.push_str(&format!("+  \"dep-{i}\": \"1.0.{i}\",\n"));
    }

    let res = filter_with_config(raw.as_bytes(), 0, rule, &cfg);
    assert!(res.changed);
    assert!(res.output.contains("[git diff stat: 3 files"));
    // Business code hunk MUST stay verbatim
    assert!(res.output.contains("-    println!(\"old\");"));
    assert!(res.output.contains("+    println!(\"new\");"));
    assert!(res.output.contains("+    validate(&cfg);"));
    // Lockfile & minified bundle MUST be folded
    assert!(res.output.contains("[omitted: package-lock.json"));
    assert!(res.output.contains("[omitted: dist/bundle.min.js"));
    assert!(res.spill_path.is_some());

    let _ = fs::remove_dir_all(cfg.spill_dir.parent().unwrap());
}

#[test]
fn read_rule_clips_only_ultra_long_lines_without_touching_normal_code() {
    let cfg = test_config("clip-long");
    let rules = load_rules_with_user_dir(Path::new("/nonexistent"), None);
    let rule = select_rule(&rules, "sed -n '1,10p' bundle.js", false);

    let giant = "x".repeat(1200);
    let raw = format!("// header comment\nconst a = 1;\n{giant}\nconst b = 2;\n");

    let res = filter_with_config(raw.as_bytes(), 0, rule, &cfg);
    assert!(res.changed);
    assert!(res.output.contains("// header comment"));
    assert!(res.output.contains("const a = 1;"));
    assert!(res.output.contains("const b = 2;"));
    assert!(res.output.contains("[line clipped: 1200 chars total]"));
    assert!(res.spill_path.is_some());

    let _ = fs::remove_dir_all(cfg.spill_dir.parent().unwrap());
}

#[test]
fn clean_collapses_carriage_return_progress_bars_and_counts_repeats() {
    let progress = "\x1b[32mdownloading [##  ] 20%\rdownloading [####] 100%\x1b[0m\nretry\nretry\nretry\nretry\ndone\n";
    let cleaned = clean_text(progress, true, true, true);
    assert_eq!(
        cleaned,
        "downloading [####] 100%\nretry\n[repeated 4x]\ndone\n"
    );
}

#[test]
fn giant_output_always_stays_within_soft_budget_including_spill_footer() {
    let cfg = test_config("soft-budget");
    let rules = load_rules_with_user_dir(Path::new("/nonexistent"), None);
    let rule = select_rule(&rules, "python3 dump.py", false);

    let raw: String = (0..2000)
        .map(|i| format!("row-{i:04}: payload data with unique suffix {i}"))
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";

    let res = filter_with_config(raw.as_bytes(), 0, rule, &cfg);
    assert!(res.changed);
    assert!(
        res.output.len() <= cfg.max_bytes,
        "output {} bytes exceeded max_bytes {}",
        res.output.len(),
        cfg.max_bytes
    );
    // Must preserve BOTH head AND tail (not cut off the tail!)
    assert!(res.output.contains("row-0000:"));
    assert!(res.output.contains("row-1999:"));
    assert!(res.spill_path.is_some());

    let _ = fs::remove_dir_all(cfg.spill_dir.parent().unwrap());
}
