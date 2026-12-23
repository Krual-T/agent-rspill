use agent_rspill::classify::{classify_command, has_stdout_file_redirection};
use agent_rspill::rules::{load_rules, load_rules_with_user_dir, select_rule, RuleSource};
use std::fs;
use std::path::Path;

#[test]
fn embedded_rules_load_and_match_core_commands() {
    let rules = load_rules_with_user_dir(Path::new("/nonexistent"), None);
    assert_eq!(rules.len(), 9);
    assert_eq!(select_rule(&rules, "pytest -q", false).rule.name, "pytest");
    assert_eq!(
        select_rule(&rules, "uv run pytest tests/test_a.py", false)
            .rule
            .name,
        "pytest"
    );
    assert_eq!(
        select_rule(&rules, "python3 -m pytest -k foo", false)
            .rule
            .name,
        "pytest"
    );
    assert_eq!(
        select_rule(&rules, "npm run typecheck", false).rule.name,
        "typecheck-lint"
    );
    assert_eq!(
        select_rule(&rules, "tsc --noEmit", false).rule.name,
        "typecheck-lint"
    );
    assert_eq!(
        select_rule(&rules, "uv run ruff check .", false).rule.name,
        "typecheck-lint"
    );
    assert_eq!(
        select_rule(&rules, "npx vitest run", false).rule.name,
        "js-test"
    );
    assert_eq!(
        select_rule(&rules, "node --test tests/a.test.js", false)
            .rule
            .name,
        "js-test"
    );
    assert_eq!(
        select_rule(&rules, "rg -n foo src/", false).rule.name,
        "search"
    );
    assert_eq!(
        select_rule(&rules, "git -C /repo diff", false).rule.name,
        "git"
    );
    assert_eq!(
        select_rule(&rules, "sed -n '1,120p' src/main.rs", false)
            .rule
            .name,
        "read"
    );
    assert_eq!(
        select_rule(&rules, "pytest --help", false).rule.name,
        "generic"
    );
}

#[test]
fn ssh_unwrapping_preserves_subcommands_and_safely_falls_back() {
    let rules = load_rules_with_user_dir(Path::new("/nonexistent"), None);

    // Real shape 1: set -o pipefail + var assignment + env -C + path-prefixed venv pytest
    let c1 = classify_command(
        "ssh devbox 'set -o pipefail; repo=/srv/app; cd /srv/app && env -C /srv/app \"$repo/.venv/bin/pytest\" -q tests/test_a.py'",
    );
    assert!(c1.is_ssh);
    assert!(!c1.bypass);
    assert!(!c1.force_generic);
    assert_eq!(c1.command, "pytest");
    assert_eq!(
        select_rule(&rules, &c1.normalized, c1.force_generic)
            .rule
            .name,
        "pytest"
    );

    // Real shape 2: ssh with `uv run pytest` and `git diff` (must preserve subcommands!)
    let c2 = classify_command("ssh -o ConnectTimeout=5 devbox 'cd /srv/app && uv run pytest'");
    assert!(!c2.force_generic);
    assert_eq!(
        select_rule(&rules, &c2.normalized, c2.force_generic)
            .rule
            .name,
        "pytest"
    );

    let c3 = classify_command("ssh devbox 'git -C /srv/app diff --stat'");
    assert!(!c3.force_generic);
    assert_eq!(
        select_rule(&rules, &c3.normalized, c3.force_generic)
            .rule
            .name,
        "git"
    );

    // Real shape 3: ssh with `env -C ... bash -lc 'rg -n foo'`
    let c4 = classify_command(
        "ssh devbox 'repo=/srv/app; env -C \"$repo\" bash -lc \"rg -n foo src/\"'",
    );
    assert!(!c4.force_generic);
    assert_eq!(
        select_rule(&rules, &c4.normalized, c4.force_generic)
            .rule
            .name,
        "search"
    );

    // Real shape 4: read pipeline `nl -ba file | sed -n "1,120p"`
    let c5 = classify_command("ssh devbox 'nl -ba app/main.py | sed -n \"1,120p\"'");
    assert!(!c5.force_generic);
    assert_eq!(
        select_rule(&rules, &c5.normalized, c5.force_generic)
            .rule
            .name,
        "read"
    );

    // Real shape 5: multi-statement batch & heredoc -> force_generic!
    let batch = classify_command(
        "ssh devbox 'set -o pipefail; printf \"BACKEND\\n\"; git -C /a rev-parse HEAD; printf \"FRONTEND\\n\"; git -C /b rev-parse HEAD'",
    );
    assert!(batch.force_generic);
    assert_eq!(
        select_rule(&rules, &batch.normalized, batch.force_generic)
            .rule
            .name,
        "generic"
    );

    let heredoc = classify_command("ssh devbox 'python3 - <<\"PY\"\nprint(1)\nPY'");
    assert!(heredoc.force_generic);

    // Real shape 6: bare ssh & forced TTY -> bypass!
    assert!(classify_command("ssh devbox").bypass);
    assert!(classify_command("ssh -tt devbox 'rg foo'").bypass);
    assert!(classify_command("ssh -t devbox 'bash'").bypass);

    // Local wrapper `cd /srv/app && npm run typecheck` must still match `typecheck-lint`!
    let local_cd = classify_command("cd /srv/app && npm run typecheck");
    assert!(!local_cd.force_generic);
    assert_eq!(
        select_rule(&rules, &local_cd.normalized, local_cd.force_generic)
            .rule
            .name,
        "typecheck-lint"
    );
}

#[test]
fn user_and_project_rule_overrides_and_disable_work() {
    let base = std::env::temp_dir().join(format!("rspill-rules-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let user_dir = base.join("user_rules");
    let proj_dir = base.join("repo/.rspill/rules");
    fs::create_dir_all(&user_dir).unwrap();
    fs::create_dir_all(&proj_dir).unwrap();

    // User disables `pytest`
    fs::write(
        user_dir.join("10-pytest.toml"),
        "name = \"pytest\"\nenabled = false\nmatch = ['pytest']\n",
    )
    .unwrap();

    // Project adds a custom `alembic` rule
    fs::write(
        proj_dir.join("15-alembic.toml"),
        "name = \"alembic\"\nenabled = true\nmatch = ['(^|\\s)alembic\\b']\npassthrough_below_lines = 2\n[on_success]\nfallback_output = \"alembic: ok\"\n",
    )
    .unwrap();

    let loaded = load_rules_with_user_dir(&base.join("repo/sub"), Some(&user_dir));
    // pytest is disabled -> falls through to generic
    assert_eq!(
        select_rule(&loaded, "pytest -q", false).rule.name,
        "generic"
    );
    let alembic = select_rule(&loaded, "alembic upgrade head", false);
    assert_eq!(alembic.rule.name, "alembic");
    assert_eq!(alembic.source, RuleSource::Project);

    // Sanity check default load_rules doesn't panic
    assert!(!load_rules(&base.join("repo")).is_empty());
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn redirection_detector_ignores_stderr_and_catches_stdout_files() {
    assert!(!has_stdout_file_redirection("pytest -q 2>&1"));
    assert!(!has_stdout_file_redirection("rg foo src/ 2>/dev/null"));
    assert!(!has_stdout_file_redirection("rg 'a > b' src/"));
    assert!(has_stdout_file_redirection("git diff > /tmp/a.diff"));
    assert!(has_stdout_file_redirection("pytest >> test.log"));
    assert!(has_stdout_file_redirection("pytest | tee out.log"));
}
