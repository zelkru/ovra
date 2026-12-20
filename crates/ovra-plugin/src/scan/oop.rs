//! Out-of-process scanning through the `ovra-scan` helper binary.

use crate::descriptor::PluginDescriptor;
use crate::error::{PluginError, Result};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Default per-plugin scan budget.
pub const DEFAULT_SCAN_TIMEOUT: Duration = Duration::from_secs(5);

/// Prefix of the result line. Plugins sometimes print to stdout while loading,
/// so the protocol line is tagged and the parser takes the last tagged line.
pub const RESULT_PREFIX: &str = "OVRA-SCAN-RESULT ";

/// Message printed by `ovra-scan`.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScanMessage {
    /// Successful scan.
    Ok(Vec<PluginDescriptor>),
    /// The helper could load nothing from the file.
    Error(String),
}

/// Options for [`scan_out_of_process_with`].
#[derive(Debug, Clone)]
pub struct OopOptions {
    /// Helper executable. `None` looks for `ovra-scan` next to the current exe.
    pub exe: Option<PathBuf>,
    /// Kill the helper after this long.
    pub timeout: Duration,
}

impl Default for OopOptions {
    fn default() -> Self {
        Self {
            exe: None,
            timeout: DEFAULT_SCAN_TIMEOUT,
        }
    }
}

/// Location of the `ovra-scan` binary: next to the current executable, or one
/// directory above it (cargo places test and example binaries in subfolders).
pub fn default_scanner_exe() -> Option<PathBuf> {
    let name = format!("ovra-scan{}", std::env::consts::EXE_SUFFIX);
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let found = [Some(dir), dir.parent()]
        .into_iter()
        .flatten()
        .map(|d| d.join(&name))
        .find(|p| p.is_file());
    found
}

/// Scan one plugin file in a child process with the default 5 second timeout.
pub fn scan_out_of_process(path: &Path, timeout: Duration) -> Result<Vec<PluginDescriptor>> {
    scan_out_of_process_with(path, &OopOptions { exe: None, timeout })
}

/// Scan one plugin file in a child process.
///
/// The child is killed when it exceeds the timeout. A crash, a hang, a missing
/// helper, or garbage output are all reported as errors; the caller decides
/// whether to blocklist the plugin.
pub fn scan_out_of_process_with(
    path: &Path,
    options: &OopOptions,
) -> Result<Vec<PluginDescriptor>> {
    let exe = options
        .exe
        .clone()
        .or_else(default_scanner_exe)
        .ok_or_else(|| PluginError::Scanner("ovra-scan executable not found".into()))?;

    let mut cmd = Command::new(&exe);
    cmd.arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd.spawn()?;
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| PluginError::Scanner("no stdout".into()))?;
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.read_to_end(&mut buf);
        buf
    });

    let deadline = Instant::now() + options.timeout;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            // Dropping the pipe end unblocks the reader.
            let _ = reader.join();
            return Err(PluginError::Timeout(options.timeout));
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let output = reader.join().unwrap_or_default();
    let text = String::from_utf8_lossy(&output);

    let message = text
        .lines()
        .rev()
        .find_map(|l| l.strip_prefix(RESULT_PREFIX))
        .map(serde_json::from_str::<ScanMessage>);
    match message {
        Some(Ok(ScanMessage::Ok(d))) => Ok(d),
        Some(Ok(ScanMessage::Error(e))) => Err(PluginError::Scanner(e)),
        Some(Err(e)) => Err(PluginError::Scanner(format!("invalid output: {e}"))),
        None => Err(PluginError::Scanner(format!(
            "scanner exited with {status} and no result"
        ))),
    }
}
