//! Child processes that take over this program's own stdin, stdout, and stderr.
use crate::{Error, Result};
use std::process::{Command, ExitStatus};

/// The status as a shell reports it: 128 more than the signal that ended the process.
fn shell_status(status: ExitStatus) -> u8 {
    #[cfg(unix)]
    let signal = std::os::unix::process::ExitStatusExt::signal(&status);
    #[cfg(not(unix))]
    let signal = None;
    let code = signal.map_or_else(|| status.code().unwrap_or(1), |signal: i32| 128 + signal);
    // Windows has statuses that do not fit, and a failure must not become a success.
    u8::try_from(code).unwrap_or(1)
}

pub fn run(command: &mut Command) -> Result<u8> {
    let status = command.status().map_err(|error| {
        Error(format!("cannot run {}: {error}", command.get_program().to_string_lossy()))
    })?;
    Ok(shell_status(status))
}

/// The bytes of stdout, or what the command said when it failed.
pub fn output(command: &mut Command) -> std::result::Result<Vec<u8>, String> {
    let output = command.output().map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    Ok(output.stdout)
}
