use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};
use veecle_os::runtime::Storable;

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

/// Reminders to add and cancel, from one turn.
#[derive(Debug, Clone, Default, PartialEq, Storable, Serialize, Deserialize)]
pub struct ReminderChange {
    pub add: Vec<NewReminder>,
    pub cancel: Vec<u64>,
    /// Monotonic counter, so each change is a new update.
    pub seq: u64,
}

impl ReminderChange {
    pub fn is_empty(&self) -> bool {
        self.add.is_empty() && self.cancel.is_empty()
    }
}

/// The open reminders, soonest first, for the prompt.
#[derive(Debug, Clone, Default, PartialEq, Storable, Serialize, Deserialize)]
pub struct Reminders {
    pub list: Vec<Reminder>,
}

/// Reminders whose time has come, to be said now.
#[derive(Debug, Clone, Default, PartialEq, Storable, Serialize, Deserialize)]
pub struct ReminderDue {
    pub reminders: Vec<Reminder>,
    /// Monotonic counter, so each batch is a new update.
    pub seq: u64,
}
