use crate::config::Config;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub fn spill_bytes(bytes: &[u8], cfg: &Config) -> std::io::Result<PathBuf> {
    fs::create_dir_all(&cfg.spill_dir)?;
    let _ = fs::set_permissions(&cfg.spill_dir, PermissionsExt::from_mode(0o700));

    // Lightweight opportunistically-bounded TTL cleanup so /tmp/rspill/runs stays tidy.
    let _ = maybe_auto_clean(&cfg.spill_dir, cfg.keep_hours);

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let stamp = format_utc_stamp(now.as_secs());
    let pid = std::process::id();
    let mut attempt = 0u32;
    loop {
        let suffix = (now.subsec_nanos() as u64).wrapping_add(attempt as u64);
        let name = format!("{stamp}-{pid}-{:08x}.txt", suffix & 0xffff_ffff);
        let path = cfg.spill_dir.join(name);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut f) => {
                let _ = fs::set_permissions(&path, PermissionsExt::from_mode(0o600));
                f.write_all(bytes)?;
                f.flush()?;
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && attempt < 16 => {
                attempt += 1;
            }
            Err(e) => return Err(e),
        }
    }
}

fn maybe_auto_clean(dir: &Path, keep_hours: u64) -> std::io::Result<()> {
    if keep_hours == 0 {
        return Ok(());
    }
    let now = SystemTime::now();
    let cutoff = now
        .checked_sub(Duration::from_secs(keep_hours.saturating_mul(3600)))
        .unwrap_or(UNIX_EPOCH);
    let mut inspected = 0usize;
    for entry in fs::read_dir(dir)? {
        inspected += 1;
        if inspected > 64 {
            break;
        }
        if let Ok(e) = entry {
            if let Ok(meta) = e.metadata() {
                if meta.is_file() && meta.modified().map(|t| t < cutoff).unwrap_or(false) {
                    let _ = fs::remove_file(e.path());
                }
            }
        }
    }
    Ok(())
}

pub fn clean_older_than(cfg: &Config, hours: u64) -> std::io::Result<usize> {
    if !cfg.spill_dir.exists() {
        return Ok(0);
    }
    let cutoff = SystemTime::now()
        .checked_sub(Duration::from_secs(hours.saturating_mul(3600)))
        .unwrap_or(UNIX_EPOCH);
    let mut removed = 0usize;
    for entry in fs::read_dir(&cfg.spill_dir)? {
        let e = entry?;
        if let Ok(meta) = e.metadata() {
            let expired = hours == 0 || meta.modified().map(|t| t < cutoff).unwrap_or(false);
            if meta.is_file() && expired {
                let _ = fs::remove_file(e.path());
                removed += 1;
            }
        }
    }
    Ok(removed)
}

/// Format unix timestamp as compact UTC `YYYYMMDD-HHMMSS` without external datetime crates.
fn format_utc_stamp(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hour = rem / 3600;
    let min = (rem % 3600) / 60;
    let sec = rem % 60;

    // Howard Hinnant's civil-from-days algorithm
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    format!("{year:04}{m:02}{d:02}-{hour:02}{min:02}{sec:02}")
}
