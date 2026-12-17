//! Session-only notification history.
//!
//! Entries are kept newest first. Recording a notification mirrors Hokum's card slots: a new
//! notification with the same id or the same app and stack tag replaces the old entry in place
//! (and moves to the top with a fresh time).

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub id: u32,
    pub app: String,
    pub summary: String,
    pub body: String,
    /// Local wall-clock time when the notification arrived, `HH:MM`.
    pub time: String,
    /// freedesktop urgency: 0 low, 1 normal, 2 critical.
    pub urgency: u8,
    pub tag: Option<String>,
}

#[derive(Debug, Default)]
pub struct History {
    entries: Vec<Entry>,
}

impl History {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn snapshot(&self) -> Vec<Entry> {
        self.entries.clone()
    }

    #[allow(dead_code)]
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[allow(dead_code)]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[allow(dead_code)]
    pub fn contains(&self, id: u32) -> bool {
        self.entries.iter().any(|e| e.id == id)
    }

    pub fn record(&mut self, entry: Entry) {
        let same = |o: &Entry| {
            o.id == entry.id
                || (entry.tag.is_some() && o.tag == entry.tag && o.app == entry.app)
        };
        self.entries.retain(|o| !same(o));
        self.entries.insert(0, entry);
    }

    /// Removes one entry. Returns whether anything was removed.
    pub fn remove(&mut self, id: u32) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| e.id != id);
        self.entries.len() != before
    }

    /// Removes the given entries. Returns whether anything was removed.
    pub fn remove_many(&mut self, ids: &BTreeSet<u32>) -> bool {
        if ids.is_empty() {
            return false;
        }
        let before = self.entries.len();
        self.entries.retain(|e| !ids.contains(&e.id));
        self.entries.len() != before
    }

    /// Removes every entry. Returns whether anything was removed.
    pub fn clear(&mut self) -> bool {
        let had = !self.entries.is_empty();
        self.entries.clear();
        had
    }
}

/// The local clock as `HH:MM`, thread-safe (`localtime_r`).
pub fn clock_now() -> String {
    // SAFETY: `time` and `localtime_r` are called with valid pointers; the zeroed `tm` is only
    // read after `localtime_r` reports success by returning the same pointer.
    unsafe {
        let mut t: libc::time_t = 0;
        libc::time(&mut t);
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&t, &mut tm).is_null() {
            return "--:--".to_owned();
        }
        format!("{:02}:{:02}", tm.tm_hour, tm.tm_min)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: u32, app: &str, tag: Option<&str>) -> Entry {
        Entry {
            id,
            app: app.into(),
            summary: format!("summary {id}"),
            body: String::new(),
            time: "12:00".into(),
            urgency: 1,
            tag: tag.map(str::to_owned),
        }
    }

    #[test]
    fn records_newest_first() {
        let mut h = History::new();
        h.record(entry(1, "A", None));
        h.record(entry(2, "B", None));
        let ids: Vec<u32> = h.entries().iter().map(|e| e.id).collect();
        assert_eq!(ids, [2, 1]);
        assert_eq!(h.len(), 2);
    }

    #[test]
    fn replaces_same_id_and_moves_to_top() {
        let mut h = History::new();
        h.record(entry(1, "A", None));
        h.record(entry(2, "B", None));
        let mut updated = entry(1, "A", None);
        updated.summary = "updated".into();
        updated.time = "12:05".into();
        h.record(updated);
        let ids: Vec<u32> = h.entries().iter().map(|e| e.id).collect();
        assert_eq!(ids, [1, 2]);
        assert_eq!(h.entries()[0].summary, "updated");
        assert_eq!(h.entries()[0].time, "12:05");
    }

    #[test]
    fn tag_replaces_same_app_only() {
        let mut h = History::new();
        h.record(entry(1, "Volume", Some("volume")));
        h.record(entry(2, "Other", Some("volume")));
        h.record(entry(3, "Volume", Some("volume")));
        let ids: Vec<u32> = h.entries().iter().map(|e| e.id).collect();
        assert_eq!(ids, [3, 2], "same app + tag replaced, other app kept");
    }

    #[test]
    fn removal_helpers() {
        let mut h = History::new();
        for id in 1..=4 {
            h.record(entry(id, "A", None));
        }
        assert!(h.remove(4));
        assert!(!h.remove(4));
        assert!(h.remove_many(&BTreeSet::from([1, 3])));
        assert!(!h.remove_many(&BTreeSet::new()));
        assert_eq!(h.len(), 1);
        assert!(h.contains(2));
        assert!(h.clear());
        assert!(!h.clear());
        assert!(h.is_empty());
    }

    #[test]
    fn clock_format() {
        let now = clock_now();
        assert_eq!(now.len(), 5, "{now}");
        assert_eq!(&now[2..3], ":");
    }
}
