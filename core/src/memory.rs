/// Junior's memory of the user.
///
/// Every turn is kept as a rough [Note] with its time, by the memory actor in the shell, in
/// a file per day on the robot. They bring the last hour back after a restart, and they are
/// what the tidy-up reads.
use chrono::{DateTime, Local, TimeDelta};
use serde::{Deserialize, Serialize};

use crate::session::Turn;

/// Rough notes older than this are deleted.
pub const NOTES_KEPT: TimeDelta = TimeDelta::days(30);

/// One turn of the conversation, with when it ended.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub at: DateTime<Local>,
    pub user: Option<String>,
    pub junior: Option<String>,
}

impl Note {
    pub fn new(at: DateTime<Local>, turn: Turn) -> Self {
        Self { at, user: turn.user, junior: turn.junior }
    }

    pub fn turn(&self) -> Turn {
        Turn { user: self.user.clone(), junior: self.junior.clone() }
    }
}
