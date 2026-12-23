use std::path::PathBuf;

pub const DEFAULT_MAX_BYTES: usize = 6656;
pub const DEFAULT_MAX_LINES: usize = 160;
pub const DEFAULT_KEEP_HOURS: u64 = 24;

#[derive(Debug, Clone)]
pub struct Config {
    pub max_bytes: usize,
    pub max_lines: usize,
    pub keep_hours: u64,
    pub spill_dir: PathBuf,
    pub state_dir: PathBuf,
}

impl Default for Config {
    fn default() -> Self {
        Self::from_env()
    }
}

impl Config {
    pub fn from_env() -> Self {
        let max_bytes = std::env::var("RSPILL_MAX_BYTES")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .filter(|&v| v >= 512)
            .unwrap_or(DEFAULT_MAX_BYTES);

        let max_lines = std::env::var("RSPILL_MAX_LINES")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .filter(|&v| v >= 10)
            .unwrap_or(DEFAULT_MAX_LINES);

        let keep_hours = std::env::var("RSPILL_KEEP_HOURS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(DEFAULT_KEEP_HOURS);

        let spill_dir = std::env::var_os("RSPILL_SPILL_DIR")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/tmp/rspill/runs"));

        let state_dir = std::env::var_os("RSPILL_STATE_DIR")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .unwrap_or_else(|| PathBuf::from("."))
                    .join(".local/state/rspill")
            });

        Self {
            max_bytes,
            max_lines,
            keep_hours,
            spill_dir,
            state_dir,
        }
    }
}

pub fn env_raw_bypass() -> bool {
    for key in ["RAW", "RSPILL_RAW"] {
        if let Ok(val) = std::env::var(key) {
            let trimmed = val.trim().to_ascii_lowercase();
            if !trimmed.is_empty() && trimmed != "0" && trimmed != "false" {
                return true;
            }
        }
    }
    false
}
