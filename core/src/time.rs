use std::time::Instant;

use chrono::{DateTime, Local};

/// The time of a decision. The core never reads the clock: the shell does, and passes it in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Now {
    /// For durations: the session, the quiet, the camera window.
    pub instant: Instant,
    /// For the user's calendar: reminders and the "Now" line of the prompt.
    pub local: DateTime<Local>,
}

/// The time now, for the prompt's context (see `Junior::context`). The model works out times
/// from it, like "in two hours".
pub fn context(now: DateTime<Local>) -> String {
    format!("Now: {} (UTC{}).", now.format("%A %Y-%m-%d %H:%M"), now.format("%:z"))
}
