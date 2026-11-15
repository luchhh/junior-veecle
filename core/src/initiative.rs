/// Initiatives: what Junior starts on its own when nobody talked to it for a while.
///
/// The kinds of initiative, their weights and their texts are in `prompts/initiative.md`. A
/// kind may need something to talk about (`when:`); the conditions are here ([When]). Each
/// time, one kind is drawn by weight among those whose condition holds, leaving out the last
/// one, and the model gets only its text: with the whole list it would pick the same few.
use chrono::{DateTime, Datelike as _, Local, NaiveDate, TimeDelta};

use crate::calendar::CalendarEvent;
use crate::memory::Lists;

/// The kinds of initiative, with their weights, conditions and texts.
pub const PROMPT: &str = include_str!("../../prompts/initiative.md");

/// How long after a meeting Junior may ask how it went.
pub const AFTER_A_MEETING: TimeDelta = TimeDelta::hours(1);

/// What a kind of initiative needs, by its keyword in the prompt (`when: these_days`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum When {
    /// `these_days`: "estos días" has lines.
    TheseDays,
    /// `today`: a line of "estos días" is from today.
    Today,
    /// `meeting_ended`: a meeting ended in the last [AFTER_A_MEETING].
    MeetingEnded,
}

impl When {
    fn from_keyword(keyword: &str) -> Option<Self> {
        match keyword {
            "these_days" => Some(Self::TheseDays),
            "today" => Some(Self::Today),
            "meeting_ended" => Some(Self::MeetingEnded),
            _ => None,
        }
    }

    /// Whether Junior has something to talk about for it.
    pub fn holds(self, memory: &Lists, agenda: Option<&[CalendarEvent]>, now: DateTime<Local>) -> bool {
        let today = now.date_naive();
        let mut current = memory.these_days.iter().filter(|c| c.until >= today);
        match self {
            Self::TheseDays => current.next().is_some(),
            Self::Today => current.any(|c| said_on(&c.what, today)),
            Self::MeetingEnded => agenda
                .unwrap_or_default()
                .iter()
                .any(|e| e.is_meeting() && e.end <= now && now - e.end < AFTER_A_MEETING),
        }
    }
}

/// Whether a line of "estos días" starts with this day, as the tidy-up writes it ("15 nov:
/// ...", "15 nov, 10:00: ...").
fn said_on(line: &str, day: NaiveDate) -> bool {
    const MONTHS: [&str; 12] = ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic"];
    let prefix = format!("{} {}", day.day(), MONTHS[day.month0() as usize]);
    line.strip_prefix(&prefix).is_some_and(|rest| rest.starts_with([':', ',']))
}

/// One kind of initiative.
#[derive(Debug, Clone, PartialEq)]
pub struct Kind {
    pub name: String,
    pub weight: u32,
    pub when: Option<When>,
    pub text: String,
}

/// The prompt, read: the opening every initiative gets, and the kinds.
#[derive(Debug, Clone, PartialEq)]
pub struct Initiatives {
    /// With `{minutes}` for the idle minutes.
    pub opening: String,
    pub kinds: Vec<Kind>,
}

impl Initiatives {
    /// Reads the prompt: a `#` title, the opening, then a `## name` per kind, with `weight:`,
    /// maybe `when:`, and its text.
    pub fn parse(prompt: &str) -> Result<Self, String> {
        let mut sections = prompt.split("\n## ");
        let opening = sections.next().unwrap_or_default();
        let opening = opening.split_once('\n').map_or("", |(_title, rest)| rest).trim().to_string();
        let mut kinds = vec![];
        for section in sections {
            let (name, body) = section.split_once('\n').unwrap_or((section, ""));
            let name = name.trim().to_string();
            let (mut weight, mut when) = (None, None);
            let mut text = vec![];
            for line in body.lines() {
                if let Some(value) = line.strip_prefix("weight:") {
                    weight = Some(value.trim().parse::<u32>().map_err(|e| format!("{name}: weight {value:?}: {e}"))?);
                } else if let Some(value) = line.strip_prefix("when:") {
                    when = Some(When::from_keyword(value.trim()).ok_or_else(|| format!("{name}: unknown when {value:?}"))?);
                } else {
                    text.push(line);
                }
            }
            let text = text.join("\n").trim().to_string();
            let weight = weight.ok_or_else(|| format!("{name}: no weight"))?;
            if text.is_empty() {
                return Err(format!("{name}: no text"));
            }
            kinds.push(Kind { name, weight, when, text });
        }
        if kinds.is_empty() {
            return Err("no kinds".into());
        }
        Ok(Self { opening, kinds })
    }

    /// Draws a kind by weight among those whose condition holds, without `last` (unless it is
    /// the only one). `roll` is any random number.
    pub fn pick(&self, holds: impl Fn(When) -> bool, last: Option<&str>, roll: u64) -> Option<&Kind> {
        let possible: Vec<&Kind> =
            self.kinds.iter().filter(|k| k.weight > 0 && k.when.is_none_or(&holds)).collect();
        let mut candidates: Vec<&Kind> = possible.iter().copied().filter(|k| Some(k.name.as_str()) != last).collect();
        if candidates.is_empty() {
            candidates = possible;
        }
        let total: u64 = candidates.iter().map(|k| u64::from(k.weight)).sum();
        if total == 0 {
            return None;
        }
        let mut roll = roll % total;
        candidates.into_iter().find(|k| {
            let found = roll < u64::from(k.weight);
            roll = roll.saturating_sub(u64::from(k.weight));
            found
        })
    }

    /// What the model gets: the opening and the kind's text.
    pub fn note(&self, idle_minutes: u64, kind: Option<&Kind>) -> String {
        let opening = self.opening.replace("{minutes}", &idle_minutes.to_string());
        match kind {
            Some(kind) => format!("{opening}\n\n{}", kind.text),
            None => opening,
        }
    }
}
