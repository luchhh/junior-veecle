//! Calendar: the user's Google calendars, read from their secret iCal addresses.
mod actor;
pub mod feed;
mod slots;

pub use actor::CalendarActor;
pub use slots::Agenda;
