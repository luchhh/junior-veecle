use std::sync::{Arc, Mutex};
use std::time::Instant;

use junior_core::camera::NO_PERMISSION;
use junior_core::wake::Heard;
use junior_core::{BodyCommand, CalendarEvent, Intent, PartStat, Reminder, Reply, Speech, Turn};
use junior_protocol::Emotion;
use junior_veecle::features::junior::JuniorActor;
use junior_veecle::clients::{AudioPrompt, AudioToText, Camera, ClientError, LocalListener, MemoryClient, Tidier};
use junior_veecle::features::body::{BodyCommands, BodyTaken};
use junior_veecle::features::hearing::AudioChunk;
use junior_veecle::features::initiative::Initiative;
use junior_veecle::features::junior::{Availability, Sleeping, Thinking};
use junior_veecle::features::reminders::{ReminderChange, ReminderDue, Reminders};
use junior_veecle::features::calendar::Agenda;
use junior_veecle::features::memory::{Memory, MemoryActor, MemoryFiles, MemorySetup, Notes, Remembered, RememberedTaken};
use veecle_os::runtime::{Reader, Writer};

/// What the actor handed to the client, so the test can check it afterwards.
#[derive(Default)]
struct Calls {
    /// (history, memory) for each `ask`.
    asks: Vec<(Vec<Turn>, String)>,
    /// Chunk numbers sent to the cloud model, and to the local wake listener.
    asked_chunks: Vec<usize>,
    local_chunks: Vec<usize>,
    /// (chunk number, transcript, woke up) for each wake-up phrase kept.
    wakes: Vec<(usize, String, bool)>,
    /// Chunk numbers checked for speech.
    speech_checks: Vec<usize>,
    /// (idle minutes, history) for each initiative sent to the model.
    initiatives: Vec<(u64, Vec<Turn>)>,
    /// The context of each request, and the note of each reminder sent to the model.
    contexts: Vec<String>,
    remind_notes: Vec<String>,
    /// Photos taken, and (photo, what Junior said) for each one kept for audit.
    captures: usize,
    recorded: Vec<(Vec<u8>, Option<String>)>,
}

/// A chunk's length stands for its number n: the transcript is "user n" and Junior answers
/// "junior n", also going to sleep if n is `sleep_on`. Locally, chunk `WAKE_CHUNK` is the
/// wake-up phrase, chunk `UNSURE_CHUNK` the phrase but the model wasn't sure, and chunk
/// `NOISE_CHUNK` has no speech. Chunk `REMIND_CHUNK` asks for a
/// reminder two hours from now and cancels #2. Chunk `LOOK_CHUNK` also asks to look, and chunk
/// `ALLOW_CHUNK` allows the camera for 10 minutes, and chunk `QUIET_CHUNK` asks for 10 minutes of quiet.
/// With `remind_fails`, the model can't say reminders.
struct MockClient {
    calls: Arc<Mutex<Calls>>,
    sleep_on: Option<usize>,
    remind_fails: bool,
}

const WAKE_CHUNK: u64 = 11;
const UNSURE_CHUNK: u64 = 12;
const NOISE_CHUNK: u64 = 7;
const REMIND_CHUNK: u64 = 4;
const LOOK_CHUNK: u64 = 5;
const ALLOW_CHUNK: u64 = 6;
const QUIET_CHUNK: u64 = 8;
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
        memory: &str,
        context: &str,
    ) -> impl std::future::Future<Output = Result<Reply, ClientError>> + Send {
        let mut calls = self.calls.lock().unwrap();
        calls.asks.push((history.to_vec(), memory.to_owned()));
        calls.contexts.push(context.to_owned());
        calls.asked_chunks.push(samples.len());
        let n = samples.len();
        let mut intents = vec![Intent::Say(format!("junior {n}"))];
        if self.sleep_on == Some(n) {
            intents.push(Intent::Sleep);
        }
        if n as u64 == LOOK_CHUNK {
            intents.push(Intent::Look);
        }
        if n as u64 == ALLOW_CHUNK {
            intents.push(Intent::AllowCamera { minutes: 10.0 });
        }
        if n as u64 == QUIET_CHUNK {
            intents.insert(0, Intent::BeQuiet { minutes: 10.0 });
        }
        if n as u64 == REMIND_CHUNK {
            intents.push(Intent::CancelReminder(2));
            intents.push(Intent::Remind { what: "la ropa".into(), at: remind_at() });
        }
        async move { Ok(Reply { intents }) }
    }

    fn initiate(
        &self,
        note: &str,
        history: &[Turn],
        _memory: &str,
        _context: &str,
    ) -> impl std::future::Future<Output = Result<Reply, ClientError>> + Send {
        // The note starts with "Nobody has talked to you for N minutes".
        let idle_minutes: u64 = note.split_whitespace().find_map(|w| w.parse().ok()).unwrap_or_default();
        self.calls.lock().unwrap().initiatives.push((idle_minutes, history.to_vec()));
        // Also tries to add a reminder on its own: it must be dropped.
        let intents = vec![
            Intent::Say(format!("idle {idle_minutes}")),
            Intent::Remind { what: "nada".into(), at: remind_at() },
        ];
        async move { Ok(Reply { intents }) }
    }

    fn remind(
        &self,
        note: &str,
        _history: &[Turn],
        _memory: &str,
        _context: &str,
    ) -> impl std::future::Future<Output = Result<Reply, ClientError>> + Send {
        self.calls.lock().unwrap().remind_notes.push(note.to_owned());
        let result = if self.remind_fails {
            Err("offline".into())
        } else {
            Ok(Reply { intents: vec![Intent::Say("¡Oye, la ropa!".into())] })
        };
        async move { result }
    }

    fn look(
        &self,
        jpeg: &[u8],
        _history: &[Turn],
        _memory: &str,
        _context: &str,
    ) -> impl std::future::Future<Output = Result<Reply, ClientError>> + Send {
        // A reaction that also tries to look again, allow the camera and set a reminder:
        // all must be ignored.
        let intents = vec![
            Intent::Say(format!("I see {} bytes", jpeg.len())),
            Intent::Look,
            Intent::AllowCamera { minutes: 60.0 },
            Intent::Remind { what: "mirar".into(), at: remind_at() },
        ];
        async move { Ok(Reply { intents }) }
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
    ) -> impl std::future::Future<Output = Result<Heard, ClientError>> + Send {
        self.calls.lock().unwrap().local_chunks.push(samples.len());
        let (text, logprob) = match samples.len() as u64 {
            WAKE_CHUNK => ("Júnior, despierta.", -0.4),
            UNSURE_CHUNK => ("Junior, despierta.", -0.75),
            _ => ("algo privado", -0.4),
        };
        async move { Ok(Heard { text: text.to_string(), logprob }) }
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

    fn record_wake(
        &self,
        samples: &[f32],
        _sample_rate: u32,
        heard: &Heard,
        woke_up: bool,
    ) -> impl std::future::Future<Output = Result<(), ClientError>> + Send {
        self.calls.lock().unwrap().wakes.push((samples.len(), heard.text.clone(), woke_up));
        async { Ok(()) }
    }
}

fn chunk(seq: u64) -> AudioChunk {
    AudioChunk { samples: vec![0.0; seq as usize], sample_rate: 16_000, seq }
}

/// Takes the next command sequence like the executor does: reads it and reports its `seq`.
async fn take(
    commands_in: &mut Reader<'_, BodyCommands>,
    taken_out: &mut Writer<'_, BodyTaken>,
) -> BodyCommands {
    let sequence = commands_in.wait_for_update().await.read_cloned().unwrap();
    taken_out.write(BodyTaken { seq: sequence.seq }).await;
    sequence
}

/// What Junior says in a sequence, in its own voice.
fn said(sequence: &BodyCommands) -> Vec<&str> {
    sequence
        .commands
        .iter()
        .filter_map(|c| match c {
            BodyCommand::Say(body) => Some(body.as_str()),
            _ => None,
        })
        .collect()
}

fn lists() -> junior_core::Lists {
    junior_core::Lists { facts: vec!["Marta tiene 35 años.".into()], these_days: vec![] }
}

fn turn(n: u32) -> Turn {
    Turn { user: Some(format!("user {n}")), junior: Some(format!("junior {n}")) }
}

#[test]
fn junior_keeps_the_session_and_reads_what_it_remembers() {
    let calls = Arc::new(Mutex::new(Calls::default()));
    let mock = MockClient { calls: calls.clone(), sleep_on: None, remind_fails: false };

    veecle_os_test::block_on_future(veecle_os_test::execute! {
        store: [AudioChunk, BodyCommands, BodyTaken, Thinking, Sleeping, Initiative, Reminders, ReminderDue, ReminderChange, Availability, Agenda, Remembered, RememberedTaken, Memory],

        actors: [
            JuniorActor<MockClient>: mock,
        ],

        validation: async |
            mut audio_out: Writer<'a, AudioChunk>,
            mut commands_in: Reader<'a, BodyCommands>,
            mut taken_out: Writer<'a, BodyTaken>,
            mut _thinking: Reader<'a, Thinking>,
            mut _sleeping: Reader<'a, Sleeping>,
            mut _initiative: Writer<'a, Initiative>,
            mut _reminders: Writer<'a, Reminders>,
            mut _due: Writer<'a, ReminderDue>,
            mut _changes: Reader<'a, ReminderChange>,
            mut _availability: Reader<'a, Availability>,
            mut _agenda: Writer<'a, Agenda>,
            mut _remembered: Reader<'a, Remembered>,
            mut _remembered_taken: Writer<'a, RememberedTaken>,
            mut memory_out: Writer<'a, Memory>,
        | {
            memory_out.write(Memory { lists: lists(), session: vec![] }).await;
            for seq in 1..=3 {
                audio_out.write(chunk(seq)).await;
                let sequence = take(&mut commands_in, &mut taken_out).await;
                assert!(
                    matches!(sequence.commands.as_slice(), [BodyCommand::Say(body)] if *body == format!("junior {seq}")),
                    "unexpected commands: {:?}",
                    sequence.commands
                );
            }
        },
    });

    let calls = calls.lock().unwrap();
    // Each request has the session so far and what Junior remembers.
    let memory = "Who they are:\n- Marta tiene 35 años.".to_string();
    assert_eq!(calls.asks[0], (vec![], memory.clone()));
    assert_eq!(calls.asks[1], (vec![turn(1)], memory));
    assert_eq!(calls.asks[2].0, vec![turn(1), turn(2)]);
}

#[test]
fn asleep_only_listens_locally_until_the_wake_up_phrase() {
    let calls = Arc::new(Mutex::new(Calls::default()));
    let mock = MockClient { calls: calls.clone(), sleep_on: Some(1), remind_fails: false };

    veecle_os_test::block_on_future(veecle_os_test::execute! {
        store: [AudioChunk, BodyCommands, BodyTaken, Thinking, Sleeping, Initiative, Reminders, ReminderDue, ReminderChange, Availability, Agenda, Remembered, RememberedTaken, Memory],

        actors: [
            JuniorActor<MockClient>: mock,
        ],

        validation: async |
            mut audio_out: Writer<'a, AudioChunk>,
            mut commands_in: Reader<'a, BodyCommands>,
            mut taken_out: Writer<'a, BodyTaken>,
            mut _thinking: Reader<'a, Thinking>,
            mut sleeping_in: Reader<'a, Sleeping>,
            mut _initiative: Writer<'a, Initiative>,
            mut _reminders: Writer<'a, Reminders>,
            mut _due: Writer<'a, ReminderDue>,
            mut _changes: Reader<'a, ReminderChange>,
            mut _availability: Reader<'a, Availability>,
            mut _agenda: Writer<'a, Agenda>,
            mut _remembered: Reader<'a, Remembered>,
            mut _remembered_taken: Writer<'a, RememberedTaken>,
            mut _memory: Writer<'a, Memory>,
        | {
            // "Go to sleep": this turn still runs, then Junior sleeps.
            audio_out.write(chunk(1)).await;
            let sequence = take(&mut commands_in, &mut taken_out).await;
            assert_eq!(said(&sequence), ["junior 1"]);
            assert_eq!(sequence.commands.len(), 1, "{:?}", sequence.commands);
            assert_eq!(sleeping_in.wait_for_update().await.read_cloned(), Some(Sleeping { active: true }));

            // The phrase, but the model wasn't sure: still asleep. Then the wake-up phrase is
            // heard locally: a happy face, then awake again.
            audio_out.write(chunk(UNSURE_CHUNK)).await;
            audio_out.write(chunk(WAKE_CHUNK)).await;
            let sequence = take(&mut commands_in, &mut taken_out).await;
            assert!(
                matches!(sequence.commands.as_slice(), [BodyCommand::Emotion(Emotion::Happy)]),
                "{:?}",
                sequence.commands
            );
            assert_eq!(sleeping_in.wait_for_update().await.read_cloned(), Some(Sleeping { active: false }));

            audio_out.write(chunk(2)).await;
            let sequence = take(&mut commands_in, &mut taken_out).await;
            assert_eq!(said(&sequence), ["junior 2"]);
        },
    });

    let calls = calls.lock().unwrap();
    // The chunk heard while asleep never reached the cloud model or the session (so neither
    // the notes).
    assert_eq!(calls.asked_chunks, [1, 2]);
    assert_eq!(calls.local_chunks, [UNSURE_CHUNK as usize, WAKE_CHUNK as usize]);
    assert_eq!(calls.asks[1].0, [turn(1)]);
    // Only the audio with the wake-up phrase is kept, with whether it woke Junior up.
    assert_eq!(
        calls.wakes,
        [
            (UNSURE_CHUNK as usize, "Junior, despierta.".to_string(), false),
            (WAKE_CHUNK as usize, "Júnior, despierta.".to_string(), true),
        ]
    );
}

#[test]
fn noise_without_speech_never_reaches_the_model() {
    let calls = Arc::new(Mutex::new(Calls::default()));
    let mock = MockClient { calls: calls.clone(), sleep_on: None, remind_fails: false };

    veecle_os_test::block_on_future(veecle_os_test::execute! {
        store: [AudioChunk, BodyCommands, BodyTaken, Thinking, Sleeping, Initiative, Reminders, ReminderDue, ReminderChange, Availability, Agenda, Remembered, RememberedTaken, Memory],

        actors: [
            JuniorActor<MockClient>: mock,
        ],

        validation: async |
            mut audio_out: Writer<'a, AudioChunk>,
            mut commands_in: Reader<'a, BodyCommands>,
            mut taken_out: Writer<'a, BodyTaken>,
            mut _thinking: Reader<'a, Thinking>,
            mut _sleeping: Reader<'a, Sleeping>,
            mut _initiative: Writer<'a, Initiative>,
            mut _reminders: Writer<'a, Reminders>,
            mut _due: Writer<'a, ReminderDue>,
            mut _changes: Reader<'a, ReminderChange>,
            mut _availability: Reader<'a, Availability>,
            mut _agenda: Writer<'a, Agenda>,
            mut _remembered: Reader<'a, Remembered>,
            mut _remembered_taken: Writer<'a, RememberedTaken>,
            mut _memory: Writer<'a, Memory>,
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
    assert_eq!(calls.asks[1].0, [turn(1)]);
}

#[test]
fn initiatives_stop_when_nobody_answers_until_someone_talks() {
    let calls = Arc::new(Mutex::new(Calls::default()));
    let mock = MockClient { calls: calls.clone(), sleep_on: None, remind_fails: false };

    veecle_os_test::block_on_future(veecle_os_test::execute! {
        store: [AudioChunk, BodyCommands, BodyTaken, Thinking, Sleeping, Initiative, Reminders, ReminderDue, ReminderChange, Availability, Agenda, Remembered, RememberedTaken, Memory],

        actors: [
            JuniorActor<MockClient>: mock,
        ],

        validation: async |
            mut audio_out: Writer<'a, AudioChunk>,
            mut commands_in: Reader<'a, BodyCommands>,
            mut taken_out: Writer<'a, BodyTaken>,
            mut _thinking: Reader<'a, Thinking>,
            mut _sleeping: Reader<'a, Sleeping>,
            mut initiative_out: Writer<'a, Initiative>,
            mut _reminders: Writer<'a, Reminders>,
            mut _due: Writer<'a, ReminderDue>,
            mut _changes: Reader<'a, ReminderChange>,
            mut _availability: Reader<'a, Availability>,
            mut _agenda: Writer<'a, Agenda>,
            mut _remembered: Reader<'a, Remembered>,
            mut _remembered_taken: Writer<'a, RememberedTaken>,
            mut _memory: Writer<'a, Memory>,
        | {
            audio_out.write(chunk(1)).await;
            assert_eq!(said(&take(&mut commands_in, &mut taken_out).await), ["junior 1"]);

            // Two initiatives nobody answers: Junior speaks up both times.
            for seq in [101, 102] {
                initiative_out.write(Initiative { idle_minutes: 25, roll: 0, seq }).await;
                assert_eq!(said(&take(&mut commands_in, &mut taken_out).await), ["idle 25"]);
            }

            // The third is skipped: the next commands answer chunk 2.
            initiative_out.write(Initiative { idle_minutes: 50, roll: 0, seq: 103 }).await;
            audio_out.write(chunk(2)).await;
            assert_eq!(said(&take(&mut commands_in, &mut taken_out).await), ["junior 2"]);

            // Someone talked, so Junior may take the initiative again.
            initiative_out.write(Initiative { idle_minutes: 30, roll: 0, seq: 104 }).await;
            assert_eq!(said(&take(&mut commands_in, &mut taken_out).await), ["idle 30"]);
        },
    });

    let calls = calls.lock().unwrap();
    let idle: Vec<u64> = calls.initiatives.iter().map(|(minutes, _)| *minutes).collect();
    assert_eq!(idle, [25, 25, 30]);
    // Initiative turns are in the session, so the model knows what Junior said on its own.
    let junior_only = Turn { user: None, junior: Some("idle 25".to_string()) };
    assert_eq!(calls.asks[1].0, vec![turn(1), junior_only.clone(), junior_only]);
}

fn reminder(id: u64, what: &str) -> Reminder {
    Reminder { id, what: what.into(), at: chrono::Local::now() }
}

#[test]
fn reminders_from_a_voice_turn_go_to_the_reminder_actor() {
    let calls = Arc::new(Mutex::new(Calls::default()));
    let mock = MockClient { calls: calls.clone(), sleep_on: None, remind_fails: false };

    veecle_os_test::block_on_future(veecle_os_test::execute! {
        store: [AudioChunk, BodyCommands, BodyTaken, Thinking, Sleeping, Initiative, Reminders, ReminderDue, ReminderChange, Availability, Agenda, Remembered, RememberedTaken, Memory],

        actors: [
            JuniorActor<MockClient>: mock,
        ],

        validation: async |
            mut audio_out: Writer<'a, AudioChunk>,
            mut commands_in: Reader<'a, BodyCommands>,
            mut taken_out: Writer<'a, BodyTaken>,
            mut _thinking: Reader<'a, Thinking>,
            mut _sleeping: Reader<'a, Sleeping>,
            mut _initiative: Writer<'a, Initiative>,
            mut reminders_out: Writer<'a, Reminders>,
            mut _due: Writer<'a, ReminderDue>,
            mut changes_in: Reader<'a, ReminderChange>,
            mut _availability: Reader<'a, Availability>,
            mut _agenda: Writer<'a, Agenda>,
            mut _remembered: Reader<'a, Remembered>,
            mut _remembered_taken: Writer<'a, RememberedTaken>,
            mut _memory: Writer<'a, Memory>,
        | {
            reminders_out.write(Reminders { list: vec![reminder(2, "el pelo")] }).await;
            audio_out.write(chunk(REMIND_CHUNK)).await;

            let change = changes_in.wait_for_update().await.read_cloned().unwrap().change;
            assert_eq!(change.cancel, [2]);
            assert_eq!(change.add.len(), 1);
            assert_eq!(change.add[0].what, "la ropa");
            // The minute may turn between the request and this check.
            let expected = chrono::Local::now() + chrono::TimeDelta::hours(2);
            assert!((expected - change.add[0].at).num_minutes().abs() <= 1, "{:?}", change.add[0].at);

            // The reminder commands don't reach the executor.
            let sequence = take(&mut commands_in, &mut taken_out).await;
            assert!(matches!(sequence.commands.as_slice(), [BodyCommand::Say(_)]), "{:?}", sequence.commands);
        },
    });

    let calls = calls.lock().unwrap();
    // The model saw the time and the open reminders.
    assert!(calls.contexts[0].starts_with("Now: "), "{}", calls.contexts[0]);
    assert!(calls.contexts[0].contains("- #2 at "), "{}", calls.contexts[0]);
    assert!(calls.contexts[0].ends_with(": el pelo"), "{}", calls.contexts[0]);
}

#[test]
fn a_due_reminder_is_said_in_junior_words() {
    let calls = Arc::new(Mutex::new(Calls::default()));
    let mock = MockClient { calls: calls.clone(), sleep_on: None, remind_fails: false };

    veecle_os_test::block_on_future(veecle_os_test::execute! {
        store: [AudioChunk, BodyCommands, BodyTaken, Thinking, Sleeping, Initiative, Reminders, ReminderDue, ReminderChange, Availability, Agenda, Remembered, RememberedTaken, Memory],

        actors: [
            JuniorActor<MockClient>: mock,
        ],

        validation: async |
            mut _audio: Writer<'a, AudioChunk>,
            mut commands_in: Reader<'a, BodyCommands>,
            mut taken_out: Writer<'a, BodyTaken>,
            mut _thinking: Reader<'a, Thinking>,
            mut _sleeping: Reader<'a, Sleeping>,
            mut _initiative: Writer<'a, Initiative>,
            mut _reminders: Writer<'a, Reminders>,
            mut due_out: Writer<'a, ReminderDue>,
            mut _changes: Reader<'a, ReminderChange>,
            mut _availability: Reader<'a, Availability>,
            mut _agenda: Writer<'a, Agenda>,
            mut _remembered: Reader<'a, Remembered>,
            mut _remembered_taken: Writer<'a, RememberedTaken>,
            mut _memory: Writer<'a, Memory>,
        | {
            due_out.write(ReminderDue { reminders: vec![reminder(1, "la ropa")], seq: 1 }).await;
            let sequence = take(&mut commands_in, &mut taken_out).await;
            assert!(
                matches!(sequence.commands.as_slice(), [BodyCommand::Say(body)] if body == "¡Oye, la ropa!"),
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
        store: [AudioChunk, BodyCommands, BodyTaken, Thinking, Sleeping, Initiative, Reminders, ReminderDue, ReminderChange, Availability, Agenda, Remembered, RememberedTaken, Memory],

        actors: [
            JuniorActor<MockClient>: mock,
        ],

        validation: async |
            mut _audio: Writer<'a, AudioChunk>,
            mut commands_in: Reader<'a, BodyCommands>,
            mut taken_out: Writer<'a, BodyTaken>,
            mut _thinking: Reader<'a, Thinking>,
            mut _sleeping: Reader<'a, Sleeping>,
            mut _initiative: Writer<'a, Initiative>,
            mut _reminders: Writer<'a, Reminders>,
            mut due_out: Writer<'a, ReminderDue>,
            mut _changes: Reader<'a, ReminderChange>,
            mut _availability: Reader<'a, Availability>,
            mut _agenda: Writer<'a, Agenda>,
            mut _remembered: Reader<'a, Remembered>,
            mut _remembered_taken: Writer<'a, RememberedTaken>,
            mut _memory: Writer<'a, Memory>,
        | {
            due_out.write(ReminderDue { reminders: vec![reminder(1, "la ropa")], seq: 1 }).await;
            let sequence = take(&mut commands_in, &mut taken_out).await;
            assert!(
                matches!(sequence.commands.as_slice(), [BodyCommand::Notice(body)] if body == "Recordatorio: la ropa."),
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
        store: [AudioChunk, BodyCommands, BodyTaken, Thinking, Sleeping, Initiative, Reminders, ReminderDue, ReminderChange, Availability, Agenda, Remembered, RememberedTaken, Memory],

        actors: [
            JuniorActor<MockClient>: mock,
        ],

        validation: async |
            mut audio_out: Writer<'a, AudioChunk>,
            mut commands_in: Reader<'a, BodyCommands>,
            mut taken_out: Writer<'a, BodyTaken>,
            mut _thinking: Reader<'a, Thinking>,
            mut sleeping_in: Reader<'a, Sleeping>,
            mut _initiative: Writer<'a, Initiative>,
            mut _reminders: Writer<'a, Reminders>,
            mut due_out: Writer<'a, ReminderDue>,
            mut _changes: Reader<'a, ReminderChange>,
            mut _availability: Reader<'a, Availability>,
            mut _agenda: Writer<'a, Agenda>,
            mut _remembered: Reader<'a, Remembered>,
            mut _remembered_taken: Writer<'a, RememberedTaken>,
            mut _memory: Writer<'a, Memory>,
        | {
            audio_out.write(chunk(1)).await;
            take(&mut commands_in, &mut taken_out).await;
            assert_eq!(sleeping_in.wait_for_update().await.read_cloned(), Some(Sleeping { active: true }));

            due_out.write(ReminderDue { reminders: vec![reminder(1, "la ropa")], seq: 1 }).await;
            let sequence = take(&mut commands_in, &mut taken_out).await;
            assert!(
                matches!(sequence.commands.as_slice(), [BodyCommand::Notice(body)] if body == "Recordatorio: la ropa."),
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
        store: [AudioChunk, BodyCommands, BodyTaken, Thinking, Sleeping, Initiative, Reminders, ReminderDue, ReminderChange, Availability, Agenda, Remembered, RememberedTaken, Memory],

        actors: [
            JuniorActor<MockClient>: mock,
        ],

        validation: async |
            mut audio_out: Writer<'a, AudioChunk>,
            mut commands_in: Reader<'a, BodyCommands>,
            mut taken_out: Writer<'a, BodyTaken>,
            mut _thinking: Reader<'a, Thinking>,
            mut _sleeping: Reader<'a, Sleeping>,
            mut _initiative: Writer<'a, Initiative>,
            mut _reminders: Writer<'a, Reminders>,
            mut due_out: Writer<'a, ReminderDue>,
            mut _changes: Reader<'a, ReminderChange>,
            mut availability_in: Reader<'a, Availability>,
            mut _agenda: Writer<'a, Agenda>,
            mut _remembered: Reader<'a, Remembered>,
            mut _remembered_taken: Writer<'a, RememberedTaken>,
            mut _memory: Writer<'a, Memory>,
        | {
            // "Cállate": Junior answers, then its own words are muted, and the others are told.
            audio_out.write(chunk(QUIET_CHUNK)).await;
            assert_eq!(take(&mut commands_in, &mut taken_out).await.commands, [BodyCommand::Say("junior 8".into())]);
            let availability = availability_in.wait_for_update().await.read_cloned().unwrap();
            assert_eq!(availability.0.speech(Instant::now()), Speech::SystemVoice);

            due_out.write(ReminderDue { reminders: vec![reminder(1, "la ropa")], seq: 1 }).await;
            let sequence = take(&mut commands_in, &mut taken_out).await;
            assert!(
                matches!(sequence.commands.as_slice(), [BodyCommand::Notice(body)] if body == "Recordatorio: la ropa."),
                "{:?}",
                sequence.commands
            );
        },
    });

    // Junior's words would be muted, so the model isn't asked.
    let calls = calls.lock().unwrap();
    assert!(calls.remind_notes.is_empty());
}

#[test]
fn junior_only_looks_while_the_camera_is_allowed() {
    let calls = Arc::new(Mutex::new(Calls::default()));
    let mock = MockClient { calls: calls.clone(), sleep_on: None, remind_fails: false };

    // The camera window is a tokio timer, so this test needs a runtime with timers.
    let runtime = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
    runtime.block_on(veecle_os_test::execute! {
        store: [AudioChunk, BodyCommands, BodyTaken, Thinking, Sleeping, Initiative, Reminders, ReminderDue, ReminderChange, Availability, Agenda, Remembered, RememberedTaken, Memory],

        actors: [
            JuniorActor<MockClient>: mock,
        ],

        validation: async |
            mut audio_out: Writer<'a, AudioChunk>,
            mut commands_in: Reader<'a, BodyCommands>,
            mut taken_out: Writer<'a, BodyTaken>,
            mut _thinking: Reader<'a, Thinking>,
            mut _sleeping: Reader<'a, Sleeping>,
            mut _initiative: Writer<'a, Initiative>,
            mut _reminders: Writer<'a, Reminders>,
            mut _due: Writer<'a, ReminderDue>,
            mut _changes: Reader<'a, ReminderChange>,
            mut _availability: Reader<'a, Availability>,
            mut _agenda: Writer<'a, Agenda>,
            mut _remembered: Reader<'a, Remembered>,
            mut _remembered_taken: Writer<'a, RememberedTaken>,
            mut _memory: Writer<'a, Memory>,
        | {
            // Not allowed yet: Junior says so, with a fixed sentence.
            audio_out.write(chunk(LOOK_CHUNK)).await;
            let sequence = take(&mut commands_in, &mut taken_out).await;
            assert!(
                matches!(sequence.commands.as_slice(),
                    [BodyCommand::Say(_), BodyCommand::Notice(body)] if body == NO_PERMISSION),
                "{:?}",
                sequence.commands
            );

            // Allowed: Junior announces it.
            audio_out.write(chunk(ALLOW_CHUNK)).await;
            let sequence = take(&mut commands_in, &mut taken_out).await;
            assert!(
                matches!(sequence.commands.as_slice(),
                    [BodyCommand::Say(_), BodyCommand::Notice(body)] if body == "Cámara encendida, 10 minutos."),
                "{:?}",
                sequence.commands
            );

            // Now the look works: the turn's reply, then the reaction to the photo, with
            // its own `look`, `allow_camera` and reminder dropped.
            audio_out.write(chunk(LOOK_CHUNK)).await;
            let sequence = take(&mut commands_in, &mut taken_out).await;
            assert_eq!(said(&sequence), ["junior 5"]);
            let sequence = take(&mut commands_in, &mut taken_out).await;
            assert!(
                matches!(sequence.commands.as_slice(), [BodyCommand::Say(body)] if body == "I see 3 bytes"),
                "{:?}",
                sequence.commands
            );
        },
    });

    let calls = calls.lock().unwrap();
    assert_eq!(calls.captures, 1);
    assert_eq!(calls.recorded, [(PHOTO.to_vec(), Some("I see 3 bytes".to_string()))]);
}

#[test]
fn a_busy_executor_loses_no_commands() {
    let calls = Arc::new(Mutex::new(Calls::default()));
    let mock = MockClient { calls: calls.clone(), sleep_on: None, remind_fails: false };

    let runtime = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
    runtime.block_on(veecle_os_test::execute! {
        store: [AudioChunk, BodyCommands, BodyTaken, Thinking, Sleeping, Initiative, Reminders, ReminderDue, ReminderChange, Availability, Agenda, Remembered, RememberedTaken, Memory],

        actors: [
            JuniorActor<MockClient>: mock,
        ],

        validation: async |
            mut audio_out: Writer<'a, AudioChunk>,
            mut commands_in: Reader<'a, BodyCommands>,
            mut taken_out: Writer<'a, BodyTaken>,
            mut thinking_in: Reader<'a, Thinking>,
            mut _sleeping: Reader<'a, Sleeping>,
            mut _initiative: Writer<'a, Initiative>,
            mut _reminders: Writer<'a, Reminders>,
            mut _due: Writer<'a, ReminderDue>,
            mut _changes: Reader<'a, ReminderChange>,
            mut _availability: Reader<'a, Availability>,
            mut _agenda: Writer<'a, Agenda>,
            mut _remembered: Reader<'a, Remembered>,
            mut _remembered_taken: Writer<'a, RememberedTaken>,
            mut _memory: Writer<'a, Memory>,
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

#[test]
fn the_reaction_to_a_photo_goes_out_within_the_turn() {
    let calls = Arc::new(Mutex::new(Calls::default()));
    let mock = MockClient { calls: calls.clone(), sleep_on: None, remind_fails: false };

    let runtime = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
    runtime.block_on(veecle_os_test::execute! {
        store: [AudioChunk, BodyCommands, BodyTaken, Thinking, Sleeping, Initiative, Reminders, ReminderDue, ReminderChange, Availability, Agenda, Remembered, RememberedTaken, Memory],

        actors: [
            JuniorActor<MockClient>: mock,
        ],

        validation: async |
            mut audio_out: Writer<'a, AudioChunk>,
            mut commands_in: Reader<'a, BodyCommands>,
            mut taken_out: Writer<'a, BodyTaken>,
            mut _thinking: Reader<'a, Thinking>,
            mut _sleeping: Reader<'a, Sleeping>,
            mut _initiative: Writer<'a, Initiative>,
            mut _reminders: Writer<'a, Reminders>,
            mut _due: Writer<'a, ReminderDue>,
            mut _changes: Reader<'a, ReminderChange>,
            mut _availability: Reader<'a, Availability>,
            mut _agenda: Writer<'a, Agenda>,
            mut _remembered: Reader<'a, Remembered>,
            mut _remembered_taken: Writer<'a, RememberedTaken>,
            mut _memory: Writer<'a, Memory>,
        | {
            audio_out.write(chunk(ALLOW_CHUNK)).await;
            take(&mut commands_in, &mut taken_out).await;

            audio_out.write(chunk(LOOK_CHUNK)).await;
            assert_eq!(said(&take(&mut commands_in, &mut taken_out).await), ["junior 5"]);
            // The executor took the reply while Junior was still looking: the reaction doesn't
            // wait for the next event.
            let reaction = tokio::time::timeout(
                std::time::Duration::from_secs(5),
                take(&mut commands_in, &mut taken_out),
            )
            .await
            .expect("the reaction never went out");
            assert_eq!(said(&reaction), ["I see 3 bytes"]);
        },
    });
}

#[test]
fn in_a_meeting_junior_sleeps_and_postpones_due_reminders() {
    let calls = Arc::new(Mutex::new(Calls::default()));
    let mock = MockClient { calls: calls.clone(), sleep_on: None, remind_fails: false };
    // Junior waits for the end of the meeting with a tokio timer.
    let runtime = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
    runtime.block_on(veecle_os_test::execute! {
        store: [AudioChunk, BodyCommands, BodyTaken, Thinking, Sleeping, Initiative, Reminders, ReminderDue, ReminderChange, Availability, Agenda, Remembered, RememberedTaken, Memory],

        actors: [
            JuniorActor<MockClient>: mock,
        ],

        validation: async |
            mut _audio: Writer<'a, AudioChunk>,
            mut commands_in: Reader<'a, BodyCommands>,
            mut taken_out: Writer<'a, BodyTaken>,
            mut _thinking: Reader<'a, Thinking>,
            mut sleeping_in: Reader<'a, Sleeping>,
            mut _initiative: Writer<'a, Initiative>,
            mut _reminders: Writer<'a, Reminders>,
            mut due_out: Writer<'a, ReminderDue>,
            mut changes_in: Reader<'a, ReminderChange>,
            mut availability_in: Reader<'a, Availability>,
            mut agenda_out: Writer<'a, Agenda>,
            mut _remembered: Reader<'a, Remembered>,
            mut _remembered_taken: Writer<'a, RememberedTaken>,
            mut _memory: Writer<'a, Memory>,
        | {
            // A meeting is going on: Junior falls asleep at once, and the others are told.
            let daily = meeting_now();
            let until = daily.end + junior_core::calendar::GRACE;
            agenda_out.write(Agenda { events: vec![daily] }).await;
            assert!(sleeping_in.wait_for_update().await.read_cloned().unwrap().active);
            let availability = availability_in.wait_for_update().await.read_cloned().unwrap();
            assert_eq!(availability.0.speech(Instant::now()), Speech::Brief);

            due_out.write(ReminderDue { reminders: vec![reminder(1, "la ropa")], seq: 1 }).await;
            let sequence = take(&mut commands_in, &mut taken_out).await;
            assert_eq!(sequence.commands, [BodyCommand::Notice("Recordatorio.".into())]);
            let change = changes_in.wait_for_update().await.read_cloned().unwrap().change;
            assert_eq!(change.postpone.iter().map(|r| (r.id, r.at)).collect::<Vec<_>>(), [(1, until)]);
        },
    });

    assert!(calls.lock().unwrap().remind_notes.is_empty());
}

/// A meeting that started 5 minutes ago and ends in 30.
fn meeting_now() -> CalendarEvent {
    let now = chrono::Local::now();
    CalendarEvent {
        title: "Daily".into(),
        start: now - chrono::TimeDelta::minutes(5),
        end: now + chrono::TimeDelta::minutes(30),
        all_day: false,
        busy: true,
        others: 2,
        mine: Some(PartStat::Accepted),
        description: String::new(),
        location: None,
        calendar: "ana@example.com".into(),
    }
}

#[test]
fn junior_announces_a_coming_event() {
    let calls = Arc::new(Mutex::new(Calls::default()));
    let mock = MockClient { calls: calls.clone(), sleep_on: None, remind_fails: false };
    // Junior waits for the alert with a tokio timer.
    let runtime = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
    runtime.block_on(veecle_os_test::execute! {
        store: [AudioChunk, BodyCommands, BodyTaken, Thinking, Sleeping, Initiative, Reminders, ReminderDue, ReminderChange, Availability, Agenda, Remembered, RememberedTaken, Memory],

        actors: [
            JuniorActor<MockClient>: mock,
        ],

        validation: async |
            mut _audio: Writer<'a, AudioChunk>,
            mut commands_in: Reader<'a, BodyCommands>,
            mut taken_out: Writer<'a, BodyTaken>,
            mut _thinking: Reader<'a, Thinking>,
            mut _sleeping: Reader<'a, Sleeping>,
            mut _initiative: Writer<'a, Initiative>,
            mut _reminders: Writer<'a, Reminders>,
            mut _due: Writer<'a, ReminderDue>,
            mut _changes: Reader<'a, ReminderChange>,
            mut _availability: Reader<'a, Availability>,
            mut agenda_out: Writer<'a, Agenda>,
            mut _remembered: Reader<'a, Remembered>,
            mut _remembered_taken: Writer<'a, RememberedTaken>,
            mut _memory: Writer<'a, Memory>,
        | {
            // Announced 5 minutes before: in a second.
            let start = chrono::Local::now() + chrono::TimeDelta::minutes(5) + chrono::TimeDelta::seconds(1);
            let dentist = CalendarEvent {
                title: "Dentista".into(),
                start,
                end: start + chrono::TimeDelta::hours(1),
                others: 0,
                mine: None,
                ..meeting_now()
            };
            agenda_out.write(Agenda { events: vec![dentist] }).await;
            let sequence = take(&mut commands_in, &mut taken_out).await;
            assert_eq!(said(&sequence), ["¡Oye, la ropa!"]);
        },
    });

    let calls = calls.lock().unwrap();
    assert_eq!(calls.remind_notes.len(), 1);
    assert!(calls.remind_notes[0].contains("- Dentista at"), "{}", calls.remind_notes[0]);
}

/// A tidy-up model that keeps what it was given and always answers the same.
struct MockTidier {
    inputs: Arc<Mutex<Vec<String>>>,
}

impl Tidier for MockTidier {
    fn tidy(&self, input: &str) -> impl std::future::Future<Output = Result<String, ClientError>> + Send {
        self.inputs.lock().unwrap().push(input.to_owned());
        let today = chrono::Local::now().format("%Y-%m-%d");
        let answer = format!(
            r#"{{"facts": ["Marta tiene 35 años."], "these_days": [], "diary": [{{"date": "{today}", "what": "Marta dijo user 9."}}]}}"#
        );
        async move { Ok(answer) }
    }
}

/// A diary that keeps the lines it got.
struct MockDiary {
    lines: Arc<Mutex<Vec<String>>>,
}

impl MemoryClient for MockDiary {
    fn add_diary(
        &self,
        lines: &[junior_core::memory::DiaryLine],
    ) -> impl std::future::Future<Output = Result<(), ClientError>> + Send {
        self.lines.lock().unwrap().extend(lines.iter().map(|l| l.what.clone()));
        async { Ok(()) }
    }
}

#[test]
fn the_notes_bring_back_the_session_keep_every_turn_and_are_tidied_up() {
    let calls = Arc::new(Mutex::new(Calls::default()));
    let mock = MockClient { calls: calls.clone(), sleep_on: None, remind_fails: false };
    let dir = std::env::temp_dir().join(format!("junior-actor-notes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let notes = Notes::new(dir.join("notes"));
    let files = MemoryFiles::new(&dir);
    let inputs = Arc::new(Mutex::new(vec![]));
    let tidier = MockTidier { inputs: inputs.clone() };
    let diary_lines = Arc::new(Mutex::new(vec![]));
    let diary = MockDiary { lines: diary_lines.clone() };
    // Before the restart: a turn 10 minutes ago, and one 40 days ago.
    let now = chrono::Local::now();
    let before = |minutes, n: u32| junior_core::Note {
        at: now - chrono::TimeDelta::minutes(minutes),
        user: Some(format!("user {n}")),
        junior: Some(format!("junior {n}")),
    };
    notes.append(&before(40 * 24 * 60, 0)).unwrap();
    notes.append(&before(10, 9)).unwrap();

    // The memory actor waits for the tidy-up time with tokio's timers.
    let runtime = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
    runtime.block_on(veecle_os_test::execute! {
        store: [AudioChunk, BodyCommands, BodyTaken, Thinking, Sleeping, Initiative, Reminders, ReminderDue, ReminderChange, Availability, Agenda, Remembered, RememberedTaken, Memory],

        actors: [
            MemoryActor<MockTidier, MockDiary>: MemorySetup { notes: notes.clone(), files: files.clone(), tidier, diary },
            JuniorActor<MockClient>: mock,
        ],

        validation: async |
            mut audio_out: Writer<'a, AudioChunk>,
            mut commands_in: Reader<'a, BodyCommands>,
            mut taken_out: Writer<'a, BodyTaken>,
            mut _thinking: Reader<'a, Thinking>,
            mut _sleeping: Reader<'a, Sleeping>,
            mut _initiative: Writer<'a, Initiative>,
            mut _reminders: Writer<'a, Reminders>,
            mut _due: Writer<'a, ReminderDue>,
            mut _changes: Reader<'a, ReminderChange>,
            mut _availability: Reader<'a, Availability>,
            mut _agenda: Writer<'a, Agenda>,
        | {
            // A third turn makes sure the first two were written.
            for seq in 1..=3 {
                audio_out.write(chunk(seq)).await;
                take(&mut commands_in, &mut taken_out).await;
            }
        },
    });

    // The turn from before the restart is back in the session; the old day is gone.
    let calls = calls.lock().unwrap();
    assert_eq!(calls.asks[0].0, [turn(9)]);
    let kept: Vec<Turn> = notes.since(None).iter().map(|n| n.turn()).collect();
    assert_eq!(kept[..3], [turn(9), turn(1), turn(2)]);

    // It wasn't tidied up before the restart, so it was at startup: the lists are saved and
    // in the prompt.
    let inputs = inputs.lock().unwrap();
    assert!(inputs[0].contains("Persona: user 9"), "{}", inputs[0]);
    assert!(!inputs[0].contains("user 0"), "{}", inputs[0]);
    assert_eq!(files.load(), lists());
    assert_eq!(files.tidied_until(), Some(before(10, 9).at).map(|at| at.with_timezone(&chrono::Local)));
    assert!(std::fs::read_to_string(dir.join("memory-history.jsonl")).unwrap().contains("Marta dijo user 9."));
    assert_eq!(*diary_lines.lock().unwrap(), ["Marta dijo user 9."]);
    assert_eq!(calls.asks[2].1, "Who they are:
- Marta tiene 35 años.");
    let _ = std::fs::remove_dir_all(dir);
}
