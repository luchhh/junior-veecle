use std::sync::{Arc, Mutex};
use std::time::Instant;

use junior_veecle::actors::audio_llm::AudioLlmActor;
use junior_protocol::Emotion;
use junior_veecle::camera::NO_PERMISSION;
use junior_veecle::llm_client::{
    AudioPrompt, AudioToText, Camera, ClientError, MemoryClient, Turn, LocalListener,
};
use junior_veecle::types::{
    AudioChunk, BodyTaken, CommandSequence, Initiative, Quiet, Reminder, ReminderChange, ReminderDue,
    Reminders, RobotCommand, Sleeping, Thinking,
};
use veecle_os::runtime::{Reader, Writer};

/// What the actor handed to the client, so the test can check it afterwards.
#[derive(Default)]
struct Calls {
    /// (history, memories) for each `ask`.
    asks: Vec<(Vec<Turn>, Vec<String>)>,
    added: Vec<Turn>,
    /// Chunk numbers sent to the cloud model, and to the local wake listener.
    asked_chunks: Vec<usize>,
    local_chunks: Vec<usize>,
    /// Chunk numbers checked for speech.
    speech_checks: Vec<usize>,
    /// (idle minutes, history) for each initiative sent to the model.
    initiatives: Vec<(u64, Vec<Turn>)>,
    /// The situation of each request, and the note of each reminder sent to the model.
    situations: Vec<String>,
    remind_notes: Vec<String>,
    /// Photos taken, and (photo, what Junior said) for each one kept for audit.
    captures: usize,
    recorded: Vec<(Vec<u8>, Option<String>)>,
}

/// A chunk's length stands for its number n: the transcript is "user n" and Junior answers
/// "junior n", also going to sleep if n is `sleep_on`. Locally, chunk `WAKE_CHUNK` is the
/// wake-up phrase, and chunk `NOISE_CHUNK` has no speech. Chunk `REMIND_CHUNK` asks for a
/// reminder two hours from now and cancels #2. Chunk `LOOK_CHUNK` also asks to look, and chunk
/// `ALLOW_CHUNK` allows the camera for 10 minutes. Every added turn is remembered as a "fact".
/// With `remind_fails`, the model can't say reminders.
struct MockClient {
    calls: Arc<Mutex<Calls>>,
    sleep_on: Option<usize>,
    remind_fails: bool,
}

const WAKE_CHUNK: u64 = 11;
const NOISE_CHUNK: u64 = 7;
const REMIND_CHUNK: u64 = 4;
const LOOK_CHUNK: u64 = 5;
const ALLOW_CHUNK: u64 = 6;
const PHOTO: [u8; 3] = [0xff, 0xd8, 0xff];

/// A valid reminder time: two hours from now, as the model writes it.
fn remind_at() -> String {
    (chrono::Local::now() + chrono::TimeDelta::hours(2)).format("%Y-%m-%d %H:%M").to_string()
}

impl AudioPrompt for MockClient {
    fn ask(
        &self,
        samples: &[f32],
        _sample_rate: u32,
        history: &[Turn],
        memories: &[String],
        situation: &str,
    ) -> impl std::future::Future<Output = Result<Vec<RobotCommand>, ClientError>> + Send {
        let mut calls = self.calls.lock().unwrap();
        calls.asks.push((history.to_vec(), memories.to_vec()));
        calls.situations.push(situation.to_owned());
        calls.asked_chunks.push(samples.len());
        let n = samples.len();
        let mut commands = vec![RobotCommand::Speak { body: format!("junior {n}") }];
        if self.sleep_on == Some(n) {
            commands.push(RobotCommand::Sleep);
        }
        if n as u64 == LOOK_CHUNK {
            commands.push(RobotCommand::Look);
        }
        if n as u64 == ALLOW_CHUNK {
            commands.push(RobotCommand::AllowCamera { minutes: 10.0 });
        }
        if n as u64 == REMIND_CHUNK {
            commands.push(RobotCommand::CancelReminder { id: 2 });
            commands.push(RobotCommand::Remind { what: "la ropa".into(), at: remind_at() });
        }
        async move { Ok(commands) }
    }

    fn initiate(
        &self,
        idle_minutes: u64,
        history: &[Turn],
        _memories: &[String],
        _situation: &str,
    ) -> impl std::future::Future<Output = Result<Vec<RobotCommand>, ClientError>> + Send {
        self.calls.lock().unwrap().initiatives.push((idle_minutes, history.to_vec()));
        // Also tries to add a reminder on its own: it must be dropped.
        let commands = vec![
            RobotCommand::Speak { body: format!("idle {idle_minutes}") },
            RobotCommand::Remind { what: "nada".into(), at: remind_at() },
        ];
        async move { Ok(commands) }
    }

    fn remind(
        &self,
        note: &str,
        _history: &[Turn],
        _memories: &[String],
        _situation: &str,
    ) -> impl std::future::Future<Output = Result<Vec<RobotCommand>, ClientError>> + Send {
        self.calls.lock().unwrap().remind_notes.push(note.to_owned());
        let result = if self.remind_fails {
            Err("offline".into())
        } else {
            Ok(vec![RobotCommand::Speak { body: "¡Oye, la ropa!".into() }])
        };
        async move { result }
    }

    fn look(
        &self,
        jpeg: &[u8],
        _history: &[Turn],
        _memories: &[String],
        _situation: &str,
    ) -> impl std::future::Future<Output = Result<Vec<RobotCommand>, ClientError>> + Send {
        // A reaction that also tries to look again, allow the camera and set a reminder:
        // all must be ignored.
        let commands = vec![
            RobotCommand::Speak { body: format!("I see {} bytes", jpeg.len()) },
            RobotCommand::Look,
            RobotCommand::AllowCamera { minutes: 60.0 },
            RobotCommand::Remind { what: "mirar".into(), at: remind_at() },
        ];
        async move { Ok(commands) }
    }
}

impl Camera for MockClient {
    fn capture(&self) -> impl std::future::Future<Output = Result<Vec<u8>, ClientError>> + Send {
        self.calls.lock().unwrap().captures += 1;
        async { Ok(PHOTO.to_vec()) }
    }

    fn record(
        &self,
        jpeg: &[u8],
        said: Option<&str>,
    ) -> impl std::future::Future<Output = Result<(), ClientError>> + Send {
        self.calls.lock().unwrap().recorded.push((jpeg.to_vec(), said.map(str::to_owned)));
        async { Ok(()) }
    }
}

impl AudioToText for MockClient {
    fn transcribe(
        &self,
        samples: &[f32],
        _sample_rate: u32,
    ) -> impl std::future::Future<Output = Result<String, ClientError>> + Send {
        let n = samples.len();
        async move { Ok(format!("user {n}")) }
    }
}

impl LocalListener for MockClient {
    fn transcribe_locally(
        &self,
        samples: &[f32],
        _sample_rate: u32,
    ) -> impl std::future::Future<Output = Result<String, ClientError>> + Send {
        self.calls.lock().unwrap().local_chunks.push(samples.len());
        let text = if samples.len() as u64 == WAKE_CHUNK { "Júnior, despierta." } else { "algo privado" };
        async move { Ok(text.to_string()) }
    }

    fn speech_ms(
        &self,
        samples: &[f32],
        _sample_rate: u32,
    ) -> impl std::future::Future<Output = Result<u64, ClientError>> + Send {
        self.calls.lock().unwrap().speech_checks.push(samples.len());
        let ms = if samples.len() as u64 == NOISE_CHUNK { 0 } else { 1000 };
        async move { Ok(ms) }
    }
}

impl MemoryClient for MockClient {
    fn recent(
        &self,
        _limit: usize,
    ) -> impl std::future::Future<Output = Result<Vec<String>, ClientError>> + Send {
        let facts = self.calls.lock().unwrap().added.iter().filter_map(|t| t.user.clone()).collect();
        async move { Ok(facts) }
    }

    fn add(
        &self,
        turn: &Turn,
    ) -> impl std::future::Future<Output = Result<(), ClientError>> + Send {
        self.calls.lock().unwrap().added.push(turn.clone());
        async { Ok(()) }
    }
}

fn chunk(seq: u64) -> AudioChunk {
    AudioChunk { samples: vec![0.0; seq as usize], sample_rate: 16_000, seq }
}

/// Takes the next command sequence like the executor does: reads it and reports its `seq`.
async fn take(
    commands_in: &mut Reader<'_, CommandSequence>,
    taken_out: &mut Writer<'_, BodyTaken>,
) -> CommandSequence {
    let sequence = commands_in.wait_for_update().await.read_cloned().unwrap();
    taken_out.write(BodyTaken { seq: sequence.seq }).await;
    sequence
}

/// What Junior says in a sequence, in its own voice.
fn said(sequence: &CommandSequence) -> Vec<&str> {
    sequence
        .commands
        .iter()
        .filter_map(|c| match c {
            RobotCommand::Speak { body } => Some(body.as_str()),
            _ => None,
        })
        .collect()
}

fn turn(n: u32) -> Turn {
    Turn { user: Some(format!("user {n}")), junior: Some(format!("junior {n}")) }
}

#[test]
fn audio_llm_remembers_the_transcript_and_the_reply() {
    let calls = Arc::new(Mutex::new(Calls::default()));
    let mock = MockClient { calls: calls.clone(), sleep_on: None, remind_fails: false };

    veecle_os_test::block_on_future(veecle_os_test::execute! {
        store: [AudioChunk, CommandSequence, BodyTaken, Thinking, Sleeping, Initiative, Reminders, ReminderDue, ReminderChange, Quiet],

        actors: [
            AudioLlmActor<MockClient>: mock,
        ],

        validation: async |
            mut audio_out: Writer<'a, AudioChunk>,
            mut commands_in: Reader<'a, CommandSequence>,
            mut taken_out: Writer<'a, BodyTaken>,
            mut _thinking: Reader<'a, Thinking>,
            mut _sleeping: Reader<'a, Sleeping>,
            mut _initiative: Writer<'a, Initiative>,
            mut _reminders: Writer<'a, Reminders>,
            mut _due: Writer<'a, ReminderDue>,
            mut _changes: Reader<'a, ReminderChange>,
            mut _quiet: Writer<'a, Quiet>,
        | {
            // A third turn makes sure the first two were stored: the actor stores a turn before reading the next chunk.
            for seq in 1..=3 {
                audio_out.write(chunk(seq)).await;
                let sequence = take(&mut commands_in, &mut taken_out).await;
                assert!(
                    matches!(sequence.commands.as_slice(), [RobotCommand::Speak { body }] if *body == format!("junior {seq}")),
                    "unexpected commands: {:?}",
                    sequence.commands
                );
            }
        },
    });

    let calls = calls.lock().unwrap();
    assert_eq!(calls.added[..2], [turn(1), turn(2)]);
    // The second request carries the first turn, both as conversation history and as a memory.
    assert_eq!(calls.asks[0], (vec![], vec![]));
    assert_eq!(calls.asks[1], (vec![turn(1)], vec!["user 1".to_string()]));
    assert_eq!(calls.asks[2].0, vec![turn(1), turn(2)]);
}

#[test]
fn asleep_only_listens_locally_until_the_wake_up_phrase() {
    let calls = Arc::new(Mutex::new(Calls::default()));
    let mock = MockClient { calls: calls.clone(), sleep_on: Some(1), remind_fails: false };

    veecle_os_test::block_on_future(veecle_os_test::execute! {
        store: [AudioChunk, CommandSequence, BodyTaken, Thinking, Sleeping, Initiative, Reminders, ReminderDue, ReminderChange, Quiet],

        actors: [
            AudioLlmActor<MockClient>: mock,
        ],

        validation: async |
            mut audio_out: Writer<'a, AudioChunk>,
            mut commands_in: Reader<'a, CommandSequence>,
            mut taken_out: Writer<'a, BodyTaken>,
            mut _thinking: Reader<'a, Thinking>,
            mut sleeping_in: Reader<'a, Sleeping>,
            mut _initiative: Writer<'a, Initiative>,
            mut _reminders: Writer<'a, Reminders>,
            mut _due: Writer<'a, ReminderDue>,
            mut _changes: Reader<'a, ReminderChange>,
            mut _quiet: Writer<'a, Quiet>,
        | {
            // "Go to sleep": this turn still runs, then Junior sleeps.
            audio_out.write(chunk(1)).await;
            let sequence = take(&mut commands_in, &mut taken_out).await;
            assert!(matches!(sequence.commands.as_slice(), [RobotCommand::Speak { .. }, RobotCommand::Sleep]));
            assert_eq!(sleeping_in.wait_for_update().await.read_cloned(), Some(Sleeping { active: true }));

            // The wake-up phrase is heard locally: a happy face, then awake again.
            audio_out.write(chunk(WAKE_CHUNK)).await;
            let sequence = take(&mut commands_in, &mut taken_out).await;
            assert!(
                matches!(sequence.commands.as_slice(), [RobotCommand::SetEmotion { emotion: Emotion::Happy }]),
                "{:?}",
                sequence.commands
            );
            assert_eq!(sleeping_in.wait_for_update().await.read_cloned(), Some(Sleeping { active: false }));

            audio_out.write(chunk(2)).await;
            let sequence = take(&mut commands_in, &mut taken_out).await;
            assert!(matches!(sequence.commands.as_slice(), [RobotCommand::Speak { body }] if body == "junior 2"));
        },
    });

    let calls = calls.lock().unwrap();
    // The chunk heard while asleep never reached the cloud model or the memory.
    assert_eq!(calls.asked_chunks, [1, 2]);
    assert_eq!(calls.local_chunks, [WAKE_CHUNK as usize]);
    assert!(calls.added.iter().all(|t| t.user.as_deref() != Some("user 11")), "{:?}", calls.added);
}

#[test]
fn noise_without_speech_never_reaches_the_model() {
    let calls = Arc::new(Mutex::new(Calls::default()));
    let mock = MockClient { calls: calls.clone(), sleep_on: None, remind_fails: false };

    veecle_os_test::block_on_future(veecle_os_test::execute! {
        store: [AudioChunk, CommandSequence, BodyTaken, Thinking, Sleeping, Initiative, Reminders, ReminderDue, ReminderChange, Quiet],

        actors: [
            AudioLlmActor<MockClient>: mock,
        ],

        validation: async |
            mut audio_out: Writer<'a, AudioChunk>,
            mut commands_in: Reader<'a, CommandSequence>,
            mut taken_out: Writer<'a, BodyTaken>,
            mut _thinking: Reader<'a, Thinking>,
            mut _sleeping: Reader<'a, Sleeping>,
            mut _initiative: Writer<'a, Initiative>,
            mut _reminders: Writer<'a, Reminders>,
            mut _due: Writer<'a, ReminderDue>,
            mut _changes: Reader<'a, ReminderChange>,
            mut _quiet: Writer<'a, Quiet>,
        | {
            audio_out.write(chunk(1)).await;
            assert_eq!(said(&take(&mut commands_in, &mut taken_out).await), ["junior 1"]);

            // The noise gets no reply: the next commands are for chunk 2.
            audio_out.write(chunk(NOISE_CHUNK)).await;
            audio_out.write(chunk(2)).await;
            assert_eq!(said(&take(&mut commands_in, &mut taken_out).await), ["junior 2"]);
        },
    });

    let calls = calls.lock().unwrap();
    assert_eq!(calls.speech_checks, [1, NOISE_CHUNK as usize, 2]);
    assert_eq!(calls.asked_chunks, [1, 2]);
    assert!(calls.added.iter().all(|t| t.user.as_deref() != Some("user 7")), "{:?}", calls.added);
}

#[test]
fn initiatives_stop_when_nobody_answers_until_someone_talks() {
    let calls = Arc::new(Mutex::new(Calls::default()));
    let mock = MockClient { calls: calls.clone(), sleep_on: None, remind_fails: false };

    veecle_os_test::block_on_future(veecle_os_test::execute! {
        store: [AudioChunk, CommandSequence, BodyTaken, Thinking, Sleeping, Initiative, Reminders, ReminderDue, ReminderChange, Quiet],

        actors: [
            AudioLlmActor<MockClient>: mock,
        ],

        validation: async |
            mut audio_out: Writer<'a, AudioChunk>,
            mut commands_in: Reader<'a, CommandSequence>,
            mut taken_out: Writer<'a, BodyTaken>,
            mut _thinking: Reader<'a, Thinking>,
            mut _sleeping: Reader<'a, Sleeping>,
            mut initiative_out: Writer<'a, Initiative>,
            mut _reminders: Writer<'a, Reminders>,
            mut _due: Writer<'a, ReminderDue>,
            mut _changes: Reader<'a, ReminderChange>,
            mut _quiet: Writer<'a, Quiet>,
        | {
            audio_out.write(chunk(1)).await;
            assert_eq!(said(&take(&mut commands_in, &mut taken_out).await), ["junior 1"]);

            // Two initiatives nobody answers: Junior speaks up both times.
            for seq in [101, 102] {
                initiative_out.write(Initiative { idle_minutes: 25, seq }).await;
                assert_eq!(said(&take(&mut commands_in, &mut taken_out).await), ["idle 25"]);
            }

            // The third is skipped: the next commands answer chunk 2.
            initiative_out.write(Initiative { idle_minutes: 50, seq: 103 }).await;
            audio_out.write(chunk(2)).await;
            assert_eq!(said(&take(&mut commands_in, &mut taken_out).await), ["junior 2"]);

            // Someone talked, so Junior may take the initiative again.
            initiative_out.write(Initiative { idle_minutes: 30, seq: 104 }).await;
            assert_eq!(said(&take(&mut commands_in, &mut taken_out).await), ["idle 30"]);
        },
    });

    let calls = calls.lock().unwrap();
    let idle: Vec<u64> = calls.initiatives.iter().map(|(minutes, _)| *minutes).collect();
    assert_eq!(idle, [25, 25, 30]);
    // Initiative turns are in the session, so the model knows what Junior said on its own...
    let junior_only = Turn { user: None, junior: Some("idle 25".to_string()) };
    assert_eq!(calls.asks[1].0, vec![turn(1), junior_only.clone(), junior_only]);
    // ...but not in long-term memory: they have nothing from the user.
    assert!(calls.added.iter().all(|t| t.user.is_some()), "{:?}", calls.added);
}

fn reminder(id: u64, what: &str) -> Reminder {
    Reminder { id, what: what.into(), at: chrono::Local::now() }
}

#[test]
fn reminders_from_a_voice_turn_go_to_the_reminder_actor() {
    let calls = Arc::new(Mutex::new(Calls::default()));
    let mock = MockClient { calls: calls.clone(), sleep_on: None, remind_fails: false };

    veecle_os_test::block_on_future(veecle_os_test::execute! {
        store: [AudioChunk, CommandSequence, BodyTaken, Thinking, Sleeping, Initiative, Reminders, ReminderDue, ReminderChange, Quiet],

        actors: [
            AudioLlmActor<MockClient>: mock,
        ],

        validation: async |
            mut audio_out: Writer<'a, AudioChunk>,
            mut commands_in: Reader<'a, CommandSequence>,
            mut taken_out: Writer<'a, BodyTaken>,
            mut _thinking: Reader<'a, Thinking>,
            mut _sleeping: Reader<'a, Sleeping>,
            mut _initiative: Writer<'a, Initiative>,
            mut reminders_out: Writer<'a, Reminders>,
            mut _due: Writer<'a, ReminderDue>,
            mut changes_in: Reader<'a, ReminderChange>,
            mut _quiet: Writer<'a, Quiet>,
        | {
            reminders_out.write(Reminders { list: vec![reminder(2, "el pelo")] }).await;
            audio_out.write(chunk(REMIND_CHUNK)).await;

            let change = changes_in.wait_for_update().await.read_cloned().unwrap();
            assert_eq!(change.cancel, [2]);
            assert_eq!(change.add.len(), 1);
            assert_eq!(change.add[0].what, "la ropa");
            // The minute may turn between the request and this check.
            let expected = chrono::Local::now() + chrono::TimeDelta::hours(2);
            assert!((expected - change.add[0].at).num_minutes().abs() <= 1, "{:?}", change.add[0].at);

            // The reminder commands don't reach the executor.
            let sequence = take(&mut commands_in, &mut taken_out).await;
            assert!(matches!(sequence.commands.as_slice(), [RobotCommand::Speak { .. }]), "{:?}", sequence.commands);
        },
    });

    let calls = calls.lock().unwrap();
    // A turn that changes reminders stays out of long-term memory.
    assert!(calls.added.is_empty(), "{:?}", calls.added);
    // The model saw the time and the open reminders.
    assert!(calls.situations[0].starts_with("Now: "), "{}", calls.situations[0]);
    assert!(calls.situations[0].contains("- #2 at "), "{}", calls.situations[0]);
    assert!(calls.situations[0].ends_with(": el pelo"), "{}", calls.situations[0]);
}

#[test]
fn a_due_reminder_is_said_in_junior_words() {
    let calls = Arc::new(Mutex::new(Calls::default()));
    let mock = MockClient { calls: calls.clone(), sleep_on: None, remind_fails: false };

    veecle_os_test::block_on_future(veecle_os_test::execute! {
        store: [AudioChunk, CommandSequence, BodyTaken, Thinking, Sleeping, Initiative, Reminders, ReminderDue, ReminderChange, Quiet],

        actors: [
            AudioLlmActor<MockClient>: mock,
        ],

        validation: async |
            mut _audio: Writer<'a, AudioChunk>,
            mut commands_in: Reader<'a, CommandSequence>,
            mut taken_out: Writer<'a, BodyTaken>,
            mut _thinking: Reader<'a, Thinking>,
            mut _sleeping: Reader<'a, Sleeping>,
            mut _initiative: Writer<'a, Initiative>,
            mut _reminders: Writer<'a, Reminders>,
            mut due_out: Writer<'a, ReminderDue>,
            mut _changes: Reader<'a, ReminderChange>,
            mut _quiet: Writer<'a, Quiet>,
        | {
            due_out.write(ReminderDue { reminders: vec![reminder(1, "la ropa")], seq: 1 }).await;
            let sequence = take(&mut commands_in, &mut taken_out).await;
            assert!(
                matches!(sequence.commands.as_slice(), [RobotCommand::Speak { body }] if body == "¡Oye, la ropa!"),
                "{:?}",
                sequence.commands
            );
        },
    });

    let calls = calls.lock().unwrap();
    assert_eq!(calls.remind_notes.len(), 1);
    assert!(calls.remind_notes[0].contains("- la ropa"), "{}", calls.remind_notes[0]);
}

#[test]
fn a_due_reminder_is_a_fixed_sentence_if_the_model_fails() {
    let calls = Arc::new(Mutex::new(Calls::default()));
    let mock = MockClient { calls: calls.clone(), sleep_on: None, remind_fails: true };

    veecle_os_test::block_on_future(veecle_os_test::execute! {
        store: [AudioChunk, CommandSequence, BodyTaken, Thinking, Sleeping, Initiative, Reminders, ReminderDue, ReminderChange, Quiet],

        actors: [
            AudioLlmActor<MockClient>: mock,
        ],

        validation: async |
            mut _audio: Writer<'a, AudioChunk>,
            mut commands_in: Reader<'a, CommandSequence>,
            mut taken_out: Writer<'a, BodyTaken>,
            mut _thinking: Reader<'a, Thinking>,
            mut _sleeping: Reader<'a, Sleeping>,
            mut _initiative: Writer<'a, Initiative>,
            mut _reminders: Writer<'a, Reminders>,
            mut due_out: Writer<'a, ReminderDue>,
            mut _changes: Reader<'a, ReminderChange>,
            mut _quiet: Writer<'a, Quiet>,
        | {
            due_out.write(ReminderDue { reminders: vec![reminder(1, "la ropa")], seq: 1 }).await;
            let sequence = take(&mut commands_in, &mut taken_out).await;
            assert!(
                matches!(sequence.commands.as_slice(), [RobotCommand::Notice { body }] if body == "Recordatorio: la ropa."),
                "{:?}",
                sequence.commands
            );
        },
    });

    let calls = calls.lock().unwrap();
    assert_eq!(calls.remind_notes.len(), 1);
    assert!(calls.remind_notes[0].contains("- la ropa"), "{}", calls.remind_notes[0]);
}

#[test]
fn asleep_a_due_reminder_is_a_fixed_sentence_without_the_model() {
    let calls = Arc::new(Mutex::new(Calls::default()));
    let mock = MockClient { calls: calls.clone(), sleep_on: Some(1), remind_fails: false };

    veecle_os_test::block_on_future(veecle_os_test::execute! {
        store: [AudioChunk, CommandSequence, BodyTaken, Thinking, Sleeping, Initiative, Reminders, ReminderDue, ReminderChange, Quiet],

        actors: [
            AudioLlmActor<MockClient>: mock,
        ],

        validation: async |
            mut audio_out: Writer<'a, AudioChunk>,
            mut commands_in: Reader<'a, CommandSequence>,
            mut taken_out: Writer<'a, BodyTaken>,
            mut _thinking: Reader<'a, Thinking>,
            mut sleeping_in: Reader<'a, Sleeping>,
            mut _initiative: Writer<'a, Initiative>,
            mut _reminders: Writer<'a, Reminders>,
            mut due_out: Writer<'a, ReminderDue>,
            mut _changes: Reader<'a, ReminderChange>,
            mut _quiet: Writer<'a, Quiet>,
        | {
            audio_out.write(chunk(1)).await;
            take(&mut commands_in, &mut taken_out).await;
            assert_eq!(sleeping_in.wait_for_update().await.read_cloned(), Some(Sleeping { active: true }));

            due_out.write(ReminderDue { reminders: vec![reminder(1, "la ropa")], seq: 1 }).await;
            let sequence = take(&mut commands_in, &mut taken_out).await;
            assert!(
                matches!(sequence.commands.as_slice(), [RobotCommand::Notice { body }] if body == "Recordatorio: la ropa."),
                "{:?}",
                sequence.commands
            );
        },
    });

    // Junior stayed asleep: nothing went to the model.
    let calls = calls.lock().unwrap();
    assert!(calls.remind_notes.is_empty());
    assert_eq!(calls.asked_chunks, [1]);
}

#[test]
fn quiet_a_due_reminder_is_a_fixed_sentence_without_the_model() {
    let calls = Arc::new(Mutex::new(Calls::default()));
    let mock = MockClient { calls: calls.clone(), sleep_on: None, remind_fails: false };

    veecle_os_test::block_on_future(veecle_os_test::execute! {
        store: [AudioChunk, CommandSequence, BodyTaken, Thinking, Sleeping, Initiative, Reminders, ReminderDue, ReminderChange, Quiet],

        actors: [
            AudioLlmActor<MockClient>: mock,
        ],

        validation: async |
            mut _audio: Writer<'a, AudioChunk>,
            mut commands_in: Reader<'a, CommandSequence>,
            mut taken_out: Writer<'a, BodyTaken>,
            mut _thinking: Reader<'a, Thinking>,
            mut _sleeping: Reader<'a, Sleeping>,
            mut _initiative: Writer<'a, Initiative>,
            mut _reminders: Writer<'a, Reminders>,
            mut due_out: Writer<'a, ReminderDue>,
            mut _changes: Reader<'a, ReminderChange>,
            mut quiet_out: Writer<'a, Quiet>,
        | {
            let mut quiet = Quiet::default();
            quiet.start(10.0, Instant::now());
            quiet_out.write(quiet).await;

            due_out.write(ReminderDue { reminders: vec![reminder(1, "la ropa")], seq: 1 }).await;
            let sequence = take(&mut commands_in, &mut taken_out).await;
            assert!(
                matches!(sequence.commands.as_slice(), [RobotCommand::Notice { body }] if body == "Recordatorio: la ropa."),
                "{:?}",
                sequence.commands
            );
        },
    });

    // Junior's words would be muted, so the model isn't asked.
    assert!(calls.lock().unwrap().remind_notes.is_empty());
}

#[test]
fn junior_only_looks_while_the_camera_is_allowed() {
    let calls = Arc::new(Mutex::new(Calls::default()));
    let mock = MockClient { calls: calls.clone(), sleep_on: None, remind_fails: false };

    // The camera window is a tokio timer, so this test needs a runtime with timers.
    let runtime = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
    runtime.block_on(veecle_os_test::execute! {
        store: [AudioChunk, CommandSequence, BodyTaken, Thinking, Sleeping, Initiative, Reminders, ReminderDue, ReminderChange, Quiet],

        actors: [
            AudioLlmActor<MockClient>: mock,
        ],

        validation: async |
            mut audio_out: Writer<'a, AudioChunk>,
            mut commands_in: Reader<'a, CommandSequence>,
            mut taken_out: Writer<'a, BodyTaken>,
            mut _thinking: Reader<'a, Thinking>,
            mut _sleeping: Reader<'a, Sleeping>,
            mut _initiative: Writer<'a, Initiative>,
            mut _reminders: Writer<'a, Reminders>,
            mut _due: Writer<'a, ReminderDue>,
            mut _changes: Reader<'a, ReminderChange>,
            mut _quiet: Writer<'a, Quiet>,
        | {
            // Not allowed yet: Junior says so, with a fixed sentence.
            audio_out.write(chunk(LOOK_CHUNK)).await;
            let sequence = take(&mut commands_in, &mut taken_out).await;
            assert!(
                matches!(sequence.commands.as_slice(),
                    [RobotCommand::Speak { .. }, RobotCommand::Notice { body }] if body == NO_PERMISSION),
                "{:?}",
                sequence.commands
            );

            // Allowed: Junior announces it.
            audio_out.write(chunk(ALLOW_CHUNK)).await;
            let sequence = take(&mut commands_in, &mut taken_out).await;
            assert!(
                matches!(sequence.commands.as_slice(),
                    [RobotCommand::Speak { .. }, RobotCommand::Notice { body }] if body == "Cámara encendida, 10 minutos."),
                "{:?}",
                sequence.commands
            );

            // Now the look works: the turn's reply, then the reaction to the photo, with
            // its own `look`, `allow_camera` and reminder dropped.
            audio_out.write(chunk(LOOK_CHUNK)).await;
            let sequence = take(&mut commands_in, &mut taken_out).await;
            assert!(matches!(sequence.commands.as_slice(), [RobotCommand::Speak { body }] if body == "junior 5"));
            let sequence = take(&mut commands_in, &mut taken_out).await;
            assert!(
                matches!(sequence.commands.as_slice(), [RobotCommand::Speak { body }] if body == "I see 3 bytes"),
                "{:?}",
                sequence.commands
            );
        },
    });

    let calls = calls.lock().unwrap();
    assert_eq!(calls.captures, 1);
    assert_eq!(calls.recorded, [(PHOTO.to_vec(), Some("I see 3 bytes".to_string()))]);
    // The reaction is in neither long-term memory nor the remembered turns' user side.
    assert!(calls.added.iter().all(|t| t.user.is_some()), "{:?}", calls.added);
}

#[test]
fn a_busy_executor_loses_no_commands() {
    let calls = Arc::new(Mutex::new(Calls::default()));
    let mock = MockClient { calls: calls.clone(), sleep_on: None, remind_fails: false };

    let runtime = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
    runtime.block_on(veecle_os_test::execute! {
        store: [AudioChunk, CommandSequence, BodyTaken, Thinking, Sleeping, Initiative, Reminders, ReminderDue, ReminderChange, Quiet],

        actors: [
            AudioLlmActor<MockClient>: mock,
        ],

        validation: async |
            mut audio_out: Writer<'a, AudioChunk>,
            mut commands_in: Reader<'a, CommandSequence>,
            mut taken_out: Writer<'a, BodyTaken>,
            mut thinking_in: Reader<'a, Thinking>,
            mut _sleeping: Reader<'a, Sleeping>,
            mut _initiative: Writer<'a, Initiative>,
            mut _reminders: Writer<'a, Reminders>,
            mut _due: Writer<'a, ReminderDue>,
            mut _changes: Reader<'a, ReminderChange>,
            mut _quiet: Writer<'a, Quiet>,
        | {
            audio_out.write(chunk(ALLOW_CHUNK)).await;
            take(&mut commands_in, &mut taken_out).await;

            // The executor is busy (it reads nothing) while Junior replies, looks, reacts to
            // the photo and then answers the next chunk: three sequences, one after the other.
            audio_out.write(chunk(LOOK_CHUNK)).await;
            let mut requests_done = 0;
            while requests_done < 3 {
                if thinking_in.wait_for_update().await.read_cloned() == Some(Thinking { active: false }) {
                    requests_done += 1;
                    if requests_done == 2 {
                        audio_out.write(chunk(2)).await;
                    }
                }
            }

            // All arrive, in order.
            assert_eq!(said(&take(&mut commands_in, &mut taken_out).await), ["junior 5"]);
            assert_eq!(said(&take(&mut commands_in, &mut taken_out).await), ["I see 3 bytes"]);
            assert_eq!(said(&take(&mut commands_in, &mut taken_out).await), ["junior 2"]);
        },
    });
}
