use chrono::{DateTime, Local, NaiveDate, TimeDelta, TimeZone as _};
use junior_core::{CalendarEvent, PartStat};
use junior_veecle::features::calendar::feed::{Feed, parse};

/// Thursday 2026-11-12 18:51 local time.
fn now() -> DateTime<Local> {
    Local.with_ymd_and_hms(2026, 11, 12, 18, 51, 30).unwrap()
}

/// A time in Berlin, where the events of the example are.
fn berlin(y: i32, m: u32, d: u32, h: u32, min: u32) -> DateTime<Local> {
    chrono_tz::Europe::Berlin.with_ymd_and_hms(y, m, d, h, min, 0).unwrap().with_timezone(&Local)
}

fn midnight(m: u32, d: u32) -> DateTime<Local> {
    Local.from_local_datetime(&NaiveDate::from_ymd_opt(2026, m, d).unwrap().and_hms_opt(0, 0, 0).unwrap()).unwrap()
}

const ME: &str = "ana@example.com";

/// A made-up calendar, in Google's format: lines end in CRLF, long lines are folded.
const ICS: &str = "BEGIN:VCALENDAR\r
PRODID:-//Google Inc//Google Calendar 70.9054//EN\r
VERSION:2.0\r
BEGIN:VTIMEZONE\r
TZID:Europe/Berlin\r
BEGIN:STANDARD\r
DTSTART:19701025T030000\r
END:STANDARD\r
END:VTIMEZONE\r
BEGIN:VEVENT\r
DTSTART;TZID=Europe/Berlin:20261113T090000\r
DTEND;TZID=Europe/Berlin:20261113T100000\r
UID:review@google.com\r
ATTENDEE;CUTYPE=INDIVIDUAL;ROLE=REQ-PARTICIPANT;PARTSTAT=ACCEPTED;CN=Bob;X-NUM-GUE\r
 STS=0:mailto:bob@example.com\r
ATTENDEE;CUTYPE=INDIVIDUAL;ROLE=REQ-PARTICIPANT;PARTSTAT=NEEDS-ACTION;CN=Ana;X-NUM\r
 -GUESTS=0:mailto:Ana@example.com\r
ATTENDEE;CUTYPE=RESOURCE;ROLE=REQ-PARTICIPANT;PARTSTAT=ACCEPTED;CN=\"Room; big\":\r
 mailto:room@resource.example.com\r
SUMMARY:Review\r
DESCRIPTION:Agenda:\\n- demo\\, then questions\\; and more\r
TRANSP:OPAQUE\r
BEGIN:VALARM\r
ACTION:DISPLAY\r
DESCRIPTION:This is an event reminder\r
TRIGGER:-P0DT0H10M0S\r
END:VALARM\r
END:VEVENT\r
BEGIN:VEVENT\r
DTSTART:20261113T130000Z\r
DTEND:20261113T133000Z\r
UID:allhands@google.com\r
ATTENDEE;PARTSTAT=ACCEPTED:mailto:bob@example.com\r
ATTENDEE;PARTSTAT=DECLINED:mailto:ana@example.com\r
SUMMARY:All hands\r
END:VEVENT\r
BEGIN:VEVENT\r
DTSTART;VALUE=DATE:20261109\r
DTEND;VALUE=DATE:20261116\r
UID:ooo@google.com\r
SUMMARY:Out of office\r
TRANSP:TRANSPARENT\r
END:VEVENT\r
BEGIN:VEVENT\r
DTSTART;TZID=Europe/Berlin:20260105T103000\r
DTEND;TZID=Europe/Berlin:20260105T104500\r
RRULE:FREQ=DAILY\r
EXDATE;TZID=Europe/Berlin:20261113T103000\r
UID:daily@google.com\r
ATTENDEE;PARTSTAT=ACCEPTED:mailto:bob@example.com\r
ATTENDEE;PARTSTAT=ACCEPTED:mailto:ana@example.com\r
SUMMARY:Daily\r
END:VEVENT\r
BEGIN:VEVENT\r
DTSTART;TZID=Europe/Berlin:20261112T190000\r
DTEND;TZID=Europe/Berlin:20261112T191500\r
RECURRENCE-ID;TZID=Europe/Berlin:20261112T103000\r
UID:daily@google.com\r
ATTENDEE;PARTSTAT=ACCEPTED:mailto:bob@example.com\r
ATTENDEE;PARTSTAT=ACCEPTED:mailto:ana@example.com\r
SUMMARY:Daily (late)\r
END:VEVENT\r
BEGIN:VEVENT\r
DTSTART;TZID=Europe/Berlin:20261114T103000\r
DTEND;TZID=Europe/Berlin:20261114T104500\r
RECURRENCE-ID;TZID=Europe/Berlin:20261114T103000\r
UID:daily@google.com\r
STATUS:CANCELLED\r
SUMMARY:Daily\r
END:VEVENT\r
BEGIN:VEVENT\r
DTSTART;VALUE=DATE:20201113\r
DTEND;VALUE=DATE:20201114\r
RRULE:FREQ=YEARLY\r
UID:birthday@google.com\r
SUMMARY:Cumple de mamá\r
TRANSP:TRANSPARENT\r
END:VEVENT\r
BEGIN:VEVENT\r
DTSTART;TZID=Europe/Berlin:20261113T160000\r
DTEND;TZID=Europe/Berlin:20261113T170000\r
UID:dentist@google.com\r
SUMMARY:Dentista\r
LOCATION:Calle Mayor 5\\, Madrid\r
DESCRIPTION:aviso 1h\r
END:VEVENT\r
BEGIN:VEVENT\r
DTSTART;TZID=Europe/Berlin:20261113T200000\r
DTEND;TZID=Europe/Berlin:20261113T210000\r
UID:party@google.com\r
STATUS:CANCELLED\r
SUMMARY:Fiesta\r
END:VEVENT\r
BEGIN:VEVENT\r
DTSTART;TZID=Europe/Berlin:20261201T100000\r
DTEND;TZID=Europe/Berlin:20261201T110000\r
UID:later@google.com\r
SUMMARY:Later\r
END:VEVENT\r
END:VCALENDAR\r
";

fn events() -> Vec<CalendarEvent> {
    parse(ICS, ME, now() - TimeDelta::days(1), now() + TimeDelta::days(3))
}

fn find<'a>(events: &'a [CalendarEvent], title: &str) -> Vec<&'a CalendarEvent> {
    events.iter().filter(|e| e.title == title).collect()
}

#[test]
fn the_email_comes_from_the_address() {
    let feed = Feed::new("https://calendar.google.com/calendar/ical/Ana%40example.com/private-abc123/basic.ics");
    assert_eq!(feed.email, ME);
}

#[test]
fn the_events_are_in_the_window_soonest_first() {
    let titles: Vec<String> = events().into_iter().map(|e| e.title).collect();
    // Left out: the cancelled "Fiesta", "Later" (in December), and the Daily of the 12th
    // (moved), the 13th (skipped) and the 14th (cancelled).
    assert_eq!(
        titles,
        ["Out of office", "Daily (late)", "Cumple de mamá", "Review", "All hands", "Dentista", "Daily"]
    );
}

#[test]
fn a_repeating_event_gives_its_occurrences() {
    let events = events();
    let daily = find(&events, "Daily");
    assert_eq!(daily.len(), 1);
    assert_eq!((daily[0].start, daily[0].end), (berlin(2026, 11, 15, 10, 30), berlin(2026, 11, 15, 10, 45)));
    assert!(daily[0].is_meeting());

    let moved = find(&events, "Daily (late)");
    assert_eq!((moved[0].start, moved[0].end), (berlin(2026, 11, 12, 19, 0), berlin(2026, 11, 12, 19, 15)));

    let birthday = find(&events, "Cumple de mamá");
    assert_eq!((birthday[0].start, birthday[0].end), (midnight(11, 13), midnight(11, 14)));
    assert!(birthday[0].all_day);
}

#[test]
fn the_attendees_say_whether_it_is_a_meeting() {
    let events = events();
    let review = find(&events, "Review")[0];
    // Bob; not the room, not the user (whatever the case of the email).
    assert_eq!((review.others, review.mine), (1, Some(PartStat::NeedsAction)));
    assert!(review.is_meeting());
    assert_eq!((review.start, review.end), (berlin(2026, 11, 13, 9, 0), berlin(2026, 11, 13, 10, 0)));
    // Unescaped, and the alarm's description is not the event's.
    assert_eq!(review.description, "Agenda:\n- demo, then questions; and more");

    let all_hands = find(&events, "All hands")[0];
    assert_eq!(all_hands.mine, Some(PartStat::Declined));
    assert!(!all_hands.is_meeting());
    assert_eq!(all_hands.start, berlin(2026, 11, 13, 14, 0));

    let dentist = find(&events, "Dentista")[0];
    assert_eq!((dentist.others, dentist.mine), (0, None));
    assert!(!dentist.is_meeting());
    assert_eq!(dentist.location.as_deref(), Some("Calle Mayor 5, Madrid"));
    assert_eq!(dentist.description, "aviso 1h");
    // The calendar is the one it was read from.
    assert_eq!(dentist.calendar, ME);

    let away = find(&events, "Out of office")[0];
    assert!(away.all_day && !away.busy);
    assert_eq!((away.start, away.end), (midnight(11, 9), midnight(11, 16)));
}

#[test]
fn a_broken_calendar_gives_nothing() {
    assert!(parse("<html>Not found</html>", ME, now(), now() + TimeDelta::days(3)).is_empty());
}
