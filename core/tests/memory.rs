mod common;

use common::*;
use junior_core::{Event, Junior, Note, Now, Step, Turn};

fn note(now: Now, minutes_ago: i64, n: u32) -> Note {
    Note {
        at: now.local - chrono::TimeDelta::minutes(minutes_ago),
        user: Some(format!("user {n}")),
        junior: Some(format!("junior {n}")),
    }
}

fn history(junior: &mut Junior, now: Now) -> Vec<Turn> {
    let Step::AskModel(prompt) = junior.start_turn(spoke(), now) else { panic!() };
    prompt.history
}

#[test]
fn every_turn_of_the_session_becomes_a_note() {
    let mut junior = Junior::default();
    turn(&mut junior, spoke(), reply([say("junior 1")]), t0());
    junior.add_transcript(Some("user 1".into()), t0());
    turn(&mut junior, Event::NobodyTalked { minutes: 25, roll: 0 }, reply([say("idle 25")]), after(t0(), 30));

    assert_eq!(
        junior.take_notes(),
        [
            Note { at: t0().local, user: Some("user 1".into()), junior: Some("junior 1".into()) },
            Note { at: after(t0(), 30).local, user: None, junior: Some("idle 25".into()) },
        ]
    );
    // Taken once.
    assert_eq!(junior.take_notes(), []);
}

#[test]
fn a_restart_brings_back_the_last_hour() {
    let now = after(t0(), 120);
    let mut junior = Junior::default();
    junior.restore_session(&[note(now, 61, 1), note(now, 59, 2), note(now, 1, 3)], now);

    let history = history(&mut junior, now);
    assert_eq!(history, [note(now, 0, 2).turn(), note(now, 0, 3).turn()]);
    // Restored turns are already in the notes.
    assert_eq!(junior.take_notes(), []);
}

use chrono::NaiveDate;
use junior_core::memory::{self, Current, DiaryLine, Lists};
use junior_core::tidy;

fn day(text: &str) -> NaiveDate {
    NaiveDate::parse_from_str(text, "%Y-%m-%d").unwrap()
}

fn lists() -> Lists {
    Lists {
        facts: vec!["Marta tiene 35 años.".into(), "Marta prefiere el té al café.".into()],
        these_days: vec![
            Current { what: "12 nov: Marta pintó la cocina y estaba cansada.".into(), until: day("2026-11-12") },
            Current { what: "10 nov: Marta tenía una entrevista de trabajo; estaba nerviosa.".into(), until: day("2026-11-11") },
        ],
    }
}

#[test]
fn the_prompt_has_the_facts_and_what_has_not_ended() {
    let mut junior = Junior::default();
    junior.set_memory(lists());
    let Step::AskModel(prompt) = junior.start_turn(spoke(), t0()) else { panic!() };
    assert_eq!(
        prompt.memory,
        "Who they are:\n- Marta tiene 35 años.\n- Marta prefiere el té al café.\n\n\
         These days:\n- 12 nov: Marta pintó la cocina y estaba cansada."
    );

    // Tomorrow, today's line is gone; without anything, there is no memory at all.
    let tomorrow = t0().local.date_naive().succ_opt().unwrap();
    assert!(!memory::context(&lists(), tomorrow).contains("These days"));
    assert_eq!(memory::context(&Lists::default(), tomorrow), "");
}

#[test]
fn ended_lines_expire() {
    let mut lists = lists();
    let ended = lists.expire(day("2026-11-12"));
    assert_eq!(ended.len(), 1);
    assert_eq!(lists.these_days.len(), 1);
}

#[test]
fn a_conversation_is_tidied_up_when_it_ends_or_before_it_leaves_the_session() {
    assert_eq!(memory::tidy_at(&[]), None);

    // A short conversation: 25 minutes after its last turn.
    let short = [note(t0(), 10, 1), note(t0(), 5, 2)];
    assert_eq!(memory::tidy_at(&short), Some(t0().local - chrono::TimeDelta::minutes(5) + memory::CONVERSATION_ENDED));

    // A long one: its start is tidied up at 45 minutes, while it goes on.
    let long = [note(t0(), 40, 1), note(t0(), 1, 2)];
    assert_eq!(
        memory::tidy_at(&long),
        Some(t0().local - chrono::TimeDelta::minutes(40) + memory::BEFORE_IT_LEAVES_THE_SESSION)
    );
}

#[test]
fn what_junior_says_on_its_own_does_not_move_the_tidy_up() {
    let junior_only = |minutes_ago, n| Note { user: None, ..note(t0(), minutes_ago, n) };

    // An initiative 20 minutes after the conversation doesn't keep it going.
    let with_initiative = [note(t0(), 30, 1), note(t0(), 25, 2), junior_only(5, 3)];
    assert_eq!(
        memory::tidy_at(&with_initiative),
        Some(t0().local - chrono::TimeDelta::minutes(25) + memory::CONVERSATION_ENDED)
    );

    // Alone, it waits for the next conversation.
    assert_eq!(memory::tidy_at(&[junior_only(30, 1), junior_only(5, 2)]), None);
    let next = [junior_only(30, 1), note(t0(), 5, 2)];
    assert_eq!(memory::tidy_at(&next), Some(t0().local - chrono::TimeDelta::minutes(5) + memory::CONVERSATION_ENDED));
}

#[test]
fn after_a_few_failures_in_a_row_the_tidy_up_waits_for_a_new_note() {
    let mut schedule = memory::TidySchedule::default();
    let now = t0().local;
    assert_eq!(schedule.next(&[], now), None);

    // At startup, what was left at once.
    let notes = [note(t0(), 40, 1)];
    assert_eq!(schedule.next(&notes, now), Some(now));

    // After a failure, not before RETRY_AFTER.
    assert!(!schedule.failed(now));
    assert_eq!(schedule.next(&notes, now), Some(now + memory::RETRY_AFTER));
    assert!(!schedule.failed(now));
    assert!(schedule.failed(now));
    assert_eq!(schedule.next(&notes, now), None);

    // A new note: one more try, then it gives up again.
    schedule.new_note();
    assert!(schedule.next(&notes, now).is_some());
    assert!(schedule.failed(now));
    assert_eq!(schedule.next(&notes, now), None);

    // Once it works, the usual times.
    schedule.new_note();
    schedule.succeeded();
    assert_eq!(schedule.next(&notes, now), memory::tidy_at(&notes));
}

#[test]
fn the_tidy_up_input_has_the_lists_and_the_notes() {
    let notes = [Note { at: t0().local, user: Some("le voy a escribir esta noche".into()), junior: None }];
    let input = tidy::input(&lists(), &notes, t0().local);
    assert!(input.starts_with("Now: Thursday 2026-11-12 18:51"), "{input}");
    assert!(input.contains("- Marta tiene 35 años.\n"), "{input}");
    assert!(input.contains("- [until 2026-11-12] 12 nov: Marta pintó"), "{input}");
    assert!(input.ends_with("[2026-11-12 18:51] Persona: le voy a escribir esta noche\n"), "{input}");
}

#[test]
fn the_tidy_up_answer_is_checked() {
    let answer = r#"{
        "facts": ["Marta tiene 35 años.", " ", "Marta tiene 35 años.", "Marta trabaja en una panadería."],
        "these_days": [
            { "what": "12 nov: Marta está cansada.", "until": "2026-11-12" },
            { "what": "1 nov: algo viejo.", "until": "2026-11-11" },
            { "what": "Sin fecha.", "until": "pronto" }
        ],
        "diary": [
            { "date": "2026-11-12", "what": "Marta y Junior jugaron al escondite." },
            { "date": "2026-11-13", "what": "Del futuro." }
        ]
    }"#;
    let tidied = tidy::check(answer, &lists(), t0().local).unwrap();
    assert_eq!(tidied.lists.facts, ["Marta tiene 35 años.", "Marta trabaja en una panadería."]);
    assert_eq!(tidied.lists.these_days, [Current { what: "12 nov: Marta está cansada.".into(), until: day("2026-11-12") }]);
    assert_eq!(
        tidied.diary,
        [DiaryLine { date: day("2026-11-12"), what: "Marta y Junior jugaron al escondite.".into() }]
    );
    assert_eq!(tidied.diary[0].to_string(), "2026-11-12: Marta y Junior jugaron al escondite.");

    assert!(tidy::check("not json", &lists(), t0().local).is_err());
}

#[test]
fn a_tidy_up_that_drops_most_facts_is_rejected() {
    let before = Lists { facts: (1..=8).map(|n| format!("hecho {n}")).collect(), these_days: vec![] };
    let answer = r#"{ "facts": ["hecho 1", "hecho 2", "hecho 3"], "these_days": [], "diary": [] }"#;
    assert!(tidy::check(answer, &before, t0().local).is_err());

    let answer = r#"{ "facts": ["hecho 1", "hecho 2", "hecho 3", "hecho 4"], "these_days": [], "diary": [] }"#;
    assert!(tidy::check(answer, &before, t0().local).is_ok());
}

#[test]
fn the_log_shows_what_changed() {
    let before = lists();
    let mut after = lists();
    after.facts[0] = "Marta tiene 36 años.".into();
    after.these_days.remove(1);
    assert_eq!(
        tidy::diff(&before, &after),
        [
            "- quién soy: Marta tiene 35 años.",
            "+ quién soy: Marta tiene 36 años.",
            "- estos días: 10 nov: Marta tenía una entrevista de trabajo; estaba nerviosa. (hasta 2026-11-11)",
        ]
    );
}
