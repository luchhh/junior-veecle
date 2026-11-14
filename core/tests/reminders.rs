mod common;

use chrono::TimeDelta;
use common::{at, reply, say, spoke, t0, turn};
use junior_core::reminders::{self, MAX_IN_PROMPT, NOT_SAVED, due_note, fixed_sentence, parse_at};
use junior_core::{Ask, BodyCommand, Event, Intent, Junior, Remember, Reminder, Step};

fn now() -> chrono::DateTime<chrono::Local> {
    t0().local
}

#[test]
fn reminder_times_are_local_and_in_the_coming_year() {
    assert_eq!(at("2026-11-12 20:51"), now() + TimeDelta::seconds(2 * 3600 - 30));
    // The current minute still counts: the model only knows minutes.
    assert!(parse_at("2026-11-12 18:51", now()).is_ok());
    assert!(parse_at("2026-11-12 18:50", now()).unwrap_err().contains("past"));
    assert!(parse_at("2027-11-14 09:00", now()).unwrap_err().contains("year"));
    assert!(parse_at("mañana a las 11", now()).unwrap_err().contains("can't read"));
}

#[test]
fn only_a_voice_turn_changes_reminders() {
    let asked = || {
        reply([
            say("Vale"),
            Intent::CancelReminder(3),
            Intent::Remind { what: "la ropa".into(), at: "2026-11-12 20:51".into() },
        ])
    };

    let plan = turn(&mut Junior::default(), spoke(), asked(), t0());
    assert_eq!(plan.body, [BodyCommand::Say("Vale".into())]);
    assert_eq!(plan.reminders.cancel, [3]);
    assert_eq!(plan.reminders.add.len(), 1);
    assert_eq!((plan.reminders.add[0].what.as_str(), plan.reminders.add[0].at), ("la ropa", at("2026-11-12 20:51")));
    // A turn that changes reminders stays out of long-term memory.
    assert_eq!(plan.remember, Remember::SessionOnly);

    for event in [Event::NobodyTalked { minutes: 25 }, Event::PhotoTaken] {
        let plan = turn(&mut Junior::default(), event, asked(), t0());
        assert_eq!(plan.body, [BodyCommand::Say("Vale".into())]);
        assert!(plan.reminders.is_empty(), "{:?}", plan.reminders);
    }
}

#[test]
fn a_reminder_that_cant_be_saved_is_said_out_loud() {
    let asked = reply([Intent::Remind { what: "el pelo".into(), at: "ayer".into() }]);
    let plan = turn(&mut Junior::default(), spoke(), asked, t0());
    assert_eq!(plan.body, [BodyCommand::Notice(NOT_SAVED.into())]);
    assert!(plan.reminders.is_empty());
}

#[test]
fn the_context_shows_the_soonest_reminders() {
    assert_eq!(reminders::context(&[]), "Open reminders: none.");

    let reminders: Vec<Reminder> = (1..=MAX_IN_PROMPT as u64 + 5)
        .map(|id| Reminder { id, what: format!("cosa {id}"), at: at("2026-11-13 11:00") })
        .collect();
    let text = reminders::context(&reminders);
    assert!(text.starts_with("Open reminders:\n- #1 at Friday 2026-11-13 11:00: cosa 1"), "{text}");
    assert_eq!(text.matches("\n- #").count(), MAX_IN_PROMPT);
}

#[test]
fn late_reminders_say_how_late_they_are() {
    let laundry = Reminder { id: 1, what: "la ropa".into(), at: at("2026-11-12 18:51") };
    assert!(!due_note(std::slice::from_ref(&laundry), now()).contains("ago"));
    let note = due_note(std::slice::from_ref(&laundry), now() + TimeDelta::minutes(40));
    assert!(note.contains("- la ropa (it was due at 18:51, 40 minutes ago)"), "{note}");

    assert_eq!(fixed_sentence(&laundry), "Recordatorio: la ropa.");
}

#[test]
fn a_due_reminder_asks_the_model_with_how_late_it_is() {
    let laundry = Reminder { id: 1, what: "la ropa".into(), at: at("2026-11-12 18:51") };
    let mut junior = Junior::default();
    junior.set_open_reminders(vec![Reminder { id: 2, what: "el pelo".into(), at: at("2026-11-13 11:00") }]);

    let Step::AskModel(prompt) = junior.start_turn(Event::ReminderDue(vec![laundry.clone()]), t0()) else { panic!() };
    assert_eq!(prompt.ask, Ask::Reminders { note: due_note(&[laundry], t0().local) });
    // The model saw the time, then the open reminders.
    let offset = t0().local.format("%:z");
    assert_eq!(
        prompt.context,
        format!("Now: Thursday 2026-11-12 18:51 (UTC{offset}).\nOpen reminders:\n- #2 at Friday 2026-11-13 11:00: el pelo")
    );
}

#[test]
fn a_due_reminder_is_a_fixed_sentence_if_the_model_says_nothing_or_fails() {
    let laundry = Reminder { id: 1, what: "la ropa".into(), at: at("2026-11-12 18:51") };
    let due = || Event::ReminderDue(vec![laundry.clone()]);
    let fixed = [BodyCommand::Notice("Recordatorio: la ropa.".into())];
    let mut junior = Junior::default();

    let plan = turn(&mut junior, due(), reply([say("¡Oye, la ropa!")]), t0());
    assert_eq!(plan.body, [BodyCommand::Say("¡Oye, la ropa!".into())]);
    assert_eq!(plan.remember, Remember::SessionOnly);

    let only_an_emotion = reply([Intent::Emotion(junior_protocol::Emotion::Happy)]);
    let plan = turn(&mut junior, due(), only_an_emotion, t0());
    assert_eq!(plan.body, fixed);

    junior.start_turn(due(), t0());
    assert_eq!(junior.model_failed(t0()).body, fixed);
    junior.start_turn(spoke(), t0());
    assert_eq!(junior.model_failed(t0()).body, []);
}
