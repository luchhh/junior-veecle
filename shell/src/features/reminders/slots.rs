use junior_core::Reminder;
use serde::{Deserialize, Serialize};
use veecle_os::runtime::Storable;

/// Reminders to add and cancel, from one turn, for the reminder actor.
#[derive(Debug, Clone, Default, PartialEq, Storable, Serialize, Deserialize)]
pub struct ReminderChange {
    pub change: junior_core::ReminderChange,
    /// Monotonic counter, so each change is a new update.
    pub seq: u64,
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
