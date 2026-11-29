//! The Go server embedded in the executable: unpacking it into
//! `data/runtime/` and running it as a child process tied to the client.

use std::fs::File;
use std::io::{self, BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use serde::Deserialize;

use crate::paths::DataDirs;

/// The server binary built by `build.rs`.
static SERVER_BIN: &[u8] = include_bytes!(env!("TTRPG_CORE_SERVER_BIN_PATH"));

const SERVER_FILE: &str = if cfg!(windows) {
    "ttrpg-core-server.exe"
} else {
    "ttrpg-core-server"
};

/// How long the server may take to start serving.
const READY_TIMEOUT: Duration = Duration::from_secs(30);
/// How long the server may take to stop after its stdin closes.
const STOP_TIMEOUT: Duration = Duration::from_secs(5);

/// Writes `bytes` to `runtime/<server file>` unless an identical file is
/// already there, and returns its path.
pub fn unpack(runtime: &Path, bytes: &[u8]) -> io::Result<PathBuf> {
    let path = runtime.join(SERVER_FILE);
    if std::fs::read(&path).is_ok_and(|existing| existing == bytes) {
        return Ok(path);
    }
    let tmp = path.with_extension("new");
    std::fs::write(&tmp, bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))?;
    }
    std::fs::rename(&tmp, &path)?;
    Ok(path)
}

/// Starts `cmd`. On Linux a fork in another thread can briefly hold the
/// just-written binary open for writing, and exec then fails with "text file
/// busy" (ETXTBSY); a few short retries get past it.
fn spawn(cmd: &mut Command) -> io::Result<std::process::Child> {
    const TEXT_FILE_BUSY: i32 = 26;
    let mut tries = 0;
    loop {
        match cmd.spawn() {
            Err(e) if cfg!(unix) && e.raw_os_error() == Some(TEXT_FILE_BUSY) && tries < 10 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(50));
            }
            other => return other,
        }
    }
}

/// The JSON line a server started with `-host` prints once it serves.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ready {
    pub base_url: String,
    /// Set on the first run, before the GM account exists.
    #[serde(default)]
    pub setup_token: Option<String>,
    /// One-time GM sign-in token, set once the GM account exists.
    #[serde(default)]
    pub gm_token: Option<String>,
    /// Hex SHA-256 of the certificate players see; set when TLS is on.
    #[serde(default)]
    pub cert_sha256: Option<String>,
}

/// Who can reach the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exposure {
    /// Only this computer, over plain HTTP.
    Local,
    /// The local network too, over HTTPS with a self-signed certificate;
    /// port 0 picks a free one.
    Lan { port: u16 },
}

/// Parses a stdout line; anything but a ready line gives `None`.
pub fn parse_ready(line: &str) -> Option<Ready> {
    #[derive(Deserialize)]
    struct Line {
        event: String,
        #[serde(flatten)]
        ready: Ready,
    }
    let line: Line = serde_json::from_str(line).ok()?;
    (line.event == "ready").then_some(line.ready)
}

/// A running server. Dropping it closes the server's stdin, which makes the
/// server shut down; it is killed if it does not exit in time.
pub struct ServerProcess {
    child: Child,
    stdin: Option<ChildStdin>,
}

impl ServerProcess {
    /// Unpacks and starts the embedded server and waits until it serves.
    pub fn start(dirs: &DataDirs, exposure: Exposure) -> Result<(Self, Ready)> {
        let exe = unpack(&dirs.runtime, SERVER_BIN)
            .with_context(|| format!("unpack the server into {}", dirs.runtime.display()))?;
        let log_path = dirs.logs.join("server.log");
        // Appends, so a restart for the LAN keeps the earlier run's log.
        let log = File::options()
            .create(true)
            .append(true)
            .open(&log_path)
            .with_context(|| format!("open {}", log_path.display()))?;

        let mut cmd = Command::new(&exe);
        cmd.arg("-host").arg("-data-dir").arg(&dirs.server);
        match exposure {
            Exposure::Local => cmd.args(["-http-addr", "127.0.0.1:0", "-tls", "off"]),
            Exposure::Lan { port } => cmd
                .args(["-http-addr", &format!(":{port}")])
                .args(["-tls", "auto"]),
        };
        cmd.current_dir(&dirs.root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::from(log));
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = spawn(&mut cmd).with_context(|| format!("start {}", exe.display()))?;

        let stdout = child.stdout.take().context("server stdout is piped")?;
        let (tx, rx) = mpsc::channel();
        thread::Builder::new()
            .name("server-stdout".into())
            .spawn(move || {
                // Keep reading after the ready line so the pipe never fills up.
                for line in BufReader::new(stdout).lines() {
                    let Ok(line) = line else { break };
                    if let Some(ready) = parse_ready(&line) {
                        let _ = tx.send(ready);
                    }
                }
            })
            .context("spawn the server stdout reader")?;

        let stdin = child.stdin.take();
        let mut process = Self { child, stdin };
        match rx.recv_timeout(READY_TIMEOUT) {
            Ok(ready) => Ok((process, ready)),
            Err(_) => {
                process.stop();
                bail!(
                    "the server did not start; details in {}",
                    log_path.display()
                )
            }
        }
    }

    fn stop(&mut self) {
        drop(self.stdin.take());
        let deadline = Instant::now() + STOP_TIMEOUT;
        while Instant::now() < deadline {
            match self.child.try_wait() {
                Ok(Some(_)) => return,
                Ok(None) => thread::sleep(Duration::from_millis(50)),
                Err(_) => break,
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for ServerProcess {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_ready_line() {
        let ready =
            parse_ready(r#"{"event":"ready","baseUrl":"http://127.0.0.1:5000","gmToken":"abc"}"#)
                .unwrap();
        assert_eq!(ready.base_url, "http://127.0.0.1:5000");
        assert_eq!(ready.gm_token.as_deref(), Some("abc"));
        assert_eq!(ready.setup_token, None);
    }

    #[test]
    fn ignores_other_lines() {
        assert_eq!(parse_ready("First run: create the GM account"), None);
        assert_eq!(parse_ready(r#"{"event":"other","baseUrl":"x"}"#), None);
    }

    #[test]
    fn unpack_writes_once_and_replaces_changed_files() {
        let dir = std::env::temp_dir().join(format!("ttrpg-core-unpack-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = unpack(&dir, b"one").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"one");
        let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
        assert_eq!(unpack(&dir, b"one").unwrap(), path);
        assert_eq!(
            std::fs::metadata(&path).unwrap().modified().unwrap(),
            modified
        );
        unpack(&dir, b"two").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"two");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn embedded_server_is_present() {
        assert!(
            SERVER_BIN.len() > 1024 * 1024,
            "the server binary looks empty"
        );
    }
}
