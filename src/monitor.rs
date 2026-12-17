//! Watches the session bus for notification traffic and keeps the in-memory history.
//!
//! A monitor connection (`BecomeMonitor` with no rules) sees every message on the bus:
//!
//! - `Notify` method calls are paired with their method returns to learn the notification id
//!   Hokum assigned. A notification enters history only once that reply arrives, unless it is
//!   `transient` (Omarchy's HUD/OSD convention: never kept in history).
//! - `ActionInvoked(id, key)` and `NotificationClosed(id, Dismissed=2)` are explicit user
//!   interactions, so the entry is removed. `Expired=1` (timed out, dropped by DND/routing, or
//!   held) and `Closed=3` (app closed it or a tagged update replaced it) keep the entry: the
//!   user never acted on it.
//! - An early dismissal that arrives before the `Notify` reply is remembered briefly so the
//!   entry is never added.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use zbus::blocking::{Connection, MessageIterator};
use zbus::message::{Message, Type};
use zbus::zvariant::OwnedValue;

use crate::history::{Entry, History, clock_now};

const IFACE: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
const MAX_PENDING: usize = 4096;
const MAX_EARLY_CLOSED: usize = 512;

pub type Wake = Box<dyn Fn() + Send>;

#[derive(Debug, Clone)]
struct PendingNotify {
    app: String,
    summary: String,
    body: String,
    urgency: u8,
    tag: Option<String>,
    transient: bool,
}

#[derive(Default)]
struct State {
    /// `(caller unique name, Notify call serial)` -> parsed notification waiting for its id.
    pending: HashMap<(String, u32), PendingNotify>,
    /// Notification ids dismissed before their `Notify` reply was seen -> close reason.
    early_closed: HashMap<u32, u32>,
}

fn hint<T: TryFrom<OwnedValue>>(hints: &HashMap<String, OwnedValue>, key: &str) -> Option<T> {
    hints
        .get(key)
        .and_then(|v| v.try_clone().ok())
        .and_then(|v| T::try_from(v).ok())
}

/// Keeps app names tidy like Hokum's `apps::clean`: no control characters, collapsed spaces,
/// trimmed, capped at 80 characters.
fn clean_app(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for ch in name.chars().map(|c| if c.is_control() { ' ' } else { c }) {
        if ch == ' ' && (out.is_empty() || out.ends_with(' ')) {
            continue;
        }
        out.push(ch);
    }
    let out = out.trim_end();
    match out.char_indices().nth(80) {
        Some((i, _)) => out[..i].trim_end().to_owned(),
        None => out.to_owned(),
    }
}

/// Bodies may carry the notification spec's small markup subset; the list shows plain text.
fn plain(body: &str) -> String {
    let mut out = String::with_capacity(body.len());
    let mut tag = false;
    for ch in body.chars() {
        match ch {
            '<' => tag = true,
            '>' if tag => tag = false,
            _ if !tag => out.push(ch),
            _ => {}
        }
    }
    let out = out
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&amp;", "&");
    let out = out.trim();
    // Very long bodies read as a preview.
    match out.char_indices().nth(280) {
        Some((i, _)) => format!("{}…", out[..i].trim_end()),
        None => out.to_owned(),
    }
}

fn parse_notify(msg: &Message) -> Option<PendingNotify> {
    let (app_name, _replaces_id, _app_icon, summary, body, _actions, hints, _expire_timeout): (
        String,
        u32,
        String,
        String,
        String,
        Vec<String>,
        HashMap<String, OwnedValue>,
        i32,
    ) = msg.body().deserialize().ok()?;

    let transient = hint::<bool>(&hints, "transient").unwrap_or(false);
    let urgency = hint::<u8>(&hints, "urgency")
        .or_else(|| {
            hint::<i32>(&hints, "urgency").and_then(|v| u8::try_from(v).ok())
        })
        .unwrap_or(1);
    let tag = hint::<String>(&hints, "x-dunst-stack-tag")
        .or_else(|| hint::<String>(&hints, "x-canonical-private-synchronous"))
        .filter(|t| !t.is_empty());

    let app = {
        let app = clean_app(&app_name);
        if !app.is_empty() {
            app
        } else {
            let desktop = hint::<String>(&hints, "desktop-entry")
                .map(|d| clean_app(&d))
                .unwrap_or_default();
            if desktop.is_empty() {
                "Notification".to_owned()
            } else {
                desktop
            }
        }
    };

    Some(PendingNotify {
        app,
        summary: plain(&summary),
        body: plain(&body),
        urgency,
        tag,
        transient,
    })
}

fn remember_early_close(state: &mut State, id: u32, reason: u32) {
    if state.early_closed.len() >= MAX_EARLY_CLOSED {
        state.early_closed.clear();
    }
    state.early_closed.insert(id, reason);
}

fn remove_or_remember(id: u32, history: &Mutex<History>, state: &mut State, wake: &Wake) {
    let removed = history
        .lock()
        .map(|mut h| h.remove(id))
        .unwrap_or(false);
    if removed {
        wake();
    } else {
        // Dismissed before its Notify reply was recorded: make sure it never shows up.
        remember_early_close(state, id, 2);
    }
}

fn on_message(msg: &Message, history: &Mutex<History>, state: &mut State, wake: &Wake) {
    let header = msg.header();
    match msg.message_type() {
        Type::MethodCall => {
            let is_notify = header.member().map(|m| m.as_str()) == Some("Notify")
                && (header.interface().map(|i| i.as_str()) == Some(IFACE)
                    || header.path().map(|p| p.as_str()) == Some(PATH));
            if !is_notify {
                return;
            }
            let Some(sender) = header.sender().map(ToString::to_string) else {
                return;
            };
            let Some(pending) = parse_notify(msg) else {
                return;
            };
            if state.pending.len() >= MAX_PENDING {
                state.pending.clear();
            }
            state
                .pending
                .insert((sender, msg.primary_header().serial_num().get()), pending);
        }
        Type::MethodReturn => {
            let Some(dest) = header.destination().map(ToString::to_string) else {
                return;
            };
            let Some(serial) = header.reply_serial().map(|n| n.get()) else {
                return;
            };
            let Some(pending) = state.pending.remove(&(dest, serial)) else {
                return;
            };
            if pending.transient {
                return;
            }
            let Ok(id) = msg.body().deserialize::<u32>() else {
                return;
            };
            if let Some(reason) = state.early_closed.remove(&id)
                && reason == 2
            {
                return;
            }
            let entry = Entry {
                id,
                app: pending.app,
                summary: pending.summary,
                body: pending.body,
                time: clock_now(),
                urgency: pending.urgency,
                tag: pending.tag,
            };
            if let Ok(mut h) = history.lock() {
                h.record(entry);
            }
            wake();
        }
        Type::Error => {
            // A rejected Notify frees its pending slot; the notification was never shown.
            if let (Some(dest), Some(serial)) = (
                header.destination().map(ToString::to_string),
                header.reply_serial().map(|n| n.get()),
            ) {
                state.pending.remove(&(dest, serial));
            }
        }
        Type::Signal => {
            if header.interface().map(|i| i.as_str()) != Some(IFACE) {
                return;
            }
            match header.member().map(|m| m.as_str()) {
                Some("NotificationClosed") => {
                    if let Ok((id, reason)) = msg.body().deserialize::<(u32, u32)>()
                        && reason == 2
                    {
                        remove_or_remember(id, history, state, wake);
                    }
                }
                Some("ActionInvoked") => {
                    if let Ok((id, _key)) = msg.body().deserialize::<(u32, String)>() {
                        remove_or_remember(id, history, state, wake);
                    }
                }
                _ => {}
            }
        }
    }
}

fn monitor_once(history: &Mutex<History>, wake: &Wake) -> Result<(), String> {
    let conn = Connection::session().map_err(|e| e.to_string())?;
    conn.call_method(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        Some("org.freedesktop.DBus.Monitoring"),
        "BecomeMonitor",
        &(&[] as &[&str], 0u32),
    )
    .map_err(|e| e.to_string())?;

    let mut state = State::default();
    for msg in MessageIterator::from(conn) {
        match msg {
            Ok(msg) => on_message(&msg, history, &mut state, wake),
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(())
}

fn run(history: Arc<Mutex<History>>, wake: Wake) {
    loop {
        if let Err(e) = monitor_once(&history, &wake) {
            eprintln!("notif-history: notification monitor: {e}");
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// Starts the monitor thread. It reconnects every second if the bus or monitor drops.
pub fn spawn(history: Arc<Mutex<History>>, wake: Wake) {
    let spawned = std::thread::Builder::new()
        .name("notif-history-monitor".into())
        .spawn(move || run(history, wake));
    if let Err(e) = spawned {
        eprintln!("notif-history: cannot start notification monitor: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_strips_markup_and_entities() {
        assert_eq!(
            plain("  <b>Bold</b> &amp; <i>nice</i> &lt;3  "),
            "Bold & nice <3"
        );
        assert_eq!(plain("<a href=\"x\">link</a>"), "link");
    }

    #[test]
    fn plain_caps_long_bodies() {
        let long = "a".repeat(400);
        let out = plain(&long);
        assert_eq!(out.chars().count(), 281);
        assert!(out.ends_with('…'));
    }

    #[test]
    fn app_names_are_cleaned() {
        assert_eq!(clean_app("  Slack \t  Desktop  "), "Slack Desktop");
        assert_eq!(clean_app(""), "");
        assert_eq!(clean_app(&"x".repeat(100)).chars().count(), 80);
    }
}
