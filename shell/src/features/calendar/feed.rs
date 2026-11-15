/// A calendar feed: the secret iCal address of a Google calendar, and the reader of what it
/// returns (RFC 5545, the parts Google uses).
///
/// The address is the key to the calendar, so it is never logged: only the calendar's email,
/// which is in the address (`/calendar/ical/<email>/private-…/basic.ics`) and is also how the
/// user appears in the attendees.
use std::collections::HashSet;

use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, TimeDelta, TimeZone as _, Utc};
use junior_core::{CalendarEvent, PartStat};

pub struct Feed {
    url: String,
    /// The calendar's owner: the user, lowercase.
    pub email: String,
}

impl Feed {
    pub fn new(url: &str) -> Self {
        Self { url: url.trim().into(), email: email_in(url).unwrap_or_default() }
    }

    /// Downloads the calendar. Errors leave the address out.
    pub async fn fetch(&self, client: &reqwest::Client) -> Result<String, reqwest::Error> {
        let response = client.get(&self.url).send().await.map_err(|e| e.without_url())?;
        let response = response.error_for_status().map_err(|e| e.without_url())?;
        response.text().await.map_err(|e| e.without_url())
    }
}

/// `JUNIOR_CALENDARS`: the secret iCal addresses, separated by commas.
pub fn feeds_from_env() -> Vec<Feed> {
    std::env::var("JUNIOR_CALENDARS")
        .unwrap_or_default()
        .split(',')
        .filter(|url| !url.trim().is_empty())
        .map(Feed::new)
        .collect()
}

/// The email in a Google address: the part after `/ical/`, `%40` for `@`.
fn email_in(url: &str) -> Option<String> {
    let encoded = url.split("/ical/").nth(1)?.split('/').next()?;
    Some(percent_decode(encoded).to_lowercase())
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(byte) = text.get(i + 1..i + 3).and_then(|hex| u8::from_str_radix(hex, 16).ok())
        {
            out.push(byte);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The occurrences of the events in `ics` that overlap `from..to`, soonest first. A repeating
/// event gives one per occurrence, with its skipped days (`EXDATE`) left out and its moved
/// occurrences (`RECURRENCE-ID`) where they were moved to. `me` is the user's email.
pub fn parse(ics: &str, me: &str, from: DateTime<Local>, to: DateTime<Local>) -> Vec<CalendarEvent> {
    let vevents = vevents(ics);

    // Occurrences changed on their own: their original start, so the repeating event skips it.
    let moved: HashSet<(&str, DateTime<Local>)> = vevents
        .iter()
        .filter_map(|v| Some((v.value("UID")?, v.time("RECURRENCE-ID")?.0)))
        .collect();

    let mut events = Vec::new();
    for v in &vevents {
        if v.value("STATUS") == Some("CANCELLED") {
            continue;
        }
        let Some((start, all_day)) = v.time("DTSTART") else { continue };
        let end = match v.time("DTEND") {
            Some((end, _)) => end,
            None if all_day => start + TimeDelta::days(1),
            None => start,
        };
        let length = end - start;

        let starts = if v.get("RRULE").is_some() && v.get("RECURRENCE-ID").is_none() {
            let uid = v.value("UID").unwrap_or_default();
            match occurrences(v, from - length, to) {
                Ok(starts) => starts.into_iter().filter(|s| !moved.contains(&(uid, *s))).collect(),
                Err(e) => {
                    eprintln!("[Calendar] can't repeat {:?}: {e}", v.text("SUMMARY"));
                    vec![start]
                }
            }
        } else {
            vec![start]
        };

        for start in starts {
            let end = start + length;
            if start < to && (end > from || start >= from) {
                events.push(event(v, start, end, all_day, me));
            }
        }
    }
    events.sort_by_key(|e| e.start);
    events
}

/// The starts of a repeating event from `from` to `to`.
fn occurrences(v: &VEvent, from: DateTime<Local>, to: DateTime<Local>) -> Result<Vec<DateTime<Local>>, String> {
    let rule: String = v
        .props
        .iter()
        .filter(|p| matches!(p.name.as_str(), "DTSTART" | "RRULE" | "EXDATE" | "RDATE"))
        .map(|p| p.line.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let set: rrule::RRuleSet = rule.parse().map_err(|e: rrule::RRuleError| e.to_string())?;
    let result = set.after(from.with_timezone(&rrule::Tz::LOCAL)).before(to.with_timezone(&rrule::Tz::LOCAL)).all(1000);
    Ok(result.dates.into_iter().map(|d| d.with_timezone(&Local)).collect())
}

fn event(v: &VEvent, start: DateTime<Local>, end: DateTime<Local>, all_day: bool, me: &str) -> CalendarEvent {
    let mut others = 0;
    let mut mine = None;
    for attendee in v.all("ATTENDEE") {
        if matches!(attendee.param("CUTYPE"), Some("RESOURCE" | "ROOM")) {
            continue;
        }
        let email = attendee.value.trim_start_matches("mailto:").trim_start_matches("MAILTO:").to_lowercase();
        if email == me {
            mine = attendee.param("PARTSTAT").and_then(part_stat);
        } else {
            others += 1;
        }
    }
    let location = v.text("LOCATION").filter(|l| !l.trim().is_empty());
    CalendarEvent {
        title: v.text("SUMMARY").unwrap_or_default(),
        start,
        end,
        all_day,
        busy: v.value("TRANSP") != Some("TRANSPARENT"),
        others,
        mine,
        description: v.text("DESCRIPTION").unwrap_or_default(),
        location,
        calendar: me.to_string(),
    }
}

fn part_stat(value: &str) -> Option<PartStat> {
    match value {
        "ACCEPTED" => Some(PartStat::Accepted),
        "TENTATIVE" => Some(PartStat::Tentative),
        "DECLINED" => Some(PartStat::Declined),
        "NEEDS-ACTION" => Some(PartStat::NeedsAction),
        _ => None,
    }
}

/// One property: `NAME;PARAM=value;…:value`.
struct Prop {
    name: String,
    params: Vec<(String, String)>,
    value: String,
    /// The whole unfolded line, for the repeat rules.
    line: String,
}

impl Prop {
    fn param(&self, name: &str) -> Option<&str> {
        self.params.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }
}

struct VEvent {
    props: Vec<Prop>,
}

impl VEvent {
    fn get(&self, name: &str) -> Option<&Prop> {
        self.props.iter().find(|p| p.name == name)
    }

    fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Prop> {
        self.props.iter().filter(move |p| p.name == name)
    }

    fn value(&self, name: &str) -> Option<&str> {
        self.get(name).map(|p| p.value.as_str())
    }

    /// A text value, unescaped.
    fn text(&self, name: &str) -> Option<String> {
        self.value(name).map(unescape)
    }

    /// A date or date-time, and whether it is a date (all day).
    fn time(&self, name: &str) -> Option<(DateTime<Local>, bool)> {
        let prop = self.get(name)?;
        let value = prop.value.trim();
        if prop.param("VALUE") == Some("DATE") || value.len() == 8 {
            let date = NaiveDate::parse_from_str(value, "%Y%m%d").ok()?;
            return Some((local(date.and_hms_opt(0, 0, 0)?)?, true));
        }
        if let Some(utc) = value.strip_suffix('Z') {
            let naive = NaiveDateTime::parse_from_str(utc, "%Y%m%dT%H%M%S").ok()?;
            return Some((Utc.from_utc_datetime(&naive).with_timezone(&Local), false));
        }
        let naive = NaiveDateTime::parse_from_str(value, "%Y%m%dT%H%M%S").ok()?;
        let time = match prop.param("TZID") {
            Some(tzid) => {
                let tz: chrono_tz::Tz = tzid.parse().ok()?;
                tz.from_local_datetime(&naive).earliest()?.with_timezone(&Local)
            }
            None => local(naive)?,
        };
        Some((time, false))
    }
}

fn local(naive: NaiveDateTime) -> Option<DateTime<Local>> {
    Local.from_local_datetime(&naive).earliest()
}

/// The `VEVENT`s, without their alarms.
fn vevents(ics: &str) -> Vec<VEvent> {
    let mut events = Vec::new();
    let mut current: Option<VEvent> = None;
    let mut nested = 0;
    for line in unfold(ics) {
        match line.as_str() {
            "BEGIN:VEVENT" => current = Some(VEvent { props: Vec::new() }),
            "END:VEVENT" => events.extend(current.take()),
            _ if line.starts_with("BEGIN:") && current.is_some() => nested += 1,
            _ if line.starts_with("END:") && current.is_some() => nested -= 1,
            _ => {
                if let Some(event) = current.as_mut()
                    && nested == 0
                    && let Some(prop) = prop(&line)
                {
                    event.props.push(prop);
                }
            }
        }
    }
    events
}

/// Long lines are split, each part after the first starting with a space or a tab.
fn unfold(ics: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for line in ics.lines() {
        match (line.strip_prefix([' ', '\t']), lines.last_mut()) {
            (Some(rest), Some(last)) => last.push_str(rest),
            _ => lines.push(line.to_string()),
        }
    }
    lines
}

fn prop(line: &str) -> Option<Prop> {
    // The value starts at the first colon outside quotes.
    let mut quoted = false;
    let colon = line.char_indices().find_map(|(i, c)| {
        match c {
            '"' => quoted = !quoted,
            ':' if !quoted => return Some(i),
            _ => {}
        }
        None
    })?;
    let (head, value) = (&line[..colon], &line[colon + 1..]);
    let mut parts = split_unquoted(head, ';').into_iter();
    let name = parts.next()?.to_uppercase();
    let params = parts
        .filter_map(|p| {
            let (n, v) = p.split_once('=')?;
            Some((n.to_uppercase(), v.trim_matches('"').to_string()))
        })
        .collect();
    Some(Prop { name, params, value: value.to_string(), line: line.to_string() })
}

fn split_unquoted(text: &str, separator: char) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut quoted = false;
    let mut start = 0;
    for (i, c) in text.char_indices() {
        match c {
            '"' => quoted = !quoted,
            c if c == separator && !quoted => {
                parts.push(&text[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&text[start..]);
    parts
}

/// `\n`, `\,`, `\;` and `\\` in text values.
fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n' | 'N') => out.push('\n'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}
