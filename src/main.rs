use agent_rspill::{classify, config, engine, hosts, metrics, rules, runner, spill};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

fn usage() {
    eprintln!(
        "rspill {} — gentle TOML-driven CLI output refiner & spiller

USAGE:
  rspill run --b64 <BASE64_CMD> [--host <codex|agy|claude|cli>] [--cwd <DIR>]
  rspill run [--host <HOST>] -- <CMD...>
  rspill filter [--cmd <HINT>] [--exit-code <N>]
  rspill hook <codex|agy|claude>
  rspill rules list | show <NAME> | init [--project]
  rspill install <codex|agy|claude> [--scope global|project] [--dry-run] [--uninstall]
  rspill stats [--days <N>] [--json]
  rspill clean [--hours <N>]",
        agent_rspill::VERSION
    );
}

fn arg_value(args: &[String], key: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == key).map(|w| w[1].clone())
}

fn load_cwd_rules(cwd: Option<&Path>) -> Vec<rules::CompiledRule> {
    let dir = cwd
        .map(Path::to_path_buf)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    rules::load_rules(&dir)
}

fn select_for_command(
    cmd: &str,
    cwd: Option<&Path>,
) -> (classify::Classification, rules::CompiledRule) {
    let c = classify::classify_command(cmd);
    let loaded = load_cwd_rules(cwd);
    let rule = rules::select_rule(&loaded, &c.normalized, c.force_generic).clone();
    (c, rule)
}

fn run_cmd(args: &[String]) -> i32 {
    let cfg = config::Config::from_env();
    let host = arg_value(args, "--host").unwrap_or_else(|| "cli".to_string());
    let cwd_opt = arg_value(args, "--cwd").map(PathBuf::from);

    let command = if let Some(b64) = arg_value(args, "--b64") {
        match STANDARD
            .decode(b64)
            .ok()
            .and_then(|b| String::from_utf8(b).ok())
        {
            Some(s) => s,
            None => {
                eprintln!("rspill: invalid base64 command");
                return 2;
            }
        }
    } else if let Some(pos) = args.iter().position(|a| a == "--") {
        let rest = &args[pos + 1..];
        if rest.is_empty() {
            usage();
            return 2;
        }
        rest.join(" ")
    } else {
        usage();
        return 2;
    };

    let (classification, rule) = select_for_command(&command, cwd_opt.as_deref());
    let run_out = match runner::run_shell(&command, cwd_opt.as_deref()) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("rspill: failed to execute command: {e}");
            return 1;
        }
    };

    if classification.bypass || config::env_raw_bypass() {
        let _ = io::stdout().write_all(&run_out.stdout);
        let _ = io::stderr().write_all(&run_out.stderr);
        return run_out.status;
    }

    let mut total_in = 0u64;
    let mut total_out = 0u64;
    let mut any_spilled = false;
    let mut elapsed_ms = 0u64;

    if run_out.status != 0 && run_out.stdout.is_empty() && !run_out.stderr.is_empty() {
        // Many tools (cargo clippy/check, tsc, uv, ssh errors) print failures to stderr with empty stdout.
        let filtered_err = engine::filter_with_config(&run_out.stderr, run_out.status, &rule, &cfg);
        let _ = io::stderr().write_all(filtered_err.output.as_bytes());
        total_in = filtered_err.original_bytes as u64;
        total_out = filtered_err.output_bytes as u64;
        any_spilled = filtered_err.spill_path.is_some();
        elapsed_ms = filtered_err.elapsed.as_millis() as u64;
    } else {
        let filtered_out = engine::filter_with_config(&run_out.stdout, run_out.status, &rule, &cfg);
        let _ = io::stdout().write_all(filtered_out.output.as_bytes());
        total_in += filtered_out.original_bytes as u64;
        total_out += filtered_out.output_bytes as u64;
        any_spilled |= filtered_out.spill_path.is_some();
        elapsed_ms += filtered_out.elapsed.as_millis() as u64;

        // Never swallow stderr: pass small stderr verbatim, or filter oversized stderr on failure/progress spam.
        if !run_out.stderr.is_empty() {
            if run_out.stderr.len() <= cfg.max_bytes
                && !String::from_utf8_lossy(&run_out.stderr)
                    .replace("\r\n", "\n")
                    .contains('\r')
            {
                let _ = io::stderr().write_all(&run_out.stderr);
            } else {
                let filtered_err =
                    engine::filter_with_config(&run_out.stderr, run_out.status, &rule, &cfg);
                let _ = io::stderr().write_all(filtered_err.output.as_bytes());
                total_in += filtered_err.original_bytes as u64;
                total_out += filtered_err.output_bytes as u64;
                any_spilled |= filtered_err.spill_path.is_some();
            }
        }
    }

    let _ = metrics::record(
        &cfg,
        &metrics::Metric {
            ts: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
            host,
            rule: rule.rule.name,
            input_bytes: total_in,
            output_bytes: total_out,
            spilled: any_spilled,
            elapsed_ms,
        },
    );

    run_out.status
}

fn filter_cmd(args: &[String]) -> i32 {
    let cfg = config::Config::from_env();
    let hint = arg_value(args, "--cmd").unwrap_or_else(|| "generic".to_string());
    let exit_code = arg_value(args, "--exit-code")
        .and_then(|v| v.parse::<i32>().ok())
        .unwrap_or(0);

    let mut input = Vec::new();
    if let Err(e) = io::stdin().read_to_end(&mut input) {
        eprintln!("rspill filter: {e}");
        return 1;
    }

    let (classification, rule) = select_for_command(&hint, None);
    if classification.bypass || config::env_raw_bypass() {
        let _ = io::stdout().write_all(&input);
        return 0;
    }

    let filtered = engine::filter_with_config(&input, exit_code, &rule, &cfg);
    let _ = io::stdout().write_all(filtered.output.as_bytes());
    0
}

fn hook_cmd(host: &str) -> i32 {
    let mut input = String::new();
    let _ = io::stdin().read_to_string(&mut input);
    let res = match host {
        "codex" => hosts::codex::handle(&input),
        "agy" => hosts::agy::handle(&input),
        "claude" => hosts::claude::handle(&input),
        _ => Err(format!(
            "unknown host: {host} (expected codex, agy, claude)"
        )),
    };
    match res {
        Ok(out) => {
            if !out.is_empty() {
                println!("{out}");
            }
            0
        }
        Err(e) => {
            eprintln!("rspill hook {host}: {e}");
            2
        }
    }
}

fn rules_cmd(args: &[String]) -> i32 {
    let loaded = load_cwd_rules(None);
    match args.first().map(String::as_str).unwrap_or("list") {
        "list" => {
            for r in loaded {
                println!(
                    "{:<18}\t{:<8}\t{:<8}\tbuiltin={}",
                    r.rule.name,
                    if r.rule.enabled {
                        "enabled"
                    } else {
                        "disabled"
                    },
                    r.source.as_str(),
                    r.rule.builtin.as_deref().unwrap_or("none")
                );
            }
            0
        }
        "show" => {
            let Some(name) = args.get(1) else {
                eprintln!("usage: rspill rules show <NAME>");
                return 2;
            };
            if let Some(r) = loaded.iter().find(|r| r.rule.name == *name) {
                print!("{}", rules::rule_to_toml(&r.rule));
                0
            } else {
                eprintln!("rspill: rule not found: {name}");
                1
            }
        }
        "init" => {
            let project = args.iter().any(|a| a == "--project");
            let target_dir = if project {
                PathBuf::from(".rspill/rules")
            } else {
                std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .unwrap_or_else(|| PathBuf::from("."))
                    .join(".config/rspill/rules")
            };
            if let Err(e) = std::fs::create_dir_all(&target_dir) {
                eprintln!("rspill: {e}");
                return 1;
            }
            for (filename, content) in rules::EMBEDDED_RULE_FILES {
                let dst = target_dir.join(filename);
                if let Err(e) = std::fs::write(&dst, content) {
                    eprintln!("rspill: failed to write {}: {e}", dst.display());
                    return 1;
                }
            }
            println!(
                "initialized {} rule templates in {}",
                rules::EMBEDDED_RULE_FILES.len(),
                target_dir.display()
            );
            0
        }
        other => {
            eprintln!("rspill: unknown rules subcommand: {other}");
            2
        }
    }
}

fn stats_cmd(args: &[String]) -> i32 {
    let cfg = config::Config::from_env();
    let days = arg_value(args, "--days").and_then(|v| v.parse::<u64>().ok());
    let summary = match metrics::stats(&cfg, days) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("rspill stats: {e}");
            return 1;
        }
    };

    if args.iter().any(|a| a == "--json") {
        println!(
            "{}",
            serde_json::to_string_pretty(&summary).unwrap_or_else(|_| summary.to_string())
        );
        return 0;
    }

    let rate = summary["savings_rate"].as_f64().unwrap_or(0.0) * 100.0;
    println!(
        "runs={} input={} B output={} B saved={} B ({:.1}%, ~{} tok) spills={} elapsed={} ms",
        summary["runs"],
        summary["input_bytes"],
        summary["output_bytes"],
        summary["saved_bytes"],
        rate,
        summary["est_saved_tokens"],
        summary["spills"],
        summary["elapsed_ms"]
    );
    if let Some(by_rule) = summary["by_rule"].as_object() {
        if !by_rule.is_empty() {
            println!("by rule:");
            for (name, b) in by_rule {
                let r = b["savings_rate"].as_f64().unwrap_or(0.0) * 100.0;
                println!(
                    "  {:<16} runs={:<4} in={:<8} out={:<8} saved={:.1}% spills={}",
                    name, b["runs"], b["input_bytes"], b["output_bytes"], r, b["spills"]
                );
            }
        }
    }
    0
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.first().map(String::as_str) {
        Some("run") => run_cmd(&args[1..]),
        Some("filter") => filter_cmd(&args[1..]),
        Some("hook") => hook_cmd(args.get(1).map(String::as_str).unwrap_or("")),
        Some("rules") => rules_cmd(&args[1..]),
        Some("stats") => stats_cmd(&args[1..]),
        Some("clean") => {
            let cfg = config::Config::from_env();
            let hours = arg_value(&args[1..], "--hours")
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(cfg.keep_hours);
            match spill::clean_older_than(&cfg, hours) {
                Ok(n) => {
                    println!("removed {n} expired spill files");
                    0
                }
                Err(e) => {
                    eprintln!("rspill clean: {e}");
                    1
                }
            }
        }
        Some("install") => {
            let host = args.get(1).map(String::as_str).unwrap_or("");
            let scope = arg_value(&args[1..], "--scope").unwrap_or_else(|| "global".to_string());
            let dry_run = args.iter().any(|a| a == "--dry-run");
            let uninstall = args.iter().any(|a| a == "--uninstall");
            match hosts::install::install(host, &scope, dry_run, uninstall) {
                Ok(msg) => {
                    print!("{msg}");
                    0
                }
                Err(e) => {
                    eprintln!("rspill install: {e}");
                    1
                }
            }
        }
        Some("-h" | "--help" | "help") => {
            usage();
            0
        }
        Some("-V" | "--version") => {
            println!("rspill {}", agent_rspill::VERSION);
            0
        }
        _ => {
            usage();
            2
        }
    };
    ExitCode::from(code as u8)
}
