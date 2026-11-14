/// Combined STT + LLM actor (Audio pipeline).
///
/// Reads a raw AudioChunk, asks the AI model to interpret it directly via
/// tool calls, and publishes the command sequence to the Store. Chunks without
/// human speech (checked on the robot) are dropped first.
/// Thinking is set for as long as the request is in flight.
///
/// The same audio is transcribed in parallel. The transcript and Junior's reply go
/// into two levels of memory: the session (the last hour, word for word) and
/// long-term memory (mem0, which keeps only lasting facts).
///
/// On an [Initiative] (nobody talked to Junior for a while), the model may start something
/// on its own. After [MAX_UNANSWERED_INITIATIVES] in a row with nobody answering, Junior
/// waits until someone talks. These turns go into the session, but not into mem0: they
/// have nothing from the user.
///
/// Every request carries the time now and the open reminders. Reminders the user asks for
/// go to the reminder actor (see [crate::reminder]); when they are due, the model says them
/// in its own words. While quiet, or if the model fails, a fixed sentence is said in the
/// system voice ([RobotCommand::Notice]) instead.
///
/// `look` takes a photo and lets the model react to it, but only while the camera is
/// allowed (see [crate::camera]). The reaction goes into the session, not into mem0, and
/// the photo is kept on the robot for audit.
///
/// After a `sleep` action, Junior is asleep: each chunk is only transcribed on the
/// robot (LocalListener) and checked for the wake-up phrase. Nothing goes to the cloud,
/// no commands run, and nothing is remembered until Junior wakes up. A due reminder is
/// still said, as a fixed sentence in the system voice: only its text goes out, to the voice.
///
/// The commands go out through an [Outbox]: a sequence waits until the executor took the
/// previous one, so a quick second sequence (e.g. the reaction to a photo) never overwrites one
/// the executor is still busy with.
use std::collections::VecDeque;
use std::time::{Duration, Instant};

use chrono::Local;
use junior_protocol::Emotion;
use veecle_os::runtime::{Reader, Writer};

use crate::camera::{self, CameraPermission};
use crate::llm_client::{AudioPrompt, AudioToText, Camera, MemoryClient, Turn, LocalListener};
use crate::outbox::Outbox;
use crate::reminder;
use crate::types::{
    AudioChunk, BodyTaken, CommandSequence, Initiative, Quiet, ReminderChange, ReminderDue,
    Reminders, RobotCommand, Sleeping, Thinking,
};
use crate::wake;

/// Chunks with less human speech than this (per the local VAD) are noise: a door, a cup,
/// music. They are dropped, so the model never answers a sound without words.
pub const MIN_SPEECH_MS: u64 = 250;
/// Initiatives in a row that nobody answered, after which Junior waits until someone talks.
pub const MAX_UNANSWERED_INITIATIVES: u32 = 2;
/// Long-term memories put in the prompt each turn, newest first.
const MAX_MEMORIES: usize = 100;
/// How far back the session goes.
pub const SESSION_WINDOW: Duration = Duration::from_secs(60 * 60);
/// Cap on session turns, so a long chat doesn't make every request huge.
pub const MAX_SESSION_TURNS: usize = 30;

/// Session memory: the conversation word for word, for the last [SESSION_WINDOW].
/// Lives only in this process, so a restart starts a new session.
#[derive(Debug, Default)]
pub struct SessionHistory {
    turns: VecDeque<(Instant, Turn)>,
}

impl SessionHistory {
    pub fn push(&mut self, at: Instant, turn: Turn) {
        self.turns.push_back((at, turn));
        if self.turns.len() > MAX_SESSION_TURNS {
            self.turns.pop_front();
        }
    }

    /// The turns from the last [SESSION_WINDOW] before `now`, oldest first. Older ones are dropped.
    pub fn recent(&mut self, now: Instant) -> Vec<Turn> {
        while let Some((at, _)) = self.turns.front()
            && now.duration_since(*at) >= SESSION_WINDOW
        {
            self.turns.pop_front();
        }
        self.turns.iter().map(|(_, turn)| turn.clone()).collect()
    }
}

#[veecle_os::runtime::actor]
pub async fn audio_llm_actor<
    C: AudioPrompt + AudioToText + MemoryClient + LocalListener + Camera + 'static,
>(
    #[init_context] client: C,
    // Not an InitializedReader: the actor must start before the first chunk, so that
    // reminders are said after a restart even if nobody makes a sound.
    mut audio_in: Reader<'_, AudioChunk>,
    mut commands_out: Writer<'_, CommandSequence>,
    mut body_taken_in: Reader<'_, BodyTaken>,
    mut thinking_out: Writer<'_, Thinking>,
    mut sleeping_out: Writer<'_, Sleeping>,
    mut initiative_in: Reader<'_, Initiative>,
    reminders_in: Reader<'_, Reminders>,
    mut reminder_due_in: Reader<'_, ReminderDue>,
    mut reminder_change_out: Writer<'_, ReminderChange>,
    quiet_in: Reader<'_, Quiet>,
) -> std::convert::Infallible {
    let mut session = SessionHistory::default();
    let mut asleep = false;
    let mut unanswered = 0;
    let mut camera_permission = CameraPermission::default();
    let mut change_seq = 0;
    let mut outbox = Outbox::default();

    'turns: loop {
        if asleep {
            let chunk = tokio::select! {
                biased;
                taken = body_taken_in.wait_for_update() => {
                    if let Some(taken) = taken.read_cloned() {
                        outbox.taken(taken.seq);
                        send(&mut outbox, &mut commands_out).await;
                    }
                    continue;
                }
                due = reminder_due_in.wait_for_update() => {
                    let Some(due) = due.read_cloned() else { continue };
                    println!("[AudioLLM] asleep, saying {} reminder(s)", due.reminders.len());
                    outbox.push(fixed_reminders(&due));
                    send(&mut outbox, &mut commands_out).await;
                    continue;
                }
                chunk = audio_in.wait_for_update() => {
                    let Some(chunk) = chunk.read_cloned() else { continue };
                    chunk
                }
            };
            // The transcript is not logged: while asleep, what is said is private.
            match LocalListener::transcribe_locally(&client, &chunk.samples, chunk.sample_rate).await {
                Ok(text) if wake::is_wake_phrase(&text) => {
                    println!("[AudioLLM] woke up");
                    asleep = false;
                    sleeping_out.write(Sleeping { active: false }).await;
                    outbox.push(vec![RobotCommand::SetEmotion { emotion: Emotion::Happy }]);
                    send(&mut outbox, &mut commands_out).await;
                }
                Ok(_) => println!("[AudioLLM] asleep, no wake-up phrase"),
                Err(e) => eprintln!("[AudioLLM] wake listener error: {e}"),
            }
            continue;
        }

        // Fetched while waiting for the user, so it costs no reply time and
        // includes whatever the previous turn stored.
        let memories = match MemoryClient::recent(&client, MAX_MEMORIES).await {
            Ok(m) => m,
            Err(e) => {
                eprintln!("[AudioLLM] mem0 recent error: {e}");
                vec![]
            }
        };
        eprintln!("[AudioLLM] memories: {}", memories.len());

        // A waiting initiative goes first: it was written while Junior was idle (the
        // initiative actor skips busy moments), so it is older than any waiting audio.
        // The executor taking a sequence is not a turn: it doesn't fetch the memories again.
        let chunk = loop { tokio::select! {
            biased;
            taken = body_taken_in.wait_for_update() => {
                if let Some(taken) = taken.read_cloned() {
                    outbox.taken(taken.seq);
                    send(&mut outbox, &mut commands_out).await;
                }
                continue;
            }
            due = reminder_due_in.wait_for_update() => {
                let Some(due) = due.read_cloned() else { continue };
                if quiet_in.read(|q: Option<&Quiet>| q.is_some_and(|q| q.is_quiet(Instant::now()))) {
                    println!("[AudioLLM] quiet, saying {} reminder(s)", due.reminders.len());
                    outbox.push(fixed_reminders(&due));
                    send(&mut outbox, &mut commands_out).await;
                    continue 'turns;
                }
                println!("[AudioLLM] reminding {} reminder(s)", due.reminders.len());

                let history = session.recent(Instant::now());
                let note = reminder::due_note(&due.reminders, Local::now());
                thinking_out.write(Thinking { active: true }).await;
                let result = AudioPrompt::remind(
                    &client, &note, &history, &memories, &current_situation(&reminders_in),
                ).await;
                thinking_out.write(Thinking { active: false }).await;

                let commands = match result {
                    // The reminder is already off the list, so if the model says nothing
                    // (e.g. only an emotion), the fixed sentence makes sure it is heard.
                    Ok(commands) if spoken_text(&commands).is_some() => {
                        let (commands, _) = reminder::split(commands, false, Local::now());
                        camera::gate(commands, false, &mut camera_permission, Instant::now()).0
                    }
                    Ok(_) => fixed_reminders(&due),
                    Err(e) => {
                        eprintln!("[AudioLLM] remind error: {e}");
                        fixed_reminders(&due)
                    }
                };
                let junior = spoken_text(&commands);
                outbox.push(commands);
                send(&mut outbox, &mut commands_out).await;
                let turn = Turn { user: None, junior };
                eprintln!("[AudioLLM] reminded: {turn:?}");
                session.push(Instant::now(), turn);
                continue 'turns;
            }
            initiative = initiative_in.wait_for_update() => {
                let Some(initiative) = initiative.read_cloned() else { continue };
                if unanswered >= MAX_UNANSWERED_INITIATIVES {
                    println!("[AudioLLM] initiative skipped: {unanswered} in a row unanswered");
                    continue;
                }
                unanswered += 1;
                println!("[AudioLLM] taking the initiative after {} min", initiative.idle_minutes);

                let history = session.recent(Instant::now());
                thinking_out.write(Thinking { active: true }).await;
                let result = AudioPrompt::initiate(
                    &client, initiative.idle_minutes, &history, &memories, &current_situation(&reminders_in),
                ).await;
                thinking_out.write(Thinking { active: false }).await;

                match result {
                    Ok(commands) => {
                        let (commands, _) = reminder::split(commands, false, Local::now());
                        let (commands, look) =
                            camera::gate(commands, false, &mut camera_permission, Instant::now());
                        let junior = spoken_text(&commands);
                        let goes_to_sleep = commands.iter().any(|c| matches!(c, RobotCommand::Sleep));
                        outbox.push(commands);
                        send(&mut outbox, &mut commands_out).await;
                        if junior.is_some() {
                            let turn = Turn { user: None, junior };
                            eprintln!("[AudioLLM] initiative: {turn:?}");
                            session.push(Instant::now(), turn);
                        }
                        if look {
                            take_a_look(&client, &mut session, &memories, &current_situation(&reminders_in),
                                &mut camera_permission, &mut outbox, &mut commands_out, &mut thinking_out).await;
                        }
                        if goes_to_sleep {
                            println!("[AudioLLM] going to sleep");
                            asleep = true;
                            sleeping_out.write(Sleeping { active: true }).await;
                        }
                    }
                    Err(e) => eprintln!("[AudioLLM] initiative error: {e}"),
                }
                continue 'turns;
            }
            // The camera window ended: say so, like when it started.
            () = camera_turns_off(camera_permission.until()) => {
                camera_permission.stop();
                println!("[Camera] turned off: time is up");
                outbox.push(vec![RobotCommand::Notice { body: camera::CAMERA_OFF.into() }]);
                send(&mut outbox, &mut commands_out).await;
                continue 'turns;
            }
            chunk = audio_in.wait_for_update() => {
                let Some(chunk) = chunk.read_cloned() else { continue };
                break chunk;
            }
        } };
        // If the check fails, the chunk still goes to the model: better a reply to noise
        // than a deaf robot.
        match LocalListener::speech_ms(&client, &chunk.samples, chunk.sample_rate).await {
            Ok(ms) if ms < MIN_SPEECH_MS => {
                println!("[AudioLLM] no speech ({ms} ms), chunk seq={} dropped", chunk.seq);
                continue;
            }
            Ok(_) => {}
            Err(e) => eprintln!("[AudioLLM] speech check error: {e}"),
        }
        // Someone talked: Junior may take the initiative again later.
        unanswered = 0;
        println!("[AudioLLM] processing chunk seq={} samples={}", chunk.seq, chunk.samples.len());
        veecle_os::telemetry::info!(
            "AudioLLM: processing chunk",
            seq = format!("{}", chunk.seq)
        );
        let history = session.recent(Instant::now());
        let situation = current_situation(&reminders_in);

        // Transcription runs alongside the request but is only awaited after the commands
        // are out, so it never delays the reply (it is usually, but not always, faster).
        let transcription = AudioToText::transcribe(&client, &chunk.samples, chunk.sample_rate);
        tokio::pin!(transcription);
        let mut transcript = None;

        thinking_out.write(Thinking { active: true }).await;
        let result = {
            let ask = AudioPrompt::ask(
                &client,
                &chunk.samples,
                chunk.sample_rate,
                &history,
                &memories,
                &situation,
            );
            tokio::pin!(ask);
            loop {
                tokio::select! {
                    result = &mut ask => break result,
                    text = &mut transcription, if transcript.is_none() => transcript = Some(text),
                }
            }
        };
        thinking_out.write(Thinking { active: false }).await;

        match result {
            Ok(commands) => {
                veecle_os::telemetry::info!(
                    "AudioLLM: commands received",
                    count = format!("{}", commands.len())
                );
                let (commands, look) =
                    camera::gate(commands, true, &mut camera_permission, Instant::now());

                let (commands, mut change) = reminder::split(commands, true, Local::now());
                let changes_reminders = !change.is_empty();
                if changes_reminders {
                    change_seq += 1;
                    change.seq = change_seq;
                    reminder_change_out.write(change).await;
                }

                let junior = spoken_text(&commands);
                let goes_to_sleep = commands.iter().any(|c| matches!(c, RobotCommand::Sleep));

                outbox.push(commands);
                send(&mut outbox, &mut commands_out).await;

                // Junior is already acting; finishing the transcript and storing the turn
                // doesn't hold up the reply.
                let transcript = match transcript {
                    Some(text) => text,
                    None => transcription.await,
                };
                let user = match transcript {
                    Ok(text) if !text.is_empty() => Some(text),
                    Ok(_) => None,
                    Err(e) => {
                        eprintln!("[AudioLLM] transcription error: {e}");
                        None
                    }
                };
                let turn = Turn { user, junior };

                if turn.user.is_some() || turn.junior.is_some() {
                    // Reminders live in their own list; in mem0 they would never expire and
                    // look like open reminders long after they were said or cancelled.
                    if changes_reminders {
                        eprintln!("[AudioLLM] remembering for this session only: {turn:?}");
                    } else {
                        eprintln!("[AudioLLM] remembering: {turn:?}");
                        if let Err(e) = MemoryClient::add(&client, &turn).await {
                            eprintln!("[AudioLLM] mem0 add error: {e}");
                        }
                    }
                    session.push(Instant::now(), turn);
                }

                if look {
                    take_a_look(&client, &mut session, &memories, &current_situation(&reminders_in),
                        &mut camera_permission, &mut outbox, &mut commands_out, &mut thinking_out).await;
                }

                // This turn still runs (e.g. "buenas noches"); from the next chunk on, Junior sleeps.
                if goes_to_sleep {
                    println!("[AudioLLM] going to sleep");
                    asleep = true;
                    sleeping_out.write(Sleeping { active: true }).await;
                }
            }
            Err(e) => {
                eprintln!("[AudioLLM] error: {e}");
                veecle_os::telemetry::error!("AudioLLM: request error", error = format!("{e}"))
            }
        }
    }
}

/// Takes a photo, lets the model react to it, and keeps the photo with the reaction for
/// audit. The reaction can't look again, allow the camera or change reminders: it isn't
/// someone talking.
#[allow(clippy::too_many_arguments)]
async fn take_a_look<C: AudioPrompt + Camera>(
    client: &C,
    session: &mut SessionHistory,
    memories: &[String],
    situation: &str,
    camera_permission: &mut CameraPermission,
    outbox: &mut Outbox<Vec<RobotCommand>>,
    commands_out: &mut Writer<'_, CommandSequence>,
    thinking_out: &mut Writer<'_, Thinking>,
) {
    let jpeg = match Camera::capture(client).await {
        Ok(jpeg) => jpeg,
        Err(e) => {
            eprintln!("[Camera] capture error: {e}");
            return;
        }
    };
    println!("[Camera] took a photo ({} bytes)", jpeg.len());

    let history = session.recent(Instant::now());
    thinking_out.write(Thinking { active: true }).await;
    let result = AudioPrompt::look(client, &jpeg, &history, memories, situation).await;
    thinking_out.write(Thinking { active: false }).await;

    let junior = match result {
        Ok(commands) => {
            let (commands, _) = reminder::split(commands, false, Local::now());
            let (commands, _) = camera::gate(commands, false, camera_permission, Instant::now());
            let junior = spoken_text(&commands);
            outbox.push(commands);
            send(outbox, commands_out).await;
            junior
        }
        Err(e) => {
            eprintln!("[AudioLLM] look error: {e}");
            None
        }
    };
    if let Err(e) = Camera::record(client, &jpeg, junior.as_deref()).await {
        eprintln!("[Camera] could not keep the photo: {e}");
    }
    if junior.is_some() {
        let turn = Turn { user: None, junior };
        eprintln!("[AudioLLM] look: {turn:?}");
        session.push(Instant::now(), turn);
    }
}

/// Writes the next waiting sequence, if the executor took the previous one.
async fn send(outbox: &mut Outbox<Vec<RobotCommand>>, commands_out: &mut Writer<'_, CommandSequence>) {
    if let Some((seq, commands)) = outbox.next() {
        commands_out.write(CommandSequence { commands, seq }).await;
    }
}

/// Resolves when the camera window ends; never, if the camera is off.
async fn camera_turns_off(until: Option<Instant>) {
    match until {
        Some(until) => tokio::time::sleep_until(until.into()).await,
        None => std::future::pending().await,
    }
}

/// The time now and the open reminders, for the prompt.
fn current_situation(reminders_in: &Reader<'_, Reminders>) -> String {
    reminders_in.read(|r: Option<&Reminders>| {
        reminder::situation(Local::now(), r.map(|r| r.list.as_slice()).unwrap_or_default())
    })
}

/// The due reminders as fixed sentences in the system voice, for when Junior can't say them.
fn fixed_reminders(due: &ReminderDue) -> Vec<RobotCommand> {
    due.reminders
        .iter()
        .map(|r| RobotCommand::Notice { body: reminder::fixed_sentence(r) })
        .collect()
}

/// Everything said in this turn, in both voices, joined into one line.
fn spoken_text(commands: &[RobotCommand]) -> Option<String> {
    let said: Vec<&str> = commands
        .iter()
        .filter_map(|c| match c {
            RobotCommand::Speak { body } | RobotCommand::Notice { body } => Some(body.as_str()),
            _ => None,
        })
        .collect();
    (!said.is_empty()).then(|| said.join(" "))
}
