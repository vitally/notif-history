//! Unix-socket control channel between the `notif-history` CLI and the background service.
//!
//! One command per connection, one JSON line back:
//! `show`, `hide`, `toggle`, `status`, `list`, `quit`.

use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rune::AppHandle;
use serde_json::{Value, json};

use crate::history::History;
use crate::ui::Ui;

const SOCKET_NAME: &str = "notif-history.sock";

/// `$XDG_RUNTIME_DIR/notif-history.sock`, falling back to `/tmp` when unset or too long for a
/// Unix socket address.
pub fn socket_path() -> PathBuf {
    if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR")
        && !dir.is_empty()
    {
        let path = PathBuf::from(&dir).join(SOCKET_NAME);
        if path.as_os_str().as_bytes().len() < 100 {
            return path;
        }
    }
    // SAFETY: getuid has no preconditions.
    let uid = unsafe { libc::getuid() };
    PathBuf::from(format!("/tmp/notif-history-{uid}.sock"))
}

fn request_line(line: &str, timeout: Duration) -> io::Result<Value> {
    let path = socket_path();
    let mut stream = UnixStream::connect(&path)?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;
    stream.write_all(format!("{line}\n").as_bytes())?;
    stream.flush()?;
    let mut reader = BufReader::new(stream);
    let mut reply = String::new();
    reader.read_line(&mut reply)?;
    if reply.trim().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "empty response from service",
        ));
    }
    serde_json::from_str(&reply).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

/// Sends one command to a running service and returns its JSON response.
pub fn request(cmd: &str) -> io::Result<Value> {
    request_line(cmd, Duration::from_secs(5))
}

/// Like [`request`], forwarding a compositor activation token for `show`/`toggle` so the window
/// can take keyboard focus when launched from a global shortcut.
pub fn request_with_token(cmd: &str, token: Option<&str>) -> io::Result<Value> {
    match token.filter(|t| !t.is_empty()) {
        Some(token) => {
            let line = json!({ "cmd": cmd, "token": token }).to_string();
            request_line(&line, Duration::from_secs(5))
        }
        None => request(cmd),
    }
}

/// Whether a service is accepting connections on the socket.
pub fn is_running() -> bool {
    UnixStream::connect(socket_path()).is_ok()
}

/// Waits briefly for the window host to apply a show/hide request so follow-up commands and
/// `status` see the new state.
fn wait_visible(handle: &AppHandle<Ui>, want: bool) {
    let deadline = Instant::now() + Duration::from_millis(300);
    while handle.is_visible() != want && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn show_window(handle: &AppHandle<Ui>, token: Option<String>) {
    handle.update(|ui, tx| {
        ui.on_open();
        if !ui.entries.is_empty() {
            // A reused window may keep its scroll offset from the last time it was open.
            tx.scroll_to_y("list", 0.0);
        }
    });
    match token {
        Some(token) => handle.activate(token),
        None => handle.open(),
    }
    wait_visible(handle, true);
}

fn parse_request(line: &str) -> (String, Option<String>) {
    if line.starts_with('{') {
        if let Ok(value) = serde_json::from_str::<Value>(line) {
            let cmd = value["cmd"].as_str().unwrap_or_default().to_owned();
            let token = value["token"]
                .as_str()
                .filter(|t| !t.is_empty())
                .map(str::to_owned);
            return (cmd, token);
        }
    }
    (line.to_owned(), None)
}

fn bind(path: &Path) -> io::Result<UnixListener> {
    if path.exists() {
        if UnixStream::connect(path).is_ok() {
            return Err(io::Error::new(
                io::ErrorKind::AddrInUse,
                "notif-history service is already running",
            ));
        }
        // Stale socket from a previous run that exited without cleaning up.
        let _ = std::fs::remove_file(path);
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let listener = UnixListener::bind(path)?;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    Ok(listener)
}

fn handle_client(
    mut stream: UnixStream,
    handle: &AppHandle<Ui>,
    history: &Arc<Mutex<History>>,
) -> io::Result<bool> {
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;

    let mut line = String::new();
    {
        let mut reader = BufReader::new(stream.try_clone()?);
        reader.read_line(&mut line)?;
    }
    let (cmd, token) = parse_request(line.trim());

    let (reply, quit) = match cmd.as_str() {
        "show" => {
            show_window(handle, token);
            (json!({ "ok": true }), false)
        }
        "hide" => {
            handle.hide();
            wait_visible(handle, false);
            (json!({ "ok": true }), false)
        }
        "toggle" => {
            if handle.is_visible() {
                handle.hide();
                wait_visible(handle, false);
            } else {
                show_window(handle, token);
            }
            (json!({ "ok": true }), false)
        }
        "status" => {
            let count = history.lock().map(|h| h.len()).unwrap_or(0);
            (
                json!({ "ok": true, "visible": handle.is_visible(), "count": count }),
                false,
            )
        }
        "list" => {
            let entries = history
                .lock()
                .map(|h| h.snapshot())
                .unwrap_or_default();
            (json!({ "ok": true, "entries": entries }), false)
        }
        "quit" => (json!({ "ok": true }), true),
        _ => (
            json!({ "ok": false, "error": format!("unknown command: {cmd}") }),
            false,
        ),
    };

    let text = format!("{}\n", reply);
    stream.write_all(text.as_bytes())?;
    stream.flush()?;
    if quit {
        handle.quit();
    }
    Ok(quit)
}

/// Binds the socket and serves commands from a background thread. Binding happens before this
/// returns, so callers can connect as soon as it succeeds.
pub fn spawn_server(
    handle: AppHandle<Ui>,
    history: Arc<Mutex<History>>,
    path: PathBuf,
) -> io::Result<std::thread::JoinHandle<()>> {
    let listener = bind(&path)?;
    std::thread::Builder::new()
        .name("notif-history-ipc".into())
        .spawn(move || {
            for incoming in listener.incoming() {
                let stream = match incoming {
                    Ok(stream) => stream,
                    Err(_) => continue,
                };
                match handle_client(stream, &handle, &history) {
                    Ok(true) => break,
                    Ok(false) => {}
                    Err(_) => {}
                }
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_plain_and_json_requests() {
        assert_eq!(parse_request("show"), ("show".to_owned(), None));
        let (cmd, token) = parse_request(r#"{"cmd":"toggle","token":"abc-123"}"#);
        assert_eq!(cmd, "toggle");
        assert_eq!(token.as_deref(), Some("abc-123"));
        assert_eq!(
            parse_request(r#"{"cmd":"show","token":""}"#),
            ("show".to_owned(), None)
        );
        assert_eq!(parse_request("bogus"), ("bogus".to_owned(), None));
    }
}
