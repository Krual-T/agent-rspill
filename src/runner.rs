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

pub fn run_shell(command: &str, cwd: Option<&Path>) -> std::io::Result<RunOutput> {
    let start = Instant::now();
    let mut cmd = Command::new("bash");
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
