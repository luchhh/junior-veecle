//! Reminders: the user asks for them, Junior says them when they are due.
mod actor;
mod list;
mod slots;

pub use actor::ReminderActor;
pub use list::{ReminderList, path_from_env};
pub use slots::{ReminderChange, ReminderDue, Reminders};
