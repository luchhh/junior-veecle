mod common;

use common::{heard, reply, say, spoke, t0, turn};
use junior_core::junior::{MAX_UNANSWERED_INITIATIVES, MIN_SPEECH_MS};
use junior_core::{Ask, BodyCommand, Event, Intent, Junior, Step, Then, Turn};
use junior_protocol::Emotion;

fn ask(step: Step) -> Ask {
    match step {
        Step::AskModel(prompt) => prompt.ask,
        other => panic!("{other:?}"),
    }
}

#[test]
fn noise_without_speech_never_reaches_the_model() {
    let mut junior = Junior::default();
    assert_eq!(junior.start_turn(Event::UserSpoke { speech_ms: Some(MIN_SPEECH_MS - 1) }, t0()), Step::Nothing);
    assert_eq!(ask(junior.start_turn(Event::UserSpoke { speech_ms: Some(MIN_SPEECH_MS) }, t0())), Ask::Audio);
    // Better a reply to noise than a deaf robot.
    assert_eq!(ask(junior.start_turn(Event::UserSpoke { speech_ms: None }, t0())), Ask::Audio);
}

#[test]
fn asleep_only_the_wake_up_phrase_is_checked() {
    let mut junior = Junior::default();
    let plan = turn(&mut junior, spoke(), reply([say("buenas noches"), Intent::Sleep]), t0());
    // This turn still runs, then Junior sleeps.
    assert_eq!(plan.body, [BodyCommand::Say("buenas noches".into())]);
    assert_eq!(plan.then, Then::Sleep);
    assert!(junior.is_asleep());

    assert_eq!(junior.start_turn(spoke(), t0()), Step::CheckWakePhrase);
    assert_eq!(junior.start_turn(heard("algo privado", -0.3), t0()), Step::Nothing);
    assert!(junior.is_asleep());

    // The phrase, but the model wasn't sure: likely made up from its prompt.
    assert_eq!(junior.start_turn(heard("Junior, despierta.", -0.75), t0()), Step::HeardWakePhrase(None));
    assert!(junior.is_asleep());

    let step = junior.start_turn(heard("Júnior, despierta.", -0.4), t0());
    assert_eq!(step, Step::HeardWakePhrase(Some(vec![BodyCommand::Emotion(Emotion::Happy)].into())));
    assert!(!junior.is_asleep());
}

#[test]
fn initiatives_stop_when_nobody_answers_until_someone_talks() {
    let mut junior = Junior::default();
    let idle = || Event::NobodyTalked { minutes: 25, roll: 0 };
    for _ in 0..MAX_UNANSWERED_INITIATIVES {
        assert!(matches!(ask(junior.start_turn(idle(), t0())), Ask::Initiative { idle_minutes: 25, .. }));
        junior.finish_turn(reply([say("hola")]), t0());
    }
    assert_eq!(junior.start_turn(idle(), t0()), Step::Nothing);

    // Noise is not someone talking.
    junior.start_turn(Event::UserSpoke { speech_ms: Some(0) }, t0());
    assert_eq!(junior.start_turn(idle(), t0()), Step::Nothing);

    turn(&mut junior, spoke(), reply([say("vale")]), t0());
    assert!(matches!(ask(junior.start_turn(idle(), t0())), Ask::Initiative { idle_minutes: 25, .. }));
}

#[test]
fn the_session_has_the_voice_turns_and_what_junior_said_on_its_own() {
    let mut junior = Junior::default();

    turn(&mut junior, spoke(), reply([say("junior 1")]), t0());
    let user_turn = Turn { user: Some("user 1".into()), junior: Some("junior 1".into()) };
    assert_eq!(junior.add_transcript(Some("user 1".into()), t0()), Some(user_turn.clone()));

    // What Junior says on its own goes into the session too.
    turn(&mut junior, Event::NobodyTalked { minutes: 25, roll: 0 }, reply([say("idle 25")]), t0());
    // Nothing said, nothing kept.
    turn(&mut junior, Event::PhotoTaken, reply([Intent::Emotion(Emotion::Love)]), t0());

    // A voice turn without words on either side is not kept.
    turn(&mut junior, spoke(), reply([]), t0());
    assert_eq!(junior.add_transcript(None, t0()), None);

    let Step::AskModel(prompt) = junior.start_turn(spoke(), t0()) else { panic!() };
    assert_eq!(prompt.history, [user_turn, Turn { user: None, junior: Some("idle 25".into()) }]);
}

#[test]
fn a_failed_voice_turn_is_not_kept() {
    let mut junior = Junior::default();
    junior.start_turn(spoke(), t0());
    assert_eq!(junior.model_failed(t0()), Default::default());

    let Step::AskModel(prompt) = junior.start_turn(spoke(), t0()) else { panic!() };
    assert!(prompt.history.is_empty());
}
