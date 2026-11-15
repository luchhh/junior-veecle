/// Junior's memory of the user, in three layers, like a person's:
///
/// - **Quién soy** ([Lists::facts]): lasting facts, short, in every prompt.
/// - **Estos días** ([Lists::these_days]): what matters now, each line until a day. In every
///   prompt until then.
/// - **El diario** ([DiaryLine]): what happened, dated. Kept outside the prompt.
///
/// Plus the session: the last hour, word for word.
///
/// Every turn is kept as a rough [Note] with its time, by the memory actor in the shell, in a
/// file per day on the robot. After a conversation, a model tidies the new notes up into the
/// three layers (see [crate::tidy]). The rules of when are here.
use chrono::{DateTime, Local, NaiveDate, TimeDelta};
use serde::{Deserialize, Serialize};

use crate::session::Turn;

/// Rough notes older than this are deleted.
pub const NOTES_KEPT: TimeDelta = TimeDelta::days(30);
/// Without the user talking for this long, the conversation ended: it is tidied up.
pub const CONVERSATION_ENDED: TimeDelta = TimeDelta::minutes(25);
/// The oldest note not tidied up is tidied up at this age, before it leaves the session: in a
/// long conversation, what was said at its start is never forgotten for a while.
pub const BEFORE_IT_LEAVES_THE_SESSION: TimeDelta = TimeDelta::minutes(45);
/// After a failed tidy-up, wait this long before the next try.
pub const RETRY_AFTER: TimeDelta = TimeDelta::minutes(10);
/// Failed tidy-ups in a row after which Junior gives up until a new note comes: the same
/// notes would likely fail again, and each try costs a call.
pub const MAX_FAILURES: u32 = 3;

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

/// The two lists Junior always reads. Written in Spanish, like the user talks.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Lists {
    pub facts: Vec<String>,
    pub these_days: Vec<Current>,
}

/// A line of "estos días": it matters until the end of `until`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Current {
    pub what: String,
    pub until: NaiveDate,
}

/// A line of the diary: what happened that day.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiaryLine {
    pub date: NaiveDate,
    pub what: String,
}

impl std::fmt::Display for DiaryLine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.date.format("%Y-%m-%d"), self.what)
    }
}

impl Lists {
    /// Drops the lines of "estos días" that ended before `today`. The diary still has what
    /// happened.
    pub fn expire(&mut self, today: NaiveDate) -> Vec<Current> {
        let (kept, ended) = std::mem::take(&mut self.these_days).into_iter().partition(|c| c.until >= today);
        self.these_days = kept;
        ended
    }

    pub fn is_empty(&self) -> bool {
        self.facts.is_empty() && self.these_days.is_empty()
    }
}

/// When to tidy up the notes not tidied yet (oldest first): when the conversation ended, or
/// before its start leaves the session, whichever comes first. Only what the user said counts:
/// what Junior says on its own (an initiative, a reminder) doesn't keep a conversation going,
/// and alone it isn't worth a tidy-up; it goes with the next one. None, if the user said
/// nothing.
pub fn tidy_at(untidied: &[Note]) -> Option<DateTime<Local>> {
    let mut spoken = untidied.iter().filter(|n| n.user.is_some()).map(|n| n.at);
    let oldest = spoken.next()?;
    let last = spoken.last().unwrap_or(oldest);
    Some((last + CONVERSATION_ENDED).min(oldest + BEFORE_IT_LEAVES_THE_SESSION))
}

/// When the memory actor tidies up: at startup for what was left, then at [tidy_at], waiting
/// [RETRY_AFTER] after a failure, and not at all after [MAX_FAILURES] in a row, until a new
/// note comes.
#[derive(Debug, Default)]
pub struct TidySchedule {
    /// Whether it tried once since startup.
    tried: bool,
    /// Failures in a row.
    failures: u32,
    not_before: Option<DateTime<Local>>,
}

impl TidySchedule {
    /// When to tidy up the notes not tidied yet; None if there are none, or it gave up.
    pub fn next(&self, untidied: &[Note], now: DateTime<Local>) -> Option<DateTime<Local>> {
        let at = tidy_at(untidied)?;
        if !self.tried {
            return Some(now);
        }
        if self.failures >= MAX_FAILURES {
            return None;
        }
        Some(self.not_before.map_or(at, |not_before| at.max(not_before)))
    }

    pub fn succeeded(&mut self) {
        *self = Self { tried: true, ..Self::default() };
    }

    /// Returns true if it gives up now.
    pub fn failed(&mut self, now: DateTime<Local>) -> bool {
        self.tried = true;
        self.failures += 1;
        self.not_before = Some(now + RETRY_AFTER);
        self.failures == MAX_FAILURES
    }

    /// A new note where the user spoke: after giving up, one more try.
    pub fn new_note(&mut self) {
        self.failures = self.failures.min(MAX_FAILURES - 1);
    }
}

/// The two lists, for the prompt (see `Junior::context`): the lines of "estos días" that
/// ended are left out. Empty, if there is nothing to remember.
pub fn context(lists: &Lists, today: NaiveDate) -> String {
    let mut parts = vec![];
    if !lists.facts.is_empty() {
        parts.push(format!("Who they are:\n{}", bullets(lists.facts.iter())));
    }
    let current: Vec<&String> = lists.these_days.iter().filter(|c| c.until >= today).map(|c| &c.what).collect();
    if !current.is_empty() {
        parts.push(format!("These days:\n{}", bullets(current.into_iter())));
    }
    parts.join("\n\n")
}

fn bullets<'a>(lines: impl Iterator<Item = &'a String>) -> String {
    lines.map(|l| format!("- {l}")).collect::<Vec<_>>().join("\n")
}
