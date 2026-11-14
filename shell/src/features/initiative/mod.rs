//! Initiative: after a while without activity, Junior may start something on its own.
mod actor;
mod slots;

pub use actor::{IDLE_MINUTES, IdleTimer, InitiativeActor, parse_minutes, random_delay};
pub use slots::Initiative;
