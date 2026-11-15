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
    turn(&mut junior, Event::NobodyTalked { minutes: 25 }, reply([say("idle 25")]), after(t0(), 30));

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
