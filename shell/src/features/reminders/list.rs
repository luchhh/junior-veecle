/// The reminder list: the reminder actor keeps it in a file on the robot (`JUNIOR_REMINDERS`,
/// by default `~/.junior/reminders.json`), so it survives restarts. It is personal, so it
/// never goes into the repo or into mem0. The rules for reminders are in
/// [junior_core::reminders].
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};

use chrono::{DateTime, Local};
use junior_core::reminders::Reminder;
use serde::{Deserialize, Serialize};

/// The open reminders, and the next id to give.
#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ReminderList {
    next_id: u64,
    items: Vec<Reminder>,
}

impl ReminderList {
    pub fn add(&mut self, what: String, at: DateTime<Local>) -> Reminder {
        self.next_id += 1;
        let reminder = Reminder { id: self.next_id, what, at };
        self.items.push(reminder.clone());
        self.items.sort_by_key(|r| r.at);
        reminder
    }

    /// Returns false if there is no reminder with this id.
    pub fn cancel(&mut self, id: u64) -> bool {
        let before = self.items.len();
        self.items.retain(|r| r.id != id);
        self.items.len() != before
    }

    /// Puts back a reminder that was due, with a new time (postponed after a meeting). It
    /// keeps its id, so the user can still cancel it by it.
    pub fn put_back(&mut self, reminder: Reminder) {
        self.items.retain(|r| r.id != reminder.id);
        self.items.push(reminder);
        self.items.sort_by_key(|r| r.at);
    }

    /// Removes and returns the reminders due at `now`.
    pub fn take_due(&mut self, now: DateTime<Local>) -> Vec<Reminder> {
        let split = self.items.partition_point(|r| r.at <= now);
        self.items.drain(..split).collect()
    }

    pub fn next_due(&self) -> Option<DateTime<Local>> {
        self.items.first().map(|r| r.at)
    }

    /// Soonest first.
    pub fn items(&self) -> &[Reminder] {
        &self.items
    }

    /// Reads the list from `path`. A missing file is an empty list. A file that can't be
    /// read is moved aside (`.broken`), not overwritten, so no reminder is lost for good.
    pub fn load(path: &Path) -> Self {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Self::default(),
            Err(e) => {
                eprintln!("[Reminder] can't read {}: {e}", path.display());
                return Self::default();
            }
        };
        match serde_json::from_str::<Self>(&text) {
            Ok(mut list) => {
                list.items.sort_by_key(|r| r.at);
                list
            }
            Err(e) => {
                let broken = path.with_extension("json.broken");
                eprintln!("[Reminder] {} is broken ({e}), moved to {}", path.display(), broken.display());
                let _ = std::fs::rename(path, broken);
                Self::default()
            }
        }
    }

    /// Writes the list to `path`, readable only by the robot's user. Written to a temporary
    /// file first, so a crash never leaves half a file.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)?;
        std::io::Write::write_all(&mut file, serde_json::to_string_pretty(self)?.as_bytes())?;
        file.sync_all()?;
        std::fs::rename(tmp, path)
    }
}

/// `JUNIOR_REMINDERS`, by default `~/.junior/reminders.json`.
pub fn path_from_env() -> PathBuf {
    std::env::var("JUNIOR_REMINDERS")
        .unwrap_or_else(|_| format!("{}/.junior/reminders.json", std::env::var("HOME").unwrap_or_default()))
        .into()
}
