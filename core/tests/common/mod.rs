#![allow(dead_code)]

use std::sync::OnceLock;
use std::time::{Duration, Instant};

use chrono::{DateTime, Local, TimeZone as _};
use junior_core::{BodyCommand, CalendarEvent, Event, Intent, Junior, Now, PartStat, Plan, Reply, Step};

pub const MINUTE: Duration = Duration::from_secs(60);

/// Thursday 2026-11-12 18:51:30 local time, and an instant to go with it (the same one on
/// every call).
pub fn t0() -> Now {
    static INSTANT: OnceLock<Instant> = OnceLock::new();
    Now {
        instant: *INSTANT.get_or_init(Instant::now),
        local: Local.with_ymd_and_hms(2026, 11, 12, 18, 51, 30).unwrap(),
    }
}

/// `now`, `minutes` later.
pub fn after(now: Now, minutes: u32) -> Now {
    Now {
        instant: now.instant + MINUTE * minutes,
        local: now.local + chrono::TimeDelta::minutes(minutes.into()),
    }
}

pub fn at(text: &str) -> DateTime<Local> {
    junior_core::reminders::parse_at(text, t0().local).unwrap()
}

pub fn reply(intents: impl IntoIterator<Item = Intent>) -> Reply {
    Reply { intents: intents.into_iter().collect() }
}

pub fn say(text: &str) -> Intent {
    Intent::Say(text.into())
}

pub fn notices(body: &[BodyCommand]) -> Vec<&str> {
    body.iter()
        .filter_map(|c| match c {
            BodyCommand::Notice(text) => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

/// Someone spoke, with plenty of speech.
pub fn spoke() -> Event {
    Event::UserSpoke { speech_ms: Some(1000) }
}

/// Heard while asleep, with how sure the model was.
pub fn heard(text: &str, logprob: f64) -> Event {
    Event::HeardWhileAsleep(junior_core::wake::Heard { text: text.into(), logprob })
}

/// A whole turn: the event, then the model's reply.
pub fn turn(junior: &mut Junior, event: Event, reply: Reply, now: Now) -> Plan {
    let step = junior.start_turn(event, now);
    assert!(matches!(step, Step::AskModel(_)), "{step:?}");
    junior.finish_turn(reply, now)
}

/// A Junior whose camera someone allowed for 10 minutes at `now`.
pub fn with_camera(now: Now) -> Junior {
    let mut junior = Junior::default();
    turn(&mut junior, spoke(), reply([Intent::AllowCamera { minutes: 10.0 }]), now);
    junior
}

/// A meeting with two other people, accepted.
pub fn meeting(title: &str, start: &str, end: &str) -> CalendarEvent {
    CalendarEvent {
        title: title.into(),
        start: at(start),
        end: at(end),
        all_day: false,
        busy: true,
        others: 2,
        mine: Some(PartStat::Accepted),
        description: String::new(),
        location: None,
        calendar: "ana@example.com".into(),
    }
}
