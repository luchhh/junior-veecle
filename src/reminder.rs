/// Reminders: the model asks for them in `respond`, Rust checks and keeps them.
///
/// The model gives a local time (`YYYY-MM-DD HH:MM`), worked out from the "Now" line in
/// its prompt. Rust rejects times that can't be read, are in the past or more than a year
/// ahead, and only takes reminders from a turn where someone spoke.
///
/// The list lives in a file on the robot (`JUNIOR_REMINDERS`, by default
/// `~/.junior/reminders.json`), so it survives restarts. It is personal, so it never goes
/// into the repo or into mem0.
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};

use chrono::{DateTime, Local, NaiveDateTime, TimeZone as _};
use serde::{Deserialize, Serialize};

use crate::types::{NewReminder, Reminder, ReminderChange, RobotCommand};

/// How far ahead a reminder can be.
pub const MAX_AHEAD: chrono::TimeDelta = chrono::TimeDelta::days(366);
/// Open reminders shown in the prompt, soonest first.
pub const MAX_IN_PROMPT: usize = 20;
/// The format the model uses for `at`.
pub const AT_FORMAT: &str = "%Y-%m-%d %H:%M";

pub const NOT_SAVED: &str = "No pude guardar ese recordatorio.";

/// Reads the model's `at` as local time and checks it against `now`.
pub fn parse_at(at: &str, now: DateTime<Local>) -> Result<DateTime<Local>, String> {
    let naive = NaiveDateTime::parse_from_str(at.trim(), AT_FORMAT)
        .map_err(|e| format!("can't read {at:?}: {e}"))?;
    // On the night the clocks go back, a time happens twice: take the first.
    let at = Local
        .from_local_datetime(&naive)
        .earliest()
        .ok_or_else(|| format!("{naive} doesn't exist here (clocks go forward)"))?;
    // The model only knows the minute, so the current minute still counts.
    if at + chrono::TimeDelta::minutes(1) <= now {
        return Err(format!("{at} is in the past"));
    }
    if at > now + MAX_AHEAD {
        return Err(format!("{at} is more than a year ahead"));
    }
    Ok(at)
}

/// Takes the reminder commands out of a turn and turns them into a [ReminderChange].
/// Only a turn where someone spoke (`from_user`) can change reminders; elsewhere they are
/// dropped. A reminder that can't be saved is said out loud, so the user knows.
pub fn split(
    commands: Vec<RobotCommand>,
    from_user: bool,
    now: DateTime<Local>,
) -> (Vec<RobotCommand>, ReminderChange) {
    let mut out = Vec::with_capacity(commands.len());
    let mut change = ReminderChange::default();
    for command in commands {
        match command {
            RobotCommand::Remind { what, at } if from_user => match parse_at(&at, now) {
                Ok(at) => change.add.push(NewReminder { what, at }),
                Err(e) => {
                    eprintln!("[Reminder] not saved ({what:?}): {e}");
                    out.push(RobotCommand::Notice { body: NOT_SAVED.into() });
                }
            },
            RobotCommand::CancelReminder { id } if from_user => change.cancel.push(id),
            RobotCommand::Remind { .. } | RobotCommand::CancelReminder { .. } => {
                println!("[Reminder] ignored: nobody asked for it ({command:?})");
            }
            other => out.push(other),
        }
    }
    (out, change)
}

/// What the model needs to know about time and reminders, for the system prompt.
pub fn situation(now: DateTime<Local>, reminders: &[Reminder]) -> String {
    let mut text = format!("Now: {} (UTC{}).", now.format("%A %Y-%m-%d %H:%M"), now.format("%:z"));
    if reminders.is_empty() {
        text.push_str("\nOpen reminders: none.");
    } else {
        text.push_str("\nOpen reminders:");
        for r in reminders.iter().take(MAX_IN_PROMPT) {
            text.push_str(&format!("\n- #{} at {}: {}", r.id, r.at.format("%A %Y-%m-%d %H:%M"), r.what));
        }
    }
    text
}

/// The note that asks the model to say reminders now, with how late they are.
pub fn due_note(reminders: &[Reminder], now: DateTime<Local>) -> String {
    let mut note = String::from("It's time to remind the user of:");
    for r in reminders {
        note.push_str(&format!("\n- {}", r.what));
        let late = (now - r.at).num_minutes();
        if late >= 2 {
            note.push_str(&format!(" (it was due at {}, {late} minutes ago)", r.at.format("%H:%M")));
        }
    }
    note.push_str("\nSay it now, in your own words: short and clear, so it isn't missed.");
    note
}

/// What Junior says when the model can't (or Junior is asleep).
pub fn fixed_sentence(reminder: &Reminder) -> String {
    format!("Recordatorio: {}.", reminder.what.trim_end_matches('.'))
}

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
