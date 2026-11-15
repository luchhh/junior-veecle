mod common;

use chrono::{DateTime, Local, NaiveDate, TimeZone as _};
use common::{meeting, t0};
use junior_core::calendar::{MAX_IN_PROMPT, context};
use junior_core::{CalendarEvent, Event, Junior, PartStat, Step};

fn now() -> DateTime<Local> {
    t0().local
}

/// An event without other people.
fn alone(title: &str, start: &str, end: &str) -> CalendarEvent {
    CalendarEvent { others: 0, mine: None, ..meeting(title, start, end) }
}

fn all_day(title: &str, first: (u32, u32), days: i64) -> CalendarEvent {
    let start = Local
        .from_local_datetime(&NaiveDate::from_ymd_opt(2026, first.0, first.1).unwrap().and_hms_opt(0, 0, 0).unwrap())
        .unwrap();
    CalendarEvent { all_day: true, end: start + chrono::TimeDelta::days(days), start, ..alone(title, "2026-11-13 00:00", "2026-11-13 00:00") }
}

#[test]
fn a_meeting_is_busy_timed_with_others_and_not_declined() {
    let daily = meeting("Daily", "2026-11-13 10:30", "2026-11-13 10:45");
    assert!(daily.is_meeting());
    // Not answered yet: the user is probably going.
    assert!(CalendarEvent { mine: Some(PartStat::NeedsAction), ..daily.clone() }.is_meeting());
    assert!(CalendarEvent { mine: Some(PartStat::Tentative), ..daily.clone() }.is_meeting());

    assert!(!CalendarEvent { mine: Some(PartStat::Declined), ..daily.clone() }.is_meeting());
    assert!(!CalendarEvent { busy: false, ..daily.clone() }.is_meeting());
    assert!(!alone("Dentista", "2026-11-13 16:00", "2026-11-13 17:00").is_meeting());
    assert!(!CalendarEvent { all_day: true, ..daily }.is_meeting());
}

#[test]
fn the_context_shows_the_coming_week_soonest_first() {
    assert_eq!(context(&[], now()), "Calendar, today and the next 7 days: nothing.");

    let agenda = [
        alone("Dentista", "2026-11-13 16:00", "2026-11-13 17:00"),
        meeting("Daily", "2026-11-13 10:30", "2026-11-13 10:45"),
        // Earlier today: still today.
        meeting("1:1", "2026-11-12 18:51", "2026-11-12 19:30"),
        // The last day: Thursday next week.
        meeting("Sprint planning", "2026-11-19 10:30", "2026-11-19 11:30"),
        // The day after: left out.
        meeting("Retro", "2026-11-20 10:30", "2026-11-20 11:30"),
        CalendarEvent { mine: Some(PartStat::Declined), ..meeting("All hands", "2026-11-13 12:00", "2026-11-13 13:00") },
        CalendarEvent {
            location: Some("Calle Mayor 5".into()),
            calendar: "ana.personal@example.com".into(),
            ..alone("Cena", "2026-11-13 21:00", "2026-11-14 00:30")
        },
    ];
    assert_eq!(
        context(&agenda, now()),
        "Calendar, today and the next 7 days (a meeting is with other people; [the calendar it is in]):\n\
         - Thursday 2026-11-12 18:51-19:30: 1:1 (meeting) [ana@example.com]\n\
         - Friday 2026-11-13 10:30-10:45: Daily (meeting) [ana@example.com]\n\
         - Friday 2026-11-13 16:00-17:00: Dentista [ana@example.com]\n\
         - Friday 2026-11-13 21:00-Saturday 2026-11-14 00:30: Cena (at Calle Mayor 5) [ana.personal@example.com]\n\
         - Thursday 2026-11-19 10:30-11:30: Sprint planning (meeting) [ana@example.com]"
    );
}

#[test]
fn the_context_shows_all_day_events_that_cover_today() {
    let agenda = [
        // Started on Monday, ends on Sunday.
        all_day("Out of office", (11, 9), 7),
        all_day("Cumple de mamá", (11, 13), 1),
        // Ended yesterday.
        all_day("Feria", (11, 10), 2),
    ];
    assert_eq!(
        context(&agenda, now()),
        "Calendar, today and the next 7 days (a meeting is with other people; [the calendar it is in]):\n\
         - Monday 2026-11-09 to Sunday 2026-11-15, all day: Out of office [ana@example.com]\n\
         - Friday 2026-11-13, all day: Cumple de mamá [ana@example.com]"
    );
}

#[test]
fn the_context_has_a_limit() {
    let agenda: Vec<CalendarEvent> =
        (0..MAX_IN_PROMPT + 5).map(|i| meeting(&format!("cosa {i}"), "2026-11-13 10:00", "2026-11-13 11:00")).collect();
    assert_eq!(context(&agenda, now()).lines().count(), MAX_IN_PROMPT + 1);
}

#[test]
fn the_prompt_shows_the_calendar_only_with_calendars() {
    let mut junior = Junior::default();
    let Step::AskModel(prompt) = junior.start_turn(Event::PhotoTaken, t0()) else { panic!() };
    assert!(!prompt.context.contains("Calendar"), "{}", prompt.context);

    junior.set_agenda(Some(vec![meeting("Daily", "2026-11-13 10:30", "2026-11-13 10:45")]), t0().local);
    let Step::AskModel(prompt) = junior.start_turn(Event::PhotoTaken, t0()) else { panic!() };
    assert!(prompt.context.ends_with("- Friday 2026-11-13 10:30-10:45: Daily (meeting) [ana@example.com]"), "{}", prompt.context);
}
