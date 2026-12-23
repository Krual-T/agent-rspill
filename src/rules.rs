use regex::Regex;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub const EMBEDDED_RULE_FILES: &[(&str, &str)] = &[
    ("10-pytest.toml", include_str!("../rules/10-pytest.toml")),
    ("11-js-test.toml", include_str!("../rules/11-js-test.toml")),
    (
        "12-cargo-test.toml",
        include_str!("../rules/12-cargo-test.toml"),
    ),
    (
        "20-typecheck-lint.toml",
        include_str!("../rules/20-typecheck-lint.toml"),
    ),
    (
        "25-build-install.toml",
        include_str!("../rules/25-build-install.toml"),
    ),
    ("30-search.toml", include_str!("../rules/30-search.toml")),
    ("40-git.toml", include_str!("../rules/40-git.toml")),
    ("50-read.toml", include_str!("../rules/50-read.toml")),
    ("90-generic.toml", include_str!("../rules/90-generic.toml")),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleSource {
    Embedded,
    User,
    Project,
}

impl RuleSource {
    pub fn as_str(self) -> &'static str {
        match self {
            RuleSource::Embedded => "embedded",
            RuleSource::User => "user",
            RuleSource::Project => "project",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Branch {
    #[serde(default)]
    pub keep: Vec<String>,
    #[serde(default)]
    pub skip: Vec<String>,
    #[serde(default)]
    pub head: usize,
    #[serde(default)]
    pub tail: usize,
    #[serde(default)]
    pub max_lines: usize,
    #[serde(default)]
    pub max_bytes: usize,
    #[serde(default)]
    pub fallback_output: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Rule {
    pub name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(rename = "match", default)]
    pub matches: Vec<String>,
    #[serde(default)]
    pub exclude_match: Vec<String>,
    #[serde(default = "default_lines")]
    pub passthrough_below_lines: usize,
    #[serde(default = "default_bytes")]
    pub passthrough_below_bytes: usize,
    #[serde(default = "default_true")]
    pub strip_ansi: bool,
    #[serde(default = "default_true")]
    pub collapse_cr: bool,
    #[serde(default = "default_true")]
    pub dedup_consecutive: bool,
    #[serde(default)]
    pub builtin: Option<String>,
    #[serde(default = "default_spill")]
    pub spill: String,
    #[serde(default)]
    pub on_success: Branch,
    #[serde(default)]
    pub on_failure: Branch,
}

fn default_lines() -> usize {
    40
}

fn default_bytes() -> usize {
    3072
}

fn default_true() -> bool {
    true
}

fn default_spill() -> String {
    "on_change".to_string()
}

#[derive(Debug, Clone)]
pub struct CompiledRule {
    pub rule: Rule,
    pub source: RuleSource,
    matches: Vec<Regex>,
    excludes: Vec<Regex>,
}

impl CompiledRule {
    pub fn is_match(&self, cmd: &str) -> bool {
        self.rule.enabled
            && self.matches.iter().any(|r| r.is_match(cmd))
            && !self.excludes.iter().any(|r| r.is_match(cmd))
    }
}

pub fn compile(rule: Rule, source: RuleSource) -> CompiledRule {
    let matches = rule
        .matches
        .iter()
        .filter_map(|p| Regex::new(p).ok())
        .collect();
    let excludes = rule
        .exclude_match
        .iter()
        .filter_map(|p| Regex::new(p).ok())
        .collect();
    CompiledRule {
        rule,
        source,
        matches,
        excludes,
    }
}

pub fn embedded_rules() -> Vec<(Rule, RuleSource)> {
    EMBEDDED_RULE_FILES
        .iter()
        .filter_map(|(_, content)| {
            toml::from_str::<Rule>(content)
                .ok()
                .map(|r| (r, RuleSource::Embedded))
        })
        .collect()
}

fn read_rules_from_dir(dir: &Path, source: RuleSource) -> Vec<(Rule, RuleSource)> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|x| x.to_str()) == Some("toml"))
        .collect();
    paths.sort();

    let mut out = Vec::new();
    for path in paths {
        if let Ok(text) = fs::read_to_string(&path) {
            if let Ok(rule) = toml::from_str::<Rule>(&text) {
                out.push((rule, source));
            }
        }
    }
    out
}

fn upsert_rule(entries: &mut Vec<(Rule, RuleSource)>, rule: Rule, source: RuleSource) {
    if let Some(slot) = entries.iter_mut().find(|(r, _)| r.name == rule.name) {
        *slot = (rule, source);
        return;
    }
    if rule.name == "generic" {
        entries.push((rule, source));
        return;
    }
    // Custom Project / User rules take precedence over Embedded rules.
    let insert_pos = match source {
        RuleSource::Project => 0,
        RuleSource::User => entries
            .iter()
            .position(|(_, s)| *s != RuleSource::Project)
            .unwrap_or(entries.len()),
        RuleSource::Embedded => entries
            .iter()
            .position(|(r, _)| r.name == "generic")
            .unwrap_or(entries.len()),
    };
    entries.insert(insert_pos, (rule, source));
}

pub fn load_rules(cwd: &Path) -> Vec<CompiledRule> {
    let user_dir = std::env::var_os("RSPILL_USER_RULES_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config/rspill/rules"))
        });
    load_rules_with_user_dir(cwd, user_dir.as_deref())
}

pub fn load_rules_with_user_dir(cwd: &Path, user_dir: Option<&Path>) -> Vec<CompiledRule> {
    let mut entries = embedded_rules();

    if let Some(dir) = user_dir {
        for (rule, src) in read_rules_from_dir(dir, RuleSource::User) {
            upsert_rule(&mut entries, rule, src);
        }
    }

    let mut ancestors = Vec::new();
    let mut cur = cwd.to_path_buf();
    loop {
        ancestors.push(cur.join(".rspill/rules"));
        if !cur.pop() {
            break;
        }
    }
    ancestors.reverse();
    for dir in ancestors {
        for (rule, src) in read_rules_from_dir(&dir, RuleSource::Project) {
            upsert_rule(&mut entries, rule, src);
        }
    }

    entries
        .into_iter()
        .map(|(rule, src)| compile(rule, src))
        .collect()
}

pub fn select_rule<'a>(
    rules: &'a [CompiledRule],
    cmd: &str,
    force_generic: bool,
) -> &'a CompiledRule {
    if !force_generic {
        if let Some(found) = rules
            .iter()
            .filter(|r| r.rule.name != "generic")
            .find(|r| r.is_match(cmd))
        {
            return found;
        }
    }
    rules
        .iter()
        .find(|r| r.rule.name == "generic")
        .unwrap_or(&rules[0])
}

pub fn rule_to_toml(rule: &Rule) -> String {
    toml::to_string_pretty(rule).unwrap_or_default()
}
