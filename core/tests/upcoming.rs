mod common;

use chrono::{DateTime, Local, TimeDelta};
use common::{after, at, meeting, notices, reply, say, spoke, t0, turn};
use junior_core::calendar::{alerts_in, next_alert, upcoming_note, upcoming_sentence};
use junior_core::{Ask, CalendarEvent, Event, Intent, Junior, PartStat, Plan, Step, Then};

// t0 is 18:51:30.

/// An event without other people.
fn alone(title: &str, start: &str, end: &str) -> CalendarEvent {
    CalendarEvent { others: 0, mine: None, ..meeting(title, start, end) }
}

fn dentist() -> CalendarEvent {
    CalendarEvent {
        location: Some("Calle Mayor 5, Madrid".into()),
        ..alone("Dentista", "2026-11-12 20:00", "2026-11-12 21:00")
    }
}

fn minutes(m: i64) -> TimeDelta {
    TimeDelta::minutes(m)
}

#[test]
fn the_description_says_when_to_announce_an_event() {
    assert_eq!(alerts_in("aviso 1h"), [minutes(60)]);
    assert_eq!(alerts_in("Aviso: 30min"), [minutes(30)]);
    assert_eq!(alerts_in("AVISO 1h30"), [minutes(90)]);
    assert_eq!(alerts_in("aviso 2 horas"), [minutes(120)]);
    assert_eq!(alerts_in("aviso 1 h 15 min"), [minutes(75)]);
    assert_eq!(alerts_in("aviso 45 minutos"), [minutes(45)]);
    // Several lines, between other text; Google's editor writes HTML.
    assert_eq!(
        alerts_in("Llevar la tarjeta\n  aviso 1h  \n<p>aviso&nbsp;10m</p><br>Planta 2"),
        [minutes(60), minutes(10)]
    );

    // Not an alert: more than a time, not at the start of the line, no time.
    for text in ["aviso a Pedro", "aviso 1h si llueve", "avisos 1h", "Llamar, aviso 1h", "aviso", "aviso 1", "aviso h"] {
        assert!(alerts_in(text).is_empty(), "{text:?}");
    }
    assert!(alerts_in("aviso 99999999999999999999h").is_empty());
}

#[test]
fn an_event_is_announced_5_minutes_before_or_when_it_says() {
    let daily = meeting("Daily", "2026-11-13 10:30", "2026-11-13 10:45");
    assert_eq!(daily.alert_times(), [at("2026-11-13 10:25")]);

    let review = CalendarEvent { description: "aviso 1h\naviso 15min".into(), ..daily.clone() };
    assert_eq!(review.alert_times(), [at("2026-11-13 09:30"), at("2026-11-13 10:15")]);

    // Not all-day events nor declined ones.
    assert!(CalendarEvent { all_day: true, ..daily.clone() }.alert_times().is_empty());
    assert!(CalendarEvent { mine: Some(PartStat::Declined), ..daily }.alert_times().is_empty());
}

#[test]
fn an_event_with_a_place_is_announced_an_hour_before() {
    assert_eq!(dentist().place(), Some("Calle Mayor 5, Madrid"));
    assert_eq!(dentist().alert_times(), [at("2026-11-12 19:00")]);
    // Also asked in the description: once.
    let asked = CalendarEvent { description: "aviso 1h\naviso 10min".into(), ..dentist() };
    assert_eq!(asked.alert_times(), [at("2026-11-12 19:00"), at("2026-11-12 19:50")]);

    // A video call is no place to go.
    for location in ["https://meet.google.com/abc-defg-hij", "Microsoft Teams Meeting", "Zoom", "  "] {
        let call = CalendarEvent { location: Some(location.into()), ..dentist() };
        assert_eq!(call.place(), None, "{location:?}");
        assert_eq!(call.alert_times(), [at("2026-11-12 19:55")], "{location:?}");
    }
}

#[test]
fn the_next_alert_comes_with_every_event_due_by_then() {
    let daily = meeting("Daily", "2026-11-12 19:30", "2026-11-12 19:45");
    let call = alone("Llamar a mamá", "2026-11-12 19:30", "2026-11-12 19:40");
    let agenda = [dentist(), call.clone(), daily.clone()];
    let now = t0().local;

    assert_eq!(next_alert(&agenda, now, now), Some((at("2026-11-12 19:00"), vec![dentist()])));
    // Both at 19:25.
    assert_eq!(next_alert(&agenda, at("2026-11-12 19:00"), now), Some((at("2026-11-12 19:25"), vec![call.clone(), daily])));
    assert_eq!(next_alert(&agenda, at("2026-11-12 19:25"), now), None);

    // Late (Junior was busy): everything due so far, at once, now.
    let late = at("2026-11-12 19:27");
    assert_eq!(next_alert(&agenda, now, late).map(|(at, e)| (at, e.len())), Some((late, 3)));
    // An event added after its alert time is still announced, unless it started.
    assert_eq!(next_alert(std::slice::from_ref(&call), now, at("2026-11-12 19:29")), Some((at("2026-11-12 19:29"), vec![call.clone()])));
    assert_eq!(next_alert(&[call], now, at("2026-11-12 19:30")), None);
}

#[test]
fn the_sentence_says_how_long_until_the_event() {
    let dentist = dentist();
    let before = |m: i64| dentist.start - minutes(m);
    assert_eq!(upcoming_sentence(&dentist, before(60)), "Dentista en 1 hora.");
    assert_eq!(upcoming_sentence(&dentist, before(90)), "Dentista en 1 hora y 30 minutos.");
    assert_eq!(upcoming_sentence(&dentist, before(120)), "Dentista en 2 horas.");
    assert_eq!(upcoming_sentence(&dentist, before(5)), "Dentista en 5 minutos.");
    assert_eq!(upcoming_sentence(&dentist, before(1)), "Dentista en 1 minuto.");
    // Rounded to the minute.
    assert_eq!(upcoming_sentence(&dentist, dentist.start - TimeDelta::seconds(299)), "Dentista en 5 minutos.");
    assert_eq!(upcoming_sentence(&dentist, dentist.start - TimeDelta::seconds(10)), "Dentista, ahora.");

    let note = upcoming_note(std::slice::from_ref(&dentist), before(60));
    assert_eq!(
        note,
        "Coming up on the user's calendar:\n\
         - Dentista at 20:00 (in 60 minutes), at Calle Mayor 5, Madrid: they have to get there\n\
         Tell them now, in your own words: short and clear, so it isn't missed."
    );
}

/// A Junior with the dentist at 20:00 on the calendar, since t0.
fn with_dentist() -> Junior {
    let mut junior = Junior::default();
    junior.set_agenda(Some(vec![dentist()]), t0().local);
    junior
}

fn upcoming_at(junior: &Junior, now: DateTime<Local>) -> Event {
    let Some((_, event)) = junior.next_calendar_event(now) else { panic!("no calendar event") };
    event
}

#[test]
fn junior_announces_a_coming_event_in_its_own_words() {
    let mut junior = with_dentist();
    let alert_time = at("2026-11-12 19:00");
    assert_eq!(junior.next_calendar_event(t0().local), Some((alert_time, Event::Upcoming { at: alert_time, events: vec![dentist()] })));

    let now = after(t0(), 9);
    let Step::AskModel(prompt) = junior.start_turn(upcoming_at(&junior, now.local), now) else { panic!() };
    assert_eq!(prompt.ask, Ask::Upcoming { note: upcoming_note(&[dentist()], now.local) });
    assert!(prompt.context.contains("Dentista (at Calle Mayor 5, Madrid)"), "{}", prompt.context);

    // Like a reminder: it can't sleep, look or change reminders.
    let plan = junior.finish_turn(reply([say("¡Al dentista en una hora!"), Intent::Sleep, Intent::Look]), now);
    assert_eq!(plan.said().as_deref(), Some("¡Al dentista en una hora!"));
    assert_eq!(plan.then, Then::Nothing);
    assert!(!junior.is_asleep());

    // Announced: nothing more about it.
    assert_eq!(junior.next_calendar_event(now.local), None);
}

#[test]
fn the_fixed_sentence_is_said_if_the_model_says_nothing_or_fails() {
    let now = after(t0(), 9);
    let expected: Plan = vec![junior_core::BodyCommand::Notice("Dentista en 1 hora.".into())].into();

    let mut junior = with_dentist();
    junior.start_turn(upcoming_at(&junior, now.local), now);
    let plan = junior.finish_turn(reply([Intent::Emotion(junior_protocol::Emotion::Happy)]), now);
    assert_eq!(notices(&plan.body), ["Dentista en 1 hora."]);

    let mut junior = with_dentist();
    junior.start_turn(upcoming_at(&junior, now.local), now);
    assert_eq!(junior.model_failed(now).body, expected.body);
}

#[test]
fn asleep_or_quiet_junior_says_a_fixed_sentence() {
    let now = after(t0(), 9);
    let fixed = Step::Say(vec![junior_core::BodyCommand::Notice("Dentista en 1 hora.".into())].into());

    let mut junior = with_dentist();
    turn(&mut junior, spoke(), reply([say("buenas noches"), Intent::Sleep]), t0());
    assert_eq!(junior.start_turn(upcoming_at(&junior, now.local), now), fixed);

    let mut junior = with_dentist();
    turn(&mut junior, spoke(), reply([say("vale"), Intent::BeQuiet { minutes: 30.0 }]), t0());
    assert_eq!(junior.start_turn(upcoming_at(&junior, now.local), now), fixed);
}

/// A Junior in the Daily, which lasts until 19:25 with the grace time, with `others` on the
/// calendar too.
fn in_the_daily(others: Vec<CalendarEvent>) -> Junior {
    let mut junior = Junior::default();
    let mut agenda = vec![meeting("Daily", "2026-11-12 18:55", "2026-11-12 19:10")];
    agenda.extend(others);
    junior.set_agenda(Some(agenda), t0().local);
    assert_eq!(junior.start_turn(Event::MeetingStarted, after(t0(), 4)), Step::Nothing);
    junior
}

fn in_meeting() -> Step {
    Step::Say(vec![junior_core::BodyCommand::Notice(junior_core::calendar::IN_MEETING.into())].into())
}

#[test]
fn in_a_meeting_a_coming_event_is_announced_when_it_ends() {
    let mut junior = in_the_daily(vec![dentist()]);

    // The dentist's alert at 19:00: only "Evento.".
    let now = after(t0(), 9);
    assert_eq!(junior.start_turn(upcoming_at(&junior, now.local), now), in_meeting());
    assert_eq!(junior_core::calendar::IN_MEETING, "Evento.");
    assert_eq!(junior.next_calendar_event(now.local), Some((at("2026-11-12 19:25"), Event::MeetingEnded)));

    // The meeting ends: Junior wakes up, then announces it in its own words.
    let ended = after(t0(), 34);
    junior.start_turn(Event::MeetingEnded, ended);
    let Step::AskModel(prompt) = junior.start_turn(upcoming_at(&junior, ended.local), ended) else { panic!() };
    assert_eq!(prompt.ask, Ask::Upcoming { note: upcoming_note(&[dentist()], ended.local) });
    junior.finish_turn(reply([say("¡El dentista!")]), ended);
    assert_eq!(junior.next_calendar_event(ended.local), None);
}

#[test]
fn an_event_that_started_in_the_meeting_is_not_announced_after_it() {
    let call = alone("Llamar a mamá", "2026-11-12 19:15", "2026-11-12 19:20");
    let mut junior = in_the_daily(vec![call]);
    let now = after(t0(), 19);
    assert_eq!(junior.start_turn(upcoming_at(&junior, now.local), now), in_meeting());

    let ended = after(t0(), 34);
    junior.start_turn(Event::MeetingEnded, ended);
    assert_eq!(junior.next_calendar_event(ended.local), None);
}

#[test]
fn woken_up_in_the_meeting_junior_announces_at_once() {
    let mut junior = in_the_daily(vec![dentist()]);
    let now = after(t0(), 9);
    junior.start_turn(upcoming_at(&junior, now.local), now);

    let woken = after(t0(), 10);
    junior.start_turn(Event::HeardWhileAsleep("Junior, despierta".into()), woken);
    let alert = upcoming_at(&junior, woken.local);
    assert!(matches!(&alert, Event::Upcoming { events, .. } if *events == [dentist()]), "{alert:?}");
}

#[test]
fn alerts_before_the_calendar_was_read_are_not_announced() {
    // Junior restarted at 19:10: the dentist's alert at 19:00 was before.
    let mut junior = Junior::default();
    let restart = after(t0(), 19).local;
    junior.set_agenda(Some(vec![dentist()]), restart);
    assert_eq!(junior.next_calendar_event(restart), None);

    // A new reading of the calendar doesn't move it.
    let daily = meeting("Daily", "2026-11-12 19:30", "2026-11-12 19:45");
    junior.set_agenda(Some(vec![dentist(), daily.clone()]), after(t0(), 29).local);
    assert_eq!(
        junior.next_calendar_event(restart),
        Some((at("2026-11-12 19:25"), Event::Upcoming { at: at("2026-11-12 19:25"), events: vec![daily] }))
    );
}
