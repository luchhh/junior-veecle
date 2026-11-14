use std::time::{Duration, Instant};

use veecle_os::runtime::Storable;

/// Longest `be_quiet` accepted; longer requests are cut to this.
pub const MAX_QUIET: Duration = Duration::from_secs(60 * 60);

/// Until when Junior's own voice is muted, after a `be_quiet`. Written by the command
/// executor, which applies `be_quiet`; the system voice ([RobotCommand::Notice]) ignores it.
///
/// [RobotCommand::Notice]: crate::types::RobotCommand::Notice
#[derive(Debug, Clone, Default, PartialEq, Storable)]
pub struct Quiet {
    until: Option<Instant>,
}

impl Quiet {
    /// Starts (or with 0, ends) a quiet period at `now` and returns its length after capping.
    pub fn start(&mut self, minutes: f64, now: Instant) -> Duration {
        // Also maps NaN and negative values to 0 and infinity to the cap.
        let duration = if minutes > 0.0 {
            Duration::from_secs_f64(minutes.min(60.0) * 60.0).min(MAX_QUIET)
        } else {
            Duration::ZERO
        };
        self.until = (!duration.is_zero()).then(|| now + duration);
        duration
    }

    pub fn is_quiet(&self, now: Instant) -> bool {
        self.until.is_some_and(|until| now < until)
    }
}
