/// The user's calendars: what is on them, which events are meetings, and when Junior
/// announces an event.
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
    /// The calendar it is in: its owner's email, e.g. the work or the personal one.
    pub calendar: String,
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
pub const MAX_IN_PROMPT: usize = 60;
/// Days shown in the prompt: today and the next 7, so "next week" is covered on any day.
pub const DAYS_IN_PROMPT: i64 = 8;

/// The events of today and the next 7 days, for the prompt's context (see `Junior::context`),
/// so the model can answer "¿qué tengo hoy?" or "¿qué tengo la semana que viene en el
/// personal?". Declined events are left out.
pub fn context(agenda: &[CalendarEvent], now: DateTime<Local>) -> String {
    let today = midnight(now);
    // An hour more, for a day that is 25 hours long when the clocks go back.
    let end = midnight(today + TimeDelta::days(DAYS_IN_PROMPT) + TimeDelta::hours(1));
    let mut events: Vec<&CalendarEvent> = agenda
        .iter()
        .filter(|e| !e.declined() && e.start < end && (e.end > today || e.start >= today))
        .collect();
    events.sort_by_key(|e| e.start);

    if events.is_empty() {
        return "Calendar, today and the next 7 days: nothing.".into();
    }
    let mut text = String::from(
        "Calendar, today and the next 7 days (a meeting is with other people; [the calendar it is in]):",
    );
    for e in events.into_iter().take(MAX_IN_PROMPT) {
        text.push_str(&format!("\n- {}: {}", when(e), e.title));
        if e.is_meeting() {
            text.push_str(" (meeting)");
        }
        if let Some(location) = &e.location {
            text.push_str(&format!(" (at {location})"));
        }
        if !e.calendar.is_empty() {
            text.push_str(&format!(" [{}]", e.calendar));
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

/// When an event is announced if its description says nothing and it has no place.
pub const DEFAULT_ALERT: TimeDelta = TimeDelta::minutes(5);
/// When an event with a place ([CalendarEvent::place]) is announced: time to get there.
pub const TRAVEL_ALERT: TimeDelta = TimeDelta::hours(1);
/// All Junior says of a coming event while the user is in a meeting; it announces the event
/// when the meeting ends.
pub const IN_MEETING: &str = "Evento.";

impl CalendarEvent {
    /// Where the user has to go: the location, unless it is a video call (we work remotely,
    /// so a meeting with an address is in person).
    pub fn place(&self) -> Option<&str> {
        let location = self.location.as_deref()?.trim();
        let lower = location.to_lowercase();
        let online = ["://", "teams meeting", "zoom", "google meet"].iter().any(|word| lower.contains(word));
        (!location.is_empty() && !online).then_some(location)
    }

    /// When Junior tells the user the event is coming: the `aviso …` lines of the description
    /// (see [alerts_in]), and [TRAVEL_ALERT] before if it has a place; with neither,
    /// [DEFAULT_ALERT] before. None for all-day and declined events. Soonest first.
    ///
    /// Google doesn't put the event's own notifications in the secret iCal address, hence
    /// the lines in the description.
    pub fn alert_times(&self) -> Vec<DateTime<Local>> {
        if self.all_day || self.declined() {
            return vec![];
        }
        let mut before = alerts_in(&self.description);
        if self.place().is_some() {
            before.push(TRAVEL_ALERT);
        }
        if before.is_empty() {
            before.push(DEFAULT_ALERT);
        }
        let mut times: Vec<DateTime<Local>> = before.into_iter().map(|b| self.start - b).collect();
        times.sort();
        times.dedup();
        times
    }
}

/// The alerts asked for in a description, one per line: `aviso 1h`, `aviso 30min`,
/// `Aviso: 1h30`, `aviso 2 horas`. Any case; HTML tags (Google's editor adds them) count as
/// line breaks. A line that says more than a time (`aviso a Pedro`) is not an alert.
pub fn alerts_in(description: &str) -> Vec<TimeDelta> {
    strip_html(description)
        .lines()
        .filter_map(|line| {
            let line = line.trim().to_lowercase();
            let rest = line.strip_prefix("aviso")?;
            if rest.starts_with(char::is_alphabetic) {
                return None;
            }
            duration(rest.trim_start().trim_start_matches(':'))
        })
        .collect()
}

/// `1h`, `30min`, `1h30`, `2 horas`, `1 h 30 min`.
fn duration(text: &str) -> Option<TimeDelta> {
    let mut rest = text.trim();
    if rest.is_empty() {
        return None;
    }
    let mut total = TimeDelta::zero();
    let mut after_hours = false;
    while !rest.is_empty() {
        let digits = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
        let n: i64 = rest[..digits].parse().ok()?;
        rest = rest[digits..].trim_start();
        let letters = rest.find(|c: char| !c.is_alphabetic()).unwrap_or(rest.len());
        let unit = &rest[..letters];
        rest = rest[letters..].trim_start();
        let part = match unit {
            "h" | "hora" | "horas" => {
                after_hours = true;
                TimeDelta::try_hours(n)?
            }
            "m" | "min" | "mins" | "minuto" | "minutos" => TimeDelta::try_minutes(n)?,
            // The minutes of `1h30`.
            "" if after_hours => TimeDelta::try_minutes(n)?,
            _ => return None,
        };
        total = total.checked_add(&part)?;
    }
    Some(total)
}

/// The text without its HTML tags, which become line breaks, and with `&nbsp;` as a space.
fn strip_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_tag = false;
    for c in text.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => {
                in_tag = false;
                out.push('\n');
            }
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&nbsp;", " ")
}

/// The next alert time after `after`, and the events to announce then: every alert due by
/// then (or by `now`, if it is late), each event once. Only events that haven't started at
/// `now`. An event added after its alert time is announced only if no alert was announced in
/// between (`after` is earlier than its alert): accepted, it is rare.
pub fn next_alert(
    agenda: &[CalendarEvent],
    after: DateTime<Local>,
    now: DateTime<Local>,
) -> Option<(DateTime<Local>, Vec<CalendarEvent>)> {
    let alerts: Vec<(DateTime<Local>, &CalendarEvent)> = agenda
        .iter()
        .filter(|e| e.start > now)
        .flat_map(|e| e.alert_times().into_iter().filter(|t| *t > after).map(move |t| (t, e)))
        .collect();
    let at = alerts.iter().map(|(t, _)| *t).min()?.max(now);
    let mut events: Vec<CalendarEvent> = Vec::new();
    for (_, e) in alerts.into_iter().filter(|(t, _)| *t <= at) {
        if !events.contains(e) {
            events.push(e.clone());
        }
    }
    events.sort_by_key(|e| e.start);
    Some((at, events))
}

/// The note that asks the model to tell the user about the coming events.
pub fn upcoming_note(events: &[CalendarEvent], now: DateTime<Local>) -> String {
    let mut note = String::from("Coming up on the user's calendar:");
    for e in events {
        note.push_str(&format!("\n- {} at {} (in {} minutes)", e.title, e.start.format("%H:%M"), minutes_to(e, now)));
        if let Some(place) = e.place() {
            note.push_str(&format!(", at {place}: they have to get there"));
        }
    }
    note.push_str("\nTell them now, in your own words: short and clear, so it isn't missed.");
    note
}

/// What Junior says when the model can't (or Junior can't talk freely): "Dentista en 1 hora."
pub fn upcoming_sentence(event: &CalendarEvent, now: DateTime<Local>) -> String {
    let title = event.title.trim().trim_end_matches('.');
    let title = if title.is_empty() { "Evento" } else { title };
    let minutes = minutes_to(event, now);
    if minutes <= 0 {
        return format!("{title}, ahora.");
    }
    let (hours, minutes) = (minutes / 60, minutes % 60);
    let hours = match hours {
        0 => None,
        1 => Some("1 hora".to_string()),
        h => Some(format!("{h} horas")),
    };
    let minutes = match minutes {
        0 => None,
        1 => Some("1 minuto".to_string()),
        m => Some(format!("{m} minutos")),
    };
    let left = [hours, minutes].into_iter().flatten().collect::<Vec<_>>().join(" y ");
    format!("{title} en {left}.")
}

/// Minutes until the event starts, rounded.
fn minutes_to(event: &CalendarEvent, now: DateTime<Local>) -> i64 {
    ((event.start - now).num_seconds() + 30).div_euclid(60)
}
