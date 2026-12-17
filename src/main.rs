mod history;
mod ipc;
mod monitor;
mod service;
mod ui;

use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::history::Entry;

fn main() {
    // Behave like other Unix tools when a pipe closes early (e.g. `notif-history list | head`).
    // SAFETY: restoring the default SIGPIPE disposition has no preconditions.
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }

    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("-h") | Some("--help") | Some("help") => {
            print_help();
            return;
        }
        Some("-V") | Some("--version") => {
            println!("notif-history {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        _ => {}
    }

    rune::set_app_id("notif-history");

    // Rune's agent tooling (headless snapshots, trees, scenes, scripts) drives the UI directly
    // without starting the monitor or the socket service.
    if is_rune_tooling(&args) {
        rune::App::new(ui::spec())
            .window_options(ui::window_options())
            .float_on_open()
            .run();
        return;
    }

    let cmd = args.first().map(String::as_str).unwrap_or("toggle");
    let code = match cmd {
        "service" => match service::run() {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("notif-history: {e}");
                1
            }
        },
        "toggle" => do_show(false),
        "show" => do_show(true),
        "hide" => do_hide(),
        "list" => do_list(args.get(1).map(String::as_str) == Some("--json")),
        "status" => do_status(),
        "quit" => do_quit(),
        other => {
            eprintln!("notif-history: unknown command '{other}'");
            eprintln!("Try 'notif-history --help'.");
            2
        }
    };
    std::process::exit(code);
}

fn is_rune_tooling(args: &[String]) -> bool {
    const FLAGS: &[&str] = &[
        "--snap",
        "--scene",
        "--playground",
        "--variant",
        "--whole-window",
        "--at",
        "--size",
        "--scale",
        "--theme",
        "--script",
        "--frames",
        "--start",
        "--fps",
        "--out",
        "--video",
        "--duration",
        "--keys",
        "--keys-theme",
        "--pointer",
        "--desktop",
        "--tree",
        "--trace",
        "--native",
        "--trace-all",
        "--strip",
        "--crop",
        "--cols",
        "--every",
        "--list-scenes",
        "--first-pixels",
        "--window",
        "--list-windows",
        "--chrome",
        "--hot",
        "--snap-on-patch",
        "--hot-control",
    ];
    args.iter().any(|arg| {
        FLAGS
            .iter()
            .any(|flag| arg == flag || arg.starts_with(&format!("{flag}=")))
    })
}

fn wait_for_service(timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if ipc::is_running() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
}

fn ensure_service() -> Result<(), String> {
    if ipc::is_running() {
        return Ok(());
    }

    // Prefer the user unit when it is installed ...
    let started = Command::new("systemctl")
        .args(["--user", "start", "notif-history.service"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if started && wait_for_service(Duration::from_millis(1200)) {
        return Ok(());
    }

    // ... otherwise start a detached copy of ourselves.
    let exe = std::env::current_exe().map_err(|e| format!("cannot find executable: {e}"))?;
    let mut command = Command::new(exe);
    command
        .arg("service")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // SAFETY: `setsid` is async-signal-safe and runs between fork and exec.
    unsafe {
        command.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let mut child = command
        .spawn()
        .map_err(|e| format!("cannot start service: {e}"))?;

    let deadline = Instant::now() + Duration::from_millis(2500);
    while Instant::now() < deadline {
        if ipc::is_running() {
            return Ok(());
        }
        if let Ok(Some(status)) = child.try_wait() {
            return Err(format!("service exited during startup ({status})"));
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    Err("service did not start listening".into())
}

fn activation_token() -> Option<String> {
    ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"]
        .iter()
        .find_map(|key| std::env::var(key).ok().filter(|t| !t.is_empty()))
}

fn do_show(show_only: bool) -> i32 {
    if let Err(e) = ensure_service() {
        eprintln!("notif-history: {e}");
        return 1;
    }
    let cmd = if show_only { "show" } else { "toggle" };
    let token = activation_token();
    match ipc::request_with_token(cmd, token.as_deref()) {
        Ok(value) if value["ok"].as_bool() == Some(true) => 0,
        Ok(value) => {
            eprintln!(
                "notif-history: {}",
                value["error"].as_str().unwrap_or("request failed")
            );
            1
        }
        Err(e) => {
            eprintln!("notif-history: cannot talk to service: {e}");
            1
        }
    }
}

fn do_hide() -> i32 {
    if !ipc::is_running() {
        return 0;
    }
    if let Err(e) = ipc::request("hide") {
        eprintln!("notif-history: cannot talk to service: {e}");
        return 1;
    }
    0
}

fn do_list(json: bool) -> i32 {
    if !ipc::is_running() {
        eprintln!("notif-history: service is not running");
        return 1;
    }
    let value = match ipc::request("list") {
        Ok(value) => value,
        Err(e) => {
            eprintln!("notif-history: cannot talk to service: {e}");
            return 1;
        }
    };
    let entries: Vec<Entry> = match serde_json::from_value(value["entries"].clone()) {
        Ok(entries) => entries,
        Err(e) => {
            eprintln!("notif-history: invalid response: {e}");
            return 1;
        }
    };
    if json {
        match serde_json::to_string_pretty(&entries) {
            Ok(text) => println!("{text}"),
            Err(e) => {
                eprintln!("notif-history: {e}");
                return 1;
            }
        }
        return 0;
    }
    if entries.is_empty() {
        println!("No missed notifications.");
        return 0;
    }
    let app_w = entries
        .iter()
        .map(|e| e.app.chars().count())
        .max()
        .unwrap_or(0)
        .max(3);
    println!("{:>4}  {:<5}  {:<width$}  SUMMARY", "ID", "TIME", "APP", width = app_w);
    for entry in entries {
        println!(
            "{:>4}  {:<5}  {:<width$}  {}",
            entry.id,
            entry.time,
            entry.app,
            entry.summary,
            width = app_w
        );
    }
    0
}

fn do_status() -> i32 {
    if !ipc::is_running() {
        println!("service: stopped");
        return 1;
    }
    match ipc::request("status") {
        Ok(value) => {
            let visible = value["visible"].as_bool().unwrap_or(false);
            let count = value["count"].as_u64().unwrap_or(0);
            println!("service: running");
            println!("window: {}", if visible { "visible" } else { "hidden" });
            println!("history: {count}");
            0
        }
        Err(e) => {
            eprintln!("notif-history: cannot talk to service: {e}");
            1
        }
    }
}

fn do_quit() -> i32 {
    if !ipc::is_running() {
        return 0;
    }
    match ipc::request("quit") {
        Ok(_) => 0,
        Err(e) => {
            eprintln!("notif-history: cannot talk to service: {e}");
            1
        }
    }
}

fn print_help() {
    println!(
        "notif-history {} — session history for missed notifications (Hokum companion)

Usage:
  notif-history [toggle]       show or hide the history window (starts the service if needed)
  notif-history show           show and focus the history window
  notif-history hide           hide the history window
  notif-history list [--json]  list missed notifications from the running service
  notif-history status         report whether the service and window are running
  notif-history quit           stop the background service (clears session history)
  notif-history service        run the background service in the foreground

Keys in the window:
  ↑/↓ or j/k move · Home/End or g/G top/bottom · PageUp/PageDown
  space or x select · d/Delete dismiss · D dismiss selected · A dismiss all
  q or Esc close the window (history stays in the service)
  Mouse: click a card to select it, right-click to dismiss it, header buttons dismiss groups

Headless Rune tooling:
  notif-history --list-scenes
  notif-history --snap out.png --scene demo|empty|selected|long [--size WxH]
  notif-history --tree out.json --scene selected",
        env!("CARGO_PKG_VERSION")
    );
}
