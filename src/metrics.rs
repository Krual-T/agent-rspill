use crate::config::Config;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Metric {
    pub ts: u64,
    pub host: String,
    pub rule: String,
    pub input_bytes: u64,
    pub output_bytes: u64,
    pub spilled: bool,
    pub elapsed_ms: u64,
}

fn metrics_path(cfg: &Config) -> PathBuf {
    cfg.state_dir.join("metrics.jsonl")
}

pub fn record(cfg: &Config, metric: &Metric) -> std::io::Result<()> {
    let path = metrics_path(cfg);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut f = OpenOptions::new().create(true).append(true).open(path)?;
    let line = serde_json::to_string(metric).map_err(std::io::Error::other)?;
    f.write_all(line.as_bytes())?;
    f.write_all(b"\n")
}

pub fn read(cfg: &Config, days: Option<u64>) -> std::io::Result<Vec<Metric>> {
    let path = metrics_path(cfg);
    if !path.exists() {
        return Ok(Vec::new());
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let cutoff = days.map(|d| now.saturating_sub(d.saturating_mul(86_400)));
    let f = fs::File::open(path)?;
    let mut out = Vec::new();
    for line in BufReader::new(f).lines().map_while(Result::ok) {
        if let Ok(m) = serde_json::from_str::<Metric>(&line) {
            if cutoff.map(|c| m.ts >= c).unwrap_or(true) {
                out.push(m);
            }
        }
    }
    Ok(out)
}

#[derive(Default)]
struct Bucket {
    runs: u64,
    input_bytes: u64,
    output_bytes: u64,
    spills: u64,
    elapsed_ms: u64,
}

impl Bucket {
    fn add(&mut self, m: &Metric) {
        self.runs += 1;
        self.input_bytes += m.input_bytes;
        self.output_bytes += m.output_bytes;
        self.elapsed_ms += m.elapsed_ms;
        if m.spilled {
            self.spills += 1;
        }
    }

    fn to_json(&self) -> serde_json::Value {
        let saved = self.input_bytes.saturating_sub(self.output_bytes);
        let rate = if self.input_bytes == 0 {
            0.0
        } else {
            saved as f64 / self.input_bytes as f64
        };
        serde_json::json!({
            "runs": self.runs,
            "input_bytes": self.input_bytes,
            "output_bytes": self.output_bytes,
            "saved_bytes": saved,
            "savings_rate": rate,
            "spills": self.spills,
            "elapsed_ms": self.elapsed_ms,
        })
    }
}

pub fn stats(cfg: &Config, days: Option<u64>) -> std::io::Result<serde_json::Value> {
    let rows = read(cfg, days)?;
    let mut total = Bucket::default();
    let mut by_rule: BTreeMap<String, Bucket> = BTreeMap::new();
    let mut by_host: BTreeMap<String, Bucket> = BTreeMap::new();

    for m in &rows {
        total.add(m);
        by_rule.entry(m.rule.clone()).or_default().add(m);
        by_host.entry(m.host.clone()).or_default().add(m);
    }

    let mut rule_map = serde_json::Map::new();
    for (k, v) in by_rule {
        rule_map.insert(k, v.to_json());
    }
    let mut host_map = serde_json::Map::new();
    for (k, v) in by_host {
        host_map.insert(k, v.to_json());
    }

    let saved = total.input_bytes.saturating_sub(total.output_bytes);
    let rate = if total.input_bytes == 0 {
        0.0
    } else {
        saved as f64 / total.input_bytes as f64
    };

    Ok(serde_json::json!({
        "runs": total.runs,
        "input_bytes": total.input_bytes,
        "output_bytes": total.output_bytes,
        "saved_bytes": saved,
        "savings_rate": rate,
        "est_saved_tokens": saved / 4,
        "spills": total.spills,
        "elapsed_ms": total.elapsed_ms,
        "by_rule": rule_map,
        "by_host": host_map,
    }))
}
