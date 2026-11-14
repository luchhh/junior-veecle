/// Reminders: the model asks for them in `respond`, Rust checks them.
///
/// The model gives a local time (`YYYY-MM-DD HH:MM`), worked out from the "Now" line in
/// its prompt. Rust rejects times that can't be read, are in the past or more than a year
/// ahead, and only takes reminders from a turn where someone spoke (see [crate::junior]).
///
/// The list itself is kept by the reminder actor in the shell, in a file on the robot.
use chrono::{DateTime, Local, NaiveDateTime, TimeZone as _};
use serde::{Deserialize, Serialize};

/// Something the user asked Junior to remind them of.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Reminder {
    /// Shown to the model, so it can cancel this reminder.
    pub id: u64,
    pub what: String,
    pub at: DateTime<Local>,
}

/// A reminder the user just asked for, already checked; the reminder actor gives it an id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewReminder {
    pub what: String,
    pub at: DateTime<Local>,
}

/// Reminders to add, cancel and postpone, from one turn.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ReminderChange {
    pub add: Vec<NewReminder>,
    pub cancel: Vec<u64>,
    /// Due reminders said only as "Recordatorio." in a meeting, with their new time (the
    /// meeting's end): the reminder actor puts them back in the list.
    pub postpone: Vec<Reminder>,
}

impl ReminderChange {
    pub fn is_empty(&self) -> bool {
        self.add.is_empty() && self.cancel.is_empty() && self.postpone.is_empty()
    }
}

/// How far ahead a reminder can be.
pub const MAX_AHEAD: chrono::TimeDelta = chrono::TimeDelta::days(366);
/// Open reminders shown in the prompt, soonest first.
pub const MAX_IN_PROMPT: usize = 20;
/// The format the model uses for `at`.
pub const AT_FORMAT: &str = "%Y-%m-%d %H:%M";

pub const NOT_SAVED: &str = "No pude guardar ese recordatorio.";
/// All Junior says of a due reminder while the user is in a meeting.
pub const IN_MEETING: &str = "Recordatorio.";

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

/// The open reminders, soonest first, for the prompt's context (see `Junior::context`).
pub fn context(reminders: &[Reminder]) -> String {
    if reminders.is_empty() {
        return "Open reminders: none.".into();
    }
    let mut text = String::from("Open reminders:");
    for r in reminders.iter().take(MAX_IN_PROMPT) {
        text.push_str(&format!("\n- #{} at {}: {}", r.id, r.at.format("%A %Y-%m-%d %H:%M"), r.what));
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
