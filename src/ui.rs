//! The notification history window, drawn with Rune in Hokum's `omarchy` theme.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use rune::{
    AppSpec, Color, Cursor, Cx, El, Key, KeyEvent, ScrollSpec, TextStyle, Tx, WindowOptions, col,
    el, row, text,
};

use crate::history::{Entry, History};

pub const SIZE: (f32, f32) = (620.0, 700.0);

struct Palette {
    bg: Color,
    raised: Color,
    selection: Color,
    border: Color,
    text: Color,
    muted: Color,
    faint: Color,
    accent: Color,
    danger: Color,
}

fn palette() -> Palette {
    let hex = |s: &str| rune::color::hex(s).expect("valid hex colour");
    Palette {
        bg: hex("#121212"),
        raised: hex("#1e1e1e"),
        selection: hex("#2a2a2a"),
        border: hex("#333333"),
        text: hex("#bebebe"),
        muted: hex("#8a8a8d"),
        faint: hex("#555555"),
        accent: hex("#e68e0d"),
        danger: hex("#D35F5F"),
    }
}

fn mono(size: f32, weight: f32) -> TextStyle {
    TextStyle::new(size, weight).mono()
}

pub struct Ui {
    pub entries: Vec<Entry>,
    pub cursor: usize,
    pub selected: BTreeSet<u32>,
    pub history: Option<Arc<Mutex<History>>>,
}

impl Ui {
    pub fn service(history: Arc<Mutex<History>>) -> Self {
        let entries = history
            .lock()
            .map(|h| h.snapshot())
            .unwrap_or_default();
        Ui {
            entries,
            cursor: 0,
            selected: BTreeSet::new(),
            history: Some(history),
        }
    }

    /// Refreshes from the shared history, keeping the cursor on the same notification when it
    /// still exists and dropping selections whose entries are gone.
    pub fn reload_from_history(&mut self) {
        let Some(history) = &self.history else {
            return;
        };
        let entries = match history.lock() {
            Ok(h) => h.snapshot(),
            Err(_) => return,
        };
        let current_id = self.entries.get(self.cursor).map(|e| e.id);
        self.entries = entries;
        self.selected
            .retain(|id| self.entries.iter().any(|e| e.id == *id));
        self.cursor = match current_id.and_then(|id| self.entries.iter().position(|e| e.id == id)) {
            Some(pos) => pos,
            None => self.cursor.min(self.entries.len().saturating_sub(1)),
        };
        if self.entries.is_empty() {
            self.cursor = 0;
            self.selected.clear();
        }
    }

    pub fn reset_view(&mut self) {
        self.cursor = 0;
        self.selected.clear();
    }

    /// Called when the window is brought up from the service: fresh history, top of the list.
    pub fn on_open(&mut self) {
        self.reload_from_history();
        self.reset_view();
    }

    pub fn click_row(&mut self, id: u32) -> bool {
        let Some(pos) = self.entries.iter().position(|e| e.id == id) else {
            return false;
        };
        self.cursor = pos;
        if !self.selected.remove(&id) {
            self.selected.insert(id);
        }
        true
    }

    pub fn toggle_current(&mut self) -> bool {
        let Some(id) = self.entries.get(self.cursor).map(|e| e.id) else {
            return false;
        };
        if !self.selected.remove(&id) {
            self.selected.insert(id);
        }
        true
    }

    fn drop_ids(&mut self, ids: &BTreeSet<u32>) -> bool {
        if ids.is_empty() {
            return false;
        }
        let current_id = self.entries.get(self.cursor).map(|e| e.id);
        let before = self.entries.len();
        self.entries.retain(|e| !ids.contains(&e.id));
        if self.entries.len() == before {
            return false;
        }
        self.selected.retain(|id| !ids.contains(id));
        if let Some(history) = &self.history
            && let Ok(mut h) = history.lock()
        {
            h.remove_many(ids);
        }
        // Keep the cursor on the same notification while it survives; otherwise it lands on the
        // next one in place (or the new last row).
        self.cursor = match current_id.and_then(|id| self.entries.iter().position(|e| e.id == id)) {
            Some(pos) => pos,
            None => self.cursor.min(self.entries.len().saturating_sub(1)),
        };
        true
    }

    pub fn dismiss_id(&mut self, id: u32) -> bool {
        self.drop_ids(&BTreeSet::from([id]))
    }

    pub fn dismiss_current(&mut self) -> bool {
        match self.entries.get(self.cursor).map(|e| e.id) {
            Some(id) => self.dismiss_id(id),
            None => false,
        }
    }

    pub fn dismiss_selected(&mut self) -> bool {
        let ids = self.selected.clone();
        self.drop_ids(&ids)
    }

    pub fn dismiss_all(&mut self) -> bool {
        let had = !self.entries.is_empty();
        self.entries.clear();
        self.selected.clear();
        self.cursor = 0;
        if let Some(history) = &self.history
            && let Ok(mut h) = history.lock()
        {
            h.clear();
        }
        had
    }
}

pub fn init() -> Ui {
    Ui {
        entries: demo_entries(),
        cursor: 0,
        selected: BTreeSet::new(),
        history: None,
    }
}

fn demo_entries() -> Vec<Entry> {
    vec![
        Entry {
            id: 4,
            app: "Slack".into(),
            summary: "Dax".into(),
            body: "hokum looks sick, ship it before anyone sees the make ones".into(),
            time: "19:40".into(),
            urgency: 1,
            tag: None,
        },
        Entry {
            id: 3,
            app: "Battery".into(),
            summary: "Battery critically low".into(),
            body: "4% remaining. Plug in now or the session will suspend.".into(),
            time: "19:40".into(),
            urgency: 2,
            tag: None,
        },
        Entry {
            id: 2,
            app: "Firefox".into(),
            summary: "Download complete".into(),
            body: "notif-history-x86_64.tar.gz · 4.2 MB".into(),
            time: "19:38".into(),
            urgency: 1,
            tag: None,
        },
        Entry {
            id: 1,
            app: "omarchy".into(),
            summary: "Screenshot saved and copied".into(),
            body: "2560 × 1600 · 1.4 MB".into(),
            time: "19:31".into(),
            urgency: 1,
            tag: None,
        },
    ]
}

fn long_entries() -> Vec<Entry> {
    let samples: [(&str, &str, &str, u8, &str); 12] = [
        (
            "Slack",
            "Dax",
            "hokum looks sick, ship it before anyone sees the make ones",
            1,
            "19:40",
        ),
        (
            "Battery",
            "Battery critically low",
            "4% remaining. Plug in now or the session will suspend.",
            2,
            "19:40",
        ),
        (
            "Firefox",
            "Download complete",
            "notif-history-x86_64.tar.gz · 4.2 MB",
            1,
            "19:38",
        ),
        (
            "Signal",
            "Mira",
            "Are we still on for dinner? I can push it to eight if that helps with your evening.",
            1,
            "19:35",
        ),
        (
            "omarchy",
            "Screenshot saved and copied",
            "2560 × 1600 · 1.4 MB",
            1,
            "19:31",
        ),
        (
            "Thunderbird",
            "Weekly digest",
            "Five threads mention the release checklist, the notification history idea, and the upcoming theme cleanup.",
            1,
            "19:22",
        ),
        (
            "Printer",
            "Ink low",
            "Cyan cartridge is below 10%. Order a replacement before the next print run.",
            1,
            "19:10",
        ),
        (
            "systemd",
            "Backup finished",
            "Nightly snapshot completed in 42 seconds.",
            0,
            "18:58",
        ),
        (
            "Updates",
            "System update available",
            "Restart when convenient to finish installing 14 packages.",
            2,
            "18:45",
        ),
        (
            "Music",
            "Now playing",
            "Tycho · Awake",
            0,
            "18:30",
        ),
        (
            "Calendar",
            "Standup in 10 minutes",
            "Weekly planning in the small room.",
            1,
            "18:20",
        ),
        (
            "Ghostty",
            "Build finished",
            "cargo build --release exited with status 0.",
            0,
            "18:02",
        ),
    ];
    let count = samples.len() as u32;
    samples
        .into_iter()
        .enumerate()
        .map(|(i, (app, summary, body, urgency, time))| Entry {
            id: count - i as u32,
            app: app.into(),
            summary: summary.into(),
            body: body.into(),
            time: time.into(),
            urgency,
            tag: None,
        })
        .collect()
}

fn scene_demo(s: &mut Ui) {
    s.entries = demo_entries();
    s.cursor = 0;
    s.selected.clear();
}

fn scene_empty(s: &mut Ui) {
    s.entries.clear();
    s.cursor = 0;
    s.selected.clear();
}

fn scene_selected(s: &mut Ui) {
    if s.entries.len() >= 3 {
        s.selected.insert(s.entries[0].id);
        s.selected.insert(s.entries[2].id);
        s.cursor = 1;
    }
}

fn scene_long(s: &mut Ui) {
    s.entries = long_entries();
    s.cursor = 0;
    s.selected.clear();
}

pub fn spec() -> AppSpec<Ui> {
    AppSpec {
        min_size: Some(SIZE),
        scenes: &[
            ("demo", scene_demo),
            ("empty", scene_empty),
            ("selected", scene_selected),
            ("long", scene_long),
        ],
        fonts: rune_theme_opencode::FONTS,
        families: rune_theme_opencode::FAMILIES,
        on_key: Some(on_key),
        ..AppSpec::new("Notifications", SIZE, init, view)
    }
}

pub fn window_options() -> WindowOptions {
    WindowOptions {
        min_size: Some(SIZE),
        max_size: Some(SIZE),
        resizable: false,
        ..WindowOptions::default()
    }
}

pub fn on_close(s: &mut Ui, _tx: &mut Tx) {
    s.reset_view();
}

fn reveal_cursor(s: &Ui, tx: &mut Tx) {
    if let Some(entry) = s.entries.get(s.cursor) {
        tx.scroll_into_view(format!("row-{}", entry.id));
    }
}

pub fn view(s: &Ui, _cx: &mut Cx<Ui>) -> El {
    let p = palette();
    let body = if s.entries.is_empty() {
        empty_state(&p)
    } else {
        let mut list = col()
            .key("list")
            .w_full()
            .grow(1.0)
            .shrink()
            .min_h(0.0)
            .gap(8.0)
            .scroll(ScrollSpec { stick_bottom: false })
            .scroll_edge_fade(12.0)
            .instant_changes();
        for (i, entry) in s.entries.iter().enumerate() {
            list = list.child(card(entry, i == s.cursor, s.selected.contains(&entry.id), &p));
        }
        list
    };
    col()
        .key("app")
        .w_full()
        .h_full()
        .fill(p.bg)
        .padding(18.0)
        .gap(12.0)
        .instant_changes()
        .child(header(s, &p))
        .child(body)
        .child(footer(&p))
}

fn header(s: &Ui, p: &Palette) -> El {
    let n = s.entries.len();
    let sel = s.selected.len();
    let subtitle = match n {
        0 => "Nothing missed · kept for this session".to_owned(),
        1 => "1 missed · kept for this session".to_owned(),
        n => format!("{n} missed · kept for this session"),
    };
    let title_block = row()
        .key("title-block")
        .gap(10.0)
        .items_center()
        .child(el().key("title-mark").size(5.0, 40.0).fill(p.accent))
        .child(
            col()
                .key("title-col")
                .gap(3.0)
                .child(
                    text("Notifications")
                        .key("title")
                        .font(mono(21.0, 700.0))
                        .color(p.text),
                )
                .child(
                    text(subtitle)
                        .key("count")
                        .font(mono(12.0, 400.0))
                        .color(p.muted),
                ),
        );

    let selected_label = if sel > 0 {
        format!("Dismiss selected ({sel})")
    } else {
        "Dismiss selected".to_owned()
    };
    let all_label = if n > 0 {
        format!("Dismiss all ({n})")
    } else {
        "Dismiss all".to_owned()
    };
    let dismiss_selected = button(
        "dismiss-selected",
        selected_label,
        sel > 0,
        p,
        |s: &mut Ui, tx: &mut Tx| {
            if s.dismiss_selected() {
                reveal_cursor(s, tx);
            }
        },
    );
    let dismiss_all = button("dismiss-all", all_label, n > 0, p, |s: &mut Ui, tx: &mut Tx| {
        if s.dismiss_all() {
            reveal_cursor(s, tx);
        }
    });

    row()
        .key("header")
        .w_full()
        .gap(12.0)
        .items_center()
        .child(title_block)
        .child(el().key("header-fill").grow(1.0))
        .child(
            row()
                .key("actions")
                .gap(8.0)
                .items_center()
                .child(dismiss_selected)
                .child(dismiss_all),
        )
}

fn button(
    key: &str,
    label: String,
    enabled: bool,
    p: &Palette,
    on_press: impl Fn(&mut Ui, &mut Tx) + 'static,
) -> El {
    let (fill, border, fg) = if enabled {
        (p.raised, p.accent, p.text)
    } else {
        (p.bg, p.border, p.faint)
    };
    let mut b = row()
        .key(key)
        .h(32.0)
        .px(12.0)
        .items_center()
        .radius(0.0)
        .fill(fill)
        .border(1.0, border)
        .label(label.clone())
        .child(text(label).font(mono(12.0, 600.0)).color(fg));
    if enabled {
        b = b
            .cursor(Cursor::Pointer)
            .hover(p.accent.alpha(0.14))
            .press(p.accent.alpha(0.22))
            .on_press_tx(on_press);
    }
    b
}

fn card(entry: &Entry, cursor: bool, selected: bool, p: &Palette) -> El {
    let critical = entry.urgency >= 2;
    let edge = if critical { p.danger } else { p.accent };
    let fill = if cursor {
        p.selection
    } else if selected {
        p.raised
    } else {
        p.bg
    };
    let id = entry.id;

    let check = row()
        .key(format!("check-{id}"))
        .size(18.0, 18.0)
        .center()
        .radius(0.0)
        .fill(if selected {
            p.accent
        } else {
            Color::TRANSPARENT
        })
        .border(1.0, if selected || cursor { p.accent } else { p.faint })
        .children(
            selected.then(|| {
                text("✓")
                    .key(format!("check-mark-{id}"))
                    .font(mono(12.0, 700.0))
                    .color(p.bg)
            }),
        );

    let mut app_row = row()
        .key(format!("app-row-{id}"))
        .w_full()
        .gap(6.0)
        .items_center();
    if critical {
        app_row = app_row.child(
            el().key(format!("urgent-{id}"))
                .size(7.0, 7.0)
                .fill(p.danger),
        );
    }
    app_row = app_row
        .child(
            text(entry.app.clone())
                .key(format!("app-{id}"))
                .font(mono(12.0, 500.0))
                .color(p.muted)
                .truncate()
                .grow(1.0),
        )
        .child(
            text(entry.time.clone())
                .key(format!("time-{id}"))
                .font(mono(11.0, 400.0))
                .color(p.faint),
        );

    let (summary, summary_color) = if entry.summary.trim().is_empty() {
        ("(no title)".to_owned(), p.faint)
    } else {
        (entry.summary.clone(), p.text)
    };

    let mut content = col()
        .key(format!("content-{id}"))
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(4.0)
        .child(app_row)
        .child(
            text(summary)
                .key(format!("summary-{id}"))
                .font(mono(13.0, 600.0))
                .color(summary_color)
                .truncate()
                .w_full(),
        );
    if !entry.body.is_empty() {
        content = content.child(
            text(entry.body.clone())
                .key(format!("body-{id}"))
                .font(mono(12.0, 400.0))
                .color(p.muted)
                .wrap()
                .max_lines(4)
                .w_full(),
        );
    }

    row()
        .key(format!("row-{id}"))
        .w_full()
        .padding(12.0)
        .gap(10.0)
        .items_start()
        .radius(0.0)
        .fill(fill)
        .border(2.0, edge)
        .hover(p.accent.alpha(0.08))
        .press(p.accent.alpha(0.14))
        .cursor(Cursor::Pointer)
        .instant_changes()
        .child(check)
        .child(content)
        .on_press_tx(move |s: &mut Ui, tx: &mut Tx| {
            s.click_row(id);
            reveal_cursor(s, tx);
        })
        .on_secondary_press(
            move |s: &mut Ui, _press: rune::PointerPress, tx: &mut Tx| {
                if s.dismiss_id(id) {
                    reveal_cursor(s, tx);
                }
            },
        )
}

fn empty_state(p: &Palette) -> El {
    col()
        .key("empty")
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .center()
        .gap(10.0)
        .child(
            row()
                .key("empty-icon")
                .size(46.0, 46.0)
                .center()
                .radius(0.0)
                .border(2.0, p.accent)
                .child(text("✓").font(mono(22.0, 700.0)).color(p.accent)),
        )
        .child(
            text("All caught up")
                .key("empty-title")
                .font(mono(18.0, 700.0))
                .color(p.text),
        )
        .child(
            text("Notifications you haven't acted on will show up here.")
                .key("empty-body")
                .font(mono(12.0, 400.0))
                .color(p.muted),
        )
        .child(
            text("History lives in memory for this session only.")
                .key("empty-note")
                .font(mono(12.0, 400.0))
                .color(p.faint),
        )
}

fn footer(p: &Palette) -> El {
    col()
        .key("footer")
        .w_full()
        .gap(8.0)
        .child(el().key("footer-rule").w_full().h(1.0).fill(p.border))
        .child(
            col()
                .key("hints")
                .gap(3.0)
                .child(
                    text("↑↓/j/k move · space/x select · d/Delete dismiss")
                        .key("hint-1")
                        .font(mono(11.0, 400.0))
                        .color(p.faint),
                )
                .child(
                    text("D dismiss selected · A dismiss all · q/Esc close")
                        .key("hint-2")
                        .font(mono(11.0, 400.0))
                        .color(p.faint),
                ),
        )
}

fn move_cursor(s: &mut Ui, delta: isize, tx: &mut Tx) {
    if s.entries.is_empty() {
        return;
    }
    let len = s.entries.len();
    let next = if delta < 0 {
        s.cursor.saturating_sub(delta.unsigned_abs())
    } else {
        s.cursor.saturating_add(delta as usize).min(len - 1)
    };
    if next != s.cursor {
        s.cursor = next;
        reveal_cursor(s, tx);
    }
}

fn goto(s: &mut Ui, target: usize, tx: &mut Tx) {
    if s.entries.is_empty() {
        s.cursor = 0;
        return;
    }
    let next = target.min(s.entries.len() - 1);
    if next != s.cursor {
        s.cursor = next;
        reveal_cursor(s, tx);
    }
}

pub fn on_key(s: &mut Ui, e: &KeyEvent, tx: &mut Tx) -> bool {
    let repeat = tx.key_repeat();

    match &e.key {
        Key::Up => {
            move_cursor(s, -1, tx);
            return true;
        }
        Key::Down => {
            move_cursor(s, 1, tx);
            return true;
        }
        Key::Home => {
            goto(s, 0, tx);
            return true;
        }
        Key::End => {
            goto(s, usize::MAX, tx);
            return true;
        }
        Key::PageUp => {
            move_cursor(s, -5, tx);
            return true;
        }
        Key::PageDown => {
            move_cursor(s, 5, tx);
            return true;
        }
        Key::Delete => {
            if repeat {
                return true;
            }
            if s.dismiss_current() {
                reveal_cursor(s, tx);
            }
            return true;
        }
        Key::Escape => {
            if repeat {
                return true;
            }
            s.reset_view();
            tx.close_window();
            return true;
        }
        Key::Text(t) => {
            let mut chars = t.chars();
            let Some(ch) = chars.next() else {
                return false;
            };
            if chars.next().is_some() {
                return false;
            }
            if e.mods.ctrl || e.mods.alt || e.mods.cmd {
                return false;
            }
            let shift = e.mods.shift || ch.is_ascii_uppercase();
            match (ch.to_ascii_lowercase(), shift) {
                ('j', false) => {
                    move_cursor(s, 1, tx);
                    return true;
                }
                ('k', false) => {
                    move_cursor(s, -1, tx);
                    return true;
                }
                ('g', false) => {
                    goto(s, 0, tx);
                    return true;
                }
                ('g', true) => {
                    goto(s, usize::MAX, tx);
                    return true;
                }
                (' ', _) | ('x', false) => {
                    if repeat {
                        return true;
                    }
                    s.toggle_current();
                    return true;
                }
                ('d', false) => {
                    if repeat {
                        return true;
                    }
                    if s.dismiss_current() {
                        reveal_cursor(s, tx);
                    }
                    return true;
                }
                ('d', true) => {
                    if repeat {
                        return true;
                    }
                    if s.dismiss_selected() {
                        reveal_cursor(s, tx);
                    }
                    return true;
                }
                ('a', true) => {
                    if repeat {
                        return true;
                    }
                    s.dismiss_all();
                    return true;
                }
                ('q', _) => {
                    if repeat {
                        return true;
                    }
                    s.reset_view();
                    tx.close_window();
                    return true;
                }
                _ => {}
            }
        }
        _ => {}
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::Mods;

    fn runtime(ui: Ui) -> rune::Runtime<Ui> {
        let mut rt = rune::Runtime::new(ui, view, SIZE, rune::Env::default());
        rt.on_key = Some(on_key);
        rt.frame(0.0);
        rt
    }

    fn send(rt: &mut rune::Runtime<Ui>, key: Key, shift: bool) {
        rt.key(KeyEvent {
            key,
            mods: Mods {
                shift,
                ..Mods::default()
            },
        });
        rt.frame(1.0 / 60.0);
    }

    fn send_text(rt: &mut rune::Runtime<Ui>, s: &str, shift: bool) {
        send(rt, Key::Text(s.into()), shift);
    }

    fn ids(rt: &rune::Runtime<Ui>) -> Vec<u32> {
        rt.state.entries.iter().map(|e| e.id).collect()
    }

    fn click(rt: &mut rune::Runtime<Ui>, key: &str) {
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("no {key}"));
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
    }

    #[test]
    fn navigation_moves_the_cursor() {
        let mut rt = runtime(init());
        assert_eq!(rt.state.cursor, 0);
        send_text(&mut rt, "j", false);
        assert_eq!(rt.state.cursor, 1);
        send(&mut rt, Key::Up, false);
        assert_eq!(rt.state.cursor, 0);
        send(&mut rt, Key::End, false);
        assert_eq!(rt.state.cursor, 3);
        send_text(&mut rt, "g", false);
        assert_eq!(rt.state.cursor, 0);
        send_text(&mut rt, "G", true);
        assert_eq!(rt.state.cursor, 3);
        send(&mut rt, Key::PageUp, false);
        assert_eq!(rt.state.cursor, 0);
        send(&mut rt, Key::PageDown, false);
        assert_eq!(rt.state.cursor, 3);
        send_text(&mut rt, "k", false);
        assert_eq!(rt.state.cursor, 2);
        // Stays in bounds.
        send(&mut rt, Key::Down, false);
        assert_eq!(rt.state.cursor, 3);
        send(&mut rt, Key::Down, false);
        assert_eq!(rt.state.cursor, 3);
    }

    #[test]
    fn keyboard_selection_and_dismissal() {
        let mut rt = runtime(init());
        // Select ids 4 and 3.
        send_text(&mut rt, " ", false);
        send_text(&mut rt, "j", false);
        send_text(&mut rt, "x", false);
        assert_eq!(rt.state.selected, BTreeSet::from([4, 3]));
        // x again toggles off.
        send_text(&mut rt, "x", false);
        assert_eq!(rt.state.selected, BTreeSet::from([4]));
        // Shift+D removes the selected entry.
        send_text(&mut rt, "D", true);
        assert_eq!(ids(&rt), [3, 2, 1]);
        assert!(rt.state.selected.is_empty());
        assert_eq!(rt.state.cursor, 0);
        // d removes the row under the cursor.
        send_text(&mut rt, "d", false);
        assert_eq!(ids(&rt), [2, 1]);
        send(&mut rt, Key::Delete, false);
        assert_eq!(ids(&rt), [1]);
    }

    #[test]
    fn dismiss_selected_without_selection_is_a_noop() {
        let mut rt = runtime(init());
        send_text(&mut rt, "D", true);
        assert_eq!(ids(&rt), [4, 3, 2, 1]);
    }

    #[test]
    fn dismiss_all_shows_the_empty_state() {
        let mut rt = runtime(init());
        assert!(rt.find("empty-title").is_none());
        send_text(&mut rt, "A", true);
        assert!(ids(&rt).is_empty());
        assert!(rt.state.selected.is_empty());
        assert_eq!(rt.state.cursor, 0);
        assert!(rt.find("empty-title").is_some());
    }

    #[test]
    fn repeats_do_not_repeat_destructive_actions() {
        let mut rt = runtime(init());
        rt.state.cursor = 1;
        rt.repeat_key(KeyEvent {
            key: Key::Delete,
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
        assert_eq!(ids(&rt), [4, 3, 2, 1], "repeated Delete does nothing");
        rt.repeat_key(KeyEvent {
            key: Key::Text(" ".into()),
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.state.selected.is_empty(), "repeated space does not select");
        rt.repeat_key(KeyEvent {
            key: Key::Text("A".into()),
            mods: Mods {
                shift: true,
                ..Mods::default()
            },
        });
        rt.frame(1.0 / 60.0);
        assert_eq!(ids(&rt), [4, 3, 2, 1], "repeated A does nothing");
    }

    #[test]
    fn mouse_click_selects_and_right_click_dismisses() {
        let mut rt = runtime(init());
        click(&mut rt, "row-3");
        assert_eq!(rt.state.cursor, 1);
        assert_eq!(rt.state.selected, BTreeSet::from([3]));

        let (x, y) = rt.find("row-3").expect("row 3");
        rt.secondary_down(x, y);
        rt.secondary_up(x, y);
        rt.frame(1.0 / 60.0);
        assert_eq!(ids(&rt), [4, 2, 1]);
        assert!(rt.state.selected.is_empty());
        assert_eq!(rt.state.cursor, 1);
    }

    #[test]
    fn header_buttons_dismiss() {
        let mut rt = runtime(init());
        click(&mut rt, "row-4");
        click(&mut rt, "row-2");
        assert_eq!(rt.state.selected, BTreeSet::from([4, 2]));
        click(&mut rt, "dismiss-selected");
        assert_eq!(ids(&rt), [3, 1]);
        assert!(rt.state.selected.is_empty());
        click(&mut rt, "dismiss-all");
        assert!(ids(&rt).is_empty());
        assert!(rt.find("empty-title").is_some());
    }

    #[test]
    fn history_backed_ui_writes_through() {
        let history = Arc::new(Mutex::new(History::new()));
        {
            let mut h = history.lock().unwrap();
            for entry in demo_entries().into_iter().rev() {
                h.record(entry);
            }
        }
        let mut rt = runtime(Ui::service(history.clone()));
        assert_eq!(ids(&rt), [4, 3, 2, 1]);
        send_text(&mut rt, "d", false);
        assert_eq!(ids(&rt), [3, 2, 1]);
        assert_eq!(history.lock().unwrap().len(), 3);
        assert!(!history.lock().unwrap().contains(4));
        send_text(&mut rt, "A", true);
        assert!(history.lock().unwrap().is_empty());
    }

    #[test]
    fn cursor_follows_entry_across_history_reload() {
        let history = Arc::new(Mutex::new(History::new()));
        {
            let mut h = history.lock().unwrap();
            for entry in demo_entries().into_iter().rev() {
                h.record(entry);
            }
        }
        let mut rt = runtime(Ui::service(history.clone()));
        send_text(&mut rt, "j", false);
        send_text(&mut rt, " ", false);
        assert_eq!(rt.state.entries[rt.state.cursor].id, 3);
        assert_eq!(rt.state.selected, BTreeSet::from([3]));

        history.lock().unwrap().record(Entry {
            id: 99,
            app: "Signal".into(),
            summary: "New".into(),
            body: String::new(),
            time: "19:45".into(),
            urgency: 1,
            tag: None,
        });
        rt.state.reload_from_history();
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.entries[rt.state.cursor].id, 3, "cursor stays on the same entry");
        assert_eq!(rt.state.selected, BTreeSet::from([3]));
        assert_eq!(ids(&rt), [99, 4, 3, 2, 1]);

        // Removing the cursor's entry clamps the cursor.
        history.lock().unwrap().remove(3);
        rt.state.reload_from_history();
        rt.frame(1.0 / 60.0);
        assert!(rt.state.selected.is_empty(), "selection pruned");
        assert_eq!(rt.state.cursor, 2);
        assert_eq!(rt.state.entries[rt.state.cursor].id, 2);
    }

    #[test]
    fn long_list_scrolls_to_cursor() {
        let mut ui = init();
        scene_long(&mut ui);
        let len = ui.entries.len();
        let mut rt = runtime(ui);
        send(&mut rt, Key::End, false);
        assert_eq!(rt.state.cursor, len - 1);
        // The last row is present in the tree after keyboard navigation.
        let last_id = rt.state.entries[rt.state.cursor].id;
        assert!(rt.find(&format!("row-{last_id}")).is_some());
    }

    #[test]
    fn close_key_resets_view() {
        let mut rt = runtime(init());
        send_text(&mut rt, "j", false);
        send_text(&mut rt, " ", false);
        assert_eq!(rt.state.cursor, 1);
        assert_eq!(rt.state.selected.len(), 1);
        send_text(&mut rt, "q", false);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.cursor, 0);
        assert!(rt.state.selected.is_empty());
    }
}
