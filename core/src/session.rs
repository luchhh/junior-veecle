/// Session memory: the conversation word for word, for the last [SESSION_WINDOW].
/// Lives only in this process, so a restart starts a new session.
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// How far back the session goes.
pub const SESSION_WINDOW: Duration = Duration::from_secs(60 * 60);
/// Cap on session turns, so a long chat doesn't make every request huge.
pub const MAX_SESSION_TURNS: usize = 30;

/// One exchange of the conversation: what the user said and what Junior said back.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Turn {
    pub user: Option<String>,
    pub junior: Option<String>,
}

#[derive(Debug, Default)]
pub struct Session {
    turns: VecDeque<(Instant, Turn)>,
}

impl Session {
    /// Keeps the turns in time order, so turns restored after a newer one still leave first.
    pub fn push(&mut self, at: Instant, turn: Turn) {
        let i = self.turns.partition_point(|(t, _)| *t <= at);
        self.turns.insert(i, (at, turn));
        if self.turns.len() > MAX_SESSION_TURNS {
            self.turns.pop_front();
        }
    }

    /// The turns from the last [SESSION_WINDOW] before `now`, oldest first. Older ones are dropped.
    pub fn recent(&mut self, now: Instant) -> Vec<Turn> {
        while let Some((at, _)) = self.turns.front()
            && now.duration_since(*at) >= SESSION_WINDOW
        {
            self.turns.pop_front();
        }
        self.turns.iter().map(|(_, turn)| turn.clone()).collect()
    }
}
