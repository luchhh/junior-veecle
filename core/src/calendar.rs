/// The user's calendars: what is on them, and which events are meetings.
///
/// The calendar actor in the shell reads the calendars (Google's secret iCal addresses) and
/// gives `Junior` the events of the coming days as [CalendarEvent]s; the rules about them
/// are here.
use chrono::{DateTime, Local, NaiveTime, TimeDelta, TimeZone as _};
use serde::{Deserialize, Serialize};

/// The user's answer to an invitation (`PARTSTAT`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PartStat {
    Accepted,
    Tentative,
    Declined,
    /// Not answered yet.
    NeedsAction,
}

/// One occurrence of an event: a repeating event gives one per day it happens.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CalendarEvent {
    pub title: String,
    pub start: DateTime<Local>,
    /// For an all-day event, the midnight after its last day.
    pub end: DateTime<Local>,
    pub all_day: bool,
    /// Shown as busy (`TRANSP:OPAQUE`), not free.
    pub busy: bool,
    /// The people invited besides the user.
    pub others: usize,
    /// The user's answer, if the event has a list of attendees with the user in it.
    pub mine: Option<PartStat>,
    pub description: String,
    pub location: Option<String>,
}

impl CalendarEvent {
    /// A meeting: a busy event with a time, with other people, that the user didn't decline.
    /// "Daily" is one; "Dentista" (nobody else) and "Out of office" (all day) are not.
    pub fn is_meeting(&self) -> bool {
        !self.all_day && self.busy && self.others > 0 && self.mine != Some(PartStat::Declined)
    }

    pub fn declined(&self) -> bool {
        self.mine == Some(PartStat::Declined)
    }
}

/// Events shown in the prompt, soonest first.
pub const MAX_IN_PROMPT: usize = 30;

/// Today's and tomorrow's events, for the prompt's context (see `Junior::context`), so the
/// model can answer "¿qué tengo hoy?". Declined events are left out.
pub fn context(agenda: &[CalendarEvent], now: DateTime<Local>) -> String {
    let today = midnight(now);
    let after_tomorrow = midnight(today + TimeDelta::hours(49));
    let mut events: Vec<&CalendarEvent> = agenda
        .iter()
        .filter(|e| !e.declined() && e.start < after_tomorrow && (e.end > today || e.start >= today))
        .collect();
    events.sort_by_key(|e| e.start);

    if events.is_empty() {
        return "Calendar, today and tomorrow: nothing.".into();
    }
    let mut text = String::from("Calendar, today and tomorrow (a meeting is with other people):");
    for e in events.into_iter().take(MAX_IN_PROMPT) {
        text.push_str(&format!("\n- {}: {}", when(e), e.title));
        if e.is_meeting() {
            text.push_str(" (meeting)");
        }
        if let Some(location) = &e.location {
            text.push_str(&format!(" (at {location})"));
        }
    }
    text
}

/// "Thursday 2026-11-12 10:30-11:00", or "Thursday 2026-11-12, all day".
fn when(e: &CalendarEvent) -> String {
    const DAY: &str = "%A %Y-%m-%d";
    if e.all_day {
        let last_day = e.end - TimeDelta::days(1);
        if last_day.date_naive() > e.start.date_naive() {
            return format!("{} to {}, all day", e.start.format(DAY), last_day.format(DAY));
        }
        return format!("{}, all day", e.start.format(DAY));
    }
    let end = if e.end.date_naive() == e.start.date_naive() {
        e.end.format("%H:%M").to_string()
    } else {
        e.end.format("%A %Y-%m-%d %H:%M").to_string()
    };
    format!("{}-{end}", e.start.format("%A %Y-%m-%d %H:%M"))
}

/// The start of the day of `t`.
fn midnight(t: DateTime<Local>) -> DateTime<Local> {
    let naive = t.date_naive().and_time(NaiveTime::MIN);
    // A day that starts in a clock change (rare, never in Europe) starts at the first instant.
    Local.from_local_datetime(&naive).earliest().unwrap_or(t)
}

/// How long a meeting lasts for Junior after its end, in case it goes on.
pub const GRACE: TimeDelta = TimeDelta::minutes(15);

/// When the meeting going on at `now` ends, with [GRACE]. Meetings that follow each other
/// (the next one starts before the grace of the previous one ends) count as one.
pub fn meeting_until(agenda: &[CalendarEvent], now: DateTime<Local>) -> Option<DateTime<Local>> {
    let mut meetings: Vec<&CalendarEvent> = agenda.iter().filter(|e| e.is_meeting()).collect();
    meetings.sort_by_key(|e| e.start);
    let mut until = None;
    for m in meetings {
        let end = m.end + GRACE;
        until = match until {
            None if m.start <= now && now < end => Some(end),
            Some(u) if m.start <= u && end > u => Some(end),
            other => other,
        };
    }
    until
}

/// When the next meeting starts after `now`.
pub fn next_meeting(agenda: &[CalendarEvent], now: DateTime<Local>) -> Option<DateTime<Local>> {
    agenda.iter().filter(|e| e.is_meeting() && e.start > now).map(|e| e.start).min()
}
