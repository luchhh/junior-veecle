use junior_core::{BodyCommand, Intent, Move, Reply, Sound};
use junior_protocol::Emotion;

#[test]
fn response_becomes_emotion_then_speech_then_actions() {
    let reply = Reply::from_response(
        r#"{"reminders":[],"say":"Ahí voy","emotion":"happy","actions":[
            {"type":"forward","value":1.5},
            {"type":"left","value":90},
            {"type":"happy_dance","value":0}
        ]}"#,
    )
    .unwrap();

    assert_eq!(
        reply.intents,
        [
            Intent::Emotion(Emotion::Happy),
            Intent::Say("Ahí voy".into()),
            Intent::Move(Move::Forward { secs: 1.5 }),
            Intent::Move(Move::Left { deg: 90.0 }),
            Intent::Move(Move::HappyDance),
        ]
    );
}

#[test]
fn empty_parts_produce_no_intents() {
    let reply = Reply::from_response(r#"{"reminders":[],"say":"  ","emotion":"none","actions":[]}"#).unwrap();
    assert!(reply.intents.is_empty(), "{reply:?}");
}

#[test]
fn unknown_action_is_an_error() {
    let args = r#"{"reminders":[],"say":"","emotion":"none","actions":[{"type":"fly","value":1}]}"#;
    assert!(Reply::from_response(args).is_err());
}

#[test]
fn be_quiet_comes_before_speech() {
    // "You can talk again": the reply must not be muted by the quiet it ends.
    let args = r#"{"reminders":[],"say":"¡Gracias!","emotion":"none","actions":[
        {"type":"forward","value":1},
        {"type":"be_quiet","value":0}
    ]}"#;
    let reply = Reply::from_response(args).unwrap();
    assert_eq!(
        reply.intents,
        [Intent::BeQuiet { minutes: 0.0 }, Intent::Say("¡Gracias!".into()), Intent::Move(Move::Forward { secs: 1.0 })]
    );
}

#[test]
fn reminders_and_cancels_come_last() {
    let args = r#"{"say":"Vale","emotion":"none","actions":[{"type":"cancel_reminder","value":3}],
        "reminders":[{"what":"recoger la ropa","at":"2026-11-12 20:51"}]}"#;
    let reply = Reply::from_response(args).unwrap();
    assert_eq!(
        reply.intents,
        [
            Intent::Say("Vale".into()),
            Intent::CancelReminder(3),
            Intent::Remind { what: "recoger la ropa".into(), at: "2026-11-12 20:51".into() },
        ]
    );
}

#[test]
fn without_the_rules_only_the_body_is_kept() {
    let args = r#"{"reminders":[{"what":"x","at":"2026-11-12 20:51"}],"say":"Hola","emotion":"love","actions":[
        {"type":"sleep","value":0},
        {"type":"look","value":0},
        {"type":"happy_birthday_giorgio","value":0}
    ]}"#;
    let body = Reply::from_response(args).unwrap().into_body();
    assert_eq!(
        body,
        [
            BodyCommand::Emotion(Emotion::Love),
            BodyCommand::Say("Hola".into()),
            BodyCommand::Play(Sound::HappyBirthdayGiorgio),
        ]
    );
}

#[test]
fn response_emotion_parses() {
    let reply = Reply::from_response(r#"{"reminders":[],"say":"","emotion":"surprised","actions":[]}"#).unwrap();
    assert_eq!(reply.intents, [Intent::Emotion(Emotion::Surprised)]);

    assert!(Reply::from_response(r#"{"reminders":[],"say":"","emotion":"bored","actions":[]}"#).is_err());
}
