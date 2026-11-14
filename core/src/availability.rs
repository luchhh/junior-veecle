/// May Junior talk now? One answer for everybody, from all the reasons to be silent.
///
/// | Asleep | In a meeting | Quiet | Speech        | May take the initiative |
/// |--------|--------------|-------|---------------|-------------------------|
/// | no     | no           | no    | `Free`        | yes                     |
/// | no     | no           | yes   | `SystemVoice` | no                      |
/// | yes    | no           | –     | `SystemVoice` | no                      |
/// | yes    | yes          | –     | `Brief`       | no                      |
///
/// [Junior](crate::Junior) combines the reasons itself, so its decisions always use the newest
/// values: after "cállate", the next event is already quiet. It publishes the result for the
/// other actors, which only read it.
use std::time::Instant;

use crate::quiet::Quiet;

/// How Junior may talk. The strictest reason wins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Speech {
    /// Junior talks with its own voice.
    Free,
    /// Only fixed sentences, in the system voice ("Recordatorio: llamar a mamá.").
    SystemVoice,
    /// The user is in a meeting: only the shortest fixed sentence ("Recordatorio.").
    Brief,
}

/// The reasons to be silent, as they were when Junior combined them. A quiet ends by itself,
/// so the answer depends on `now`: a reader never needs a newer value just because time passed.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Availability {
    asleep: bool,
    /// Asleep because the user is in a meeting.
    in_meeting: bool,
    quiet_until: Option<Instant>,
}

impl Availability {
    pub fn combine(asleep: bool, in_meeting: bool, quiet: &Quiet) -> Self {
        Self { asleep, in_meeting, quiet_until: quiet.until() }
    }

    pub fn speech(&self, now: Instant) -> Speech {
        let quiet = self.quiet_until.is_some_and(|until| now < until);
        if self.in_meeting {
            Speech::Brief
        } else if self.asleep || quiet {
            Speech::SystemVoice
        } else {
            Speech::Free
        }
    }

    pub fn may_take_initiative(&self, now: Instant) -> bool {
        self.speech(now) == Speech::Free
    }
}
