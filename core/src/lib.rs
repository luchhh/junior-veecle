//! Junior's rules: what Junior decides, without any I/O.
//!
//! The core gets facts (what happened, what the model asked for, the time) and returns
//! decisions. It has no veecle-os, no tokio, no network, no files, and it never reads the
//! clock. The shell (`junior-veecle`) does the I/O. See `docs/ARCHITECTURE.md`.
pub mod availability;
pub mod calendar;
pub mod camera;
pub mod event;
pub mod initiative;
pub mod junior;
pub mod memory;
pub mod plan;
pub mod quiet;
pub mod reminders;
pub mod session;
pub mod tidy;
pub mod time;
pub mod wake;

pub use availability::{Availability, Speech};
pub use calendar::{CalendarEvent, PartStat};
pub use event::Event;
pub use junior::{Ask, Junior, Prompt, Step};
pub use memory::{Lists, Note};
pub use plan::{BodyCommand, Intent, Move, Plan, Reply, Sound, Then};
pub use reminders::{NewReminder, Reminder, ReminderChange};
pub use session::Turn;
pub use time::Now;
