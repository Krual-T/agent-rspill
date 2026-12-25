use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

#[derive(Debug)]
pub struct RunOutput {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub status: i32,
    pub elapsed: Duration,
}

pub fn system_bash() -> &'static str {
    if Path::new("/bin/bash").exists() {
        "/bin/bash"
    } else if Path::new("/usr/bin/bash").exists() {
        "/usr/bin/bash"
    } else {
        "bash"
    }
}

pub fn run_shell(command: &str, cwd: Option<&Path>) -> std::io::Result<RunOutput> {
    let start = Instant::now();
    let mut cmd = Command::new(system_bash());
    cmd.arg("-c").arg(command).stdin(Stdio::inherit());
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    let output: Output = cmd.output()?;
    let status = output.status.code().unwrap_or(1);
    Ok(RunOutput {
        stdout: output.stdout,
        stderr: output.stderr,
        status,
        elapsed: start.elapsed(),
    })
}

pub fn passthrough_shell(args: &[String]) -> i32 {
    match Command::new(system_bash()).args(args).status() {
        Ok(status) => status.code().unwrap_or(1),
        Err(e) => {
            eprintln!("rspill: failed to execute {}: {e}", system_bash());
            1
        }
    }
}
