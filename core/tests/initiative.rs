mod common;

use chrono::TimeDelta;
use common::*;
use junior_core::initiative::{Initiatives, PROMPT, When};
use junior_core::memory::{Current, Lists};
use junior_core::{Ask, Event, Junior, Step};

const SMALL: &str = "# Initiative

Nobody talked for {minutes} minutes.

## gesture
weight: 3

Show an emotion.

## these days
weight: 1
when: these_days

Ask about these days.
";

fn initiatives() -> Initiatives {
    Initiatives::parse(SMALL).unwrap()
}

/// Draws with every roll in `0..n`, and returns the names.
fn draws(initiatives: &Initiatives, holds: impl Fn(When) -> bool + Copy, last: Option<&str>, n: u64) -> Vec<String> {
    (0..n).map(|roll| initiatives.pick(holds, last, roll).unwrap().name.clone()).collect()
}

#[test]
fn the_prompt_has_kinds_with_weights_texts_and_known_conditions() {
    let initiatives = Initiatives::parse(PROMPT).unwrap();
    assert!(initiatives.opening.contains("{minutes}"), "{}", initiatives.opening);
    assert!(initiatives.kinds.len() >= 5);
    assert!(initiatives.kinds.iter().any(|k| k.when.is_none()), "some kind must always be possible");
    for kind in &initiatives.kinds {
        assert!(!kind.text.contains("weight:") && !kind.text.contains("when:"), "{kind:?}");
    }
}

#[test]
fn a_kind_without_weight_or_with_an_unknown_condition_is_an_error() {
    assert!(Initiatives::parse("# I\n\nopening\n\n## a\n\ntext\n").is_err());
    assert!(Initiatives::parse("# I\n\nopening\n\n## a\nweight: 1\nwhen: sunny\n\ntext\n").is_err());
    assert!(Initiatives::parse("# I\n\nopening\n\n## a\nweight: 1\n").is_err());
}

#[test]
fn kinds_are_drawn_by_weight_among_those_whose_condition_holds() {
    let initiatives = initiatives();
    // Without "estos días", only the gesture.
    assert_eq!(draws(&initiatives, |_| false, None, 4), ["gesture"; 4]);
    // With them, 3 to 1.
    assert_eq!(draws(&initiatives, |_| true, None, 4), ["gesture", "gesture", "gesture", "these days"]);
}

#[test]
fn the_last_kind_is_not_drawn_again_unless_it_is_the_only_one() {
    let initiatives = initiatives();
    assert_eq!(draws(&initiatives, |_| true, Some("gesture"), 4), ["these days"; 4]);
    assert_eq!(draws(&initiatives, |_| false, Some("gesture"), 2), ["gesture"; 2]);
}

#[test]
fn the_note_has_the_opening_and_the_kind() {
    let initiatives = initiatives();
    let kind = initiatives.pick(|_| false, None, 0);
    assert_eq!(initiatives.note(25, kind), "Nobody talked for 25 minutes.\n\nShow an emotion.");
}

#[test]
fn the_conditions_look_at_the_memory_and_the_calendar() {
    let now = t0().local;
    let today = now.date_naive();
    let line = |what: &str| Current { what: what.into(), until: today };
    let lists = |lines: Vec<Current>| Lists { facts: vec![], these_days: lines };

    assert!(!When::TheseDays.holds(&Lists::default(), None, now));
    let older = lists(vec![line("10 nov: Marta tenía una entrevista.")]);
    assert!(When::TheseDays.holds(&older, None, now));
    assert!(!When::Today.holds(&older, None, now));
    assert!(When::Today.holds(&lists(vec![line("12 nov, 10:00: Marta pintó la cocina.")]), None, now));
    // An ended line doesn't count.
    let ended = lists(vec![Current { what: "12 nov: algo.".into(), until: today.pred_opt().unwrap() }]);
    assert!(!When::TheseDays.holds(&ended, None, now));

    // In the hour after a meeting, not during it nor later.
    let daily = [meeting("Daily", "2026-11-12 19:00", "2026-11-12 19:30")];
    let ended = |minutes| When::MeetingEnded.holds(&Lists::default(), Some(&daily), at("2026-11-12 19:30") + TimeDelta::minutes(minutes));
    assert!(!ended(-15));
    assert!(ended(0) && ended(59));
    assert!(!ended(60));
}

#[test]
fn two_initiatives_in_a_row_are_of_different_kinds() {
    let mut junior = Junior::default();
    let mut kinds = vec![];
    for roll in [0, 0] {
        let Step::AskModel(prompt) = junior.start_turn(Event::NobodyTalked { minutes: 25, roll }, t0()) else { panic!() };
        let Ask::Initiative { kind, note, .. } = prompt.ask else { panic!("{:?}", prompt.ask) };
        assert!(note.starts_with("Nobody has talked to you for 25 minutes."), "{note}");
        kinds.push(kind.unwrap());
        junior.finish_turn(reply([say("hola")]), t0());
    }
    assert_ne!(kinds[0], kinds[1]);
}
