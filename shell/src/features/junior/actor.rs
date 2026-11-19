/// Junior actor (Audio pipeline): the shell around [Junior].
///
/// It turns what happens into an [Event], lets the core decide ([Junior::start_turn], then
/// [Junior::finish_turn]), and does the I/O: the model, the local listener, the camera, and
/// the slots. It has no product rules of its own.
///
/// - A raw AudioChunk goes to the AI model directly, after the local VAD checked it for
///   human speech. The same audio is transcribed in parallel; the transcript completes the
///   turn in the session.
/// - Every turn of the session goes to the memory actor as a rough note ([Remembered]). What
///   Junior remembers of the user comes back from it ([Memory]), for the prompt.
/// - An [Initiative] (nobody talked to Junior for a while) lets the model start something.
/// - A [ReminderDue] lets the model say the reminders in its own words. While quiet or
///   asleep, a fixed sentence is said in the system voice instead, without the model.
/// - A look takes a photo and lets the model react to it; the photo is kept on the robot
///   for audit. When the camera window ends, Junior says so.
/// - While asleep, each chunk is only transcribed on the robot (LocalListener) and checked
///   for the wake-up phrase. Nothing goes to the cloud. Audio where the phrase was heard is
///   kept on the robot, to check the wake-ups.
/// - During a meeting on the calendar ([Agenda]), Junior sleeps, so the meeting never goes to
///   the cloud; it wakes up by itself when the meeting ends. A reminder due in a meeting is
///   only "Recordatorio.", and goes back to the reminder actor for after the meeting.
/// - Before an event on the calendar (5 minutes, an hour if it has a place, or what its
///   description asks for), the model tells the user it is coming; while quiet or asleep, a
///   fixed sentence. In a meeting, only "Evento.", and the alert waits for its end.
///
/// Thinking is set for as long as a request is in flight. The commands go out through an
/// [Outbox]: they wait until the executor took the previous ones, so a quick second plan
/// (e.g. the reaction to a photo) never overwrites one the executor is still busy with.
use std::time::{Duration, Instant};

use chrono::{DateTime, Local};
use junior_core::{
    Ask, BodyCommand, Event, Junior, Note, Now, Plan, Prompt, Reply, ReminderChange as Change, Step,
    Then,
};
use veecle_os::runtime::{Reader, Writer};

use crate::clients::{AudioPrompt, AudioToText, Camera, ClientError, LocalListener};
use crate::outbox::Outbox;
use crate::features::body::{BodyCommands, BodyTaken};
use crate::features::hearing::AudioChunk;
use crate::features::initiative::Initiative;
use super::{Availability, Sleeping, Thinking};
use crate::features::reminders::{ReminderChange, ReminderDue, Reminders};
use crate::features::calendar::Agenda;
use crate::features::memory::{Memory, Remembered, RememberedTaken};

#[veecle_os::runtime::actor]
pub async fn junior_actor<
    C: AudioPrompt + AudioToText + LocalListener + Camera + 'static,
>(
    #[init_context] client: C,
    // Not an InitializedReader: the actor must start before the first chunk, so that
    // reminders are said after a restart even if nobody makes a sound.
    mut audio_in: Reader<'_, AudioChunk>,
    commands_out: Writer<'_, BodyCommands>,
    body_taken_in: Reader<'_, BodyTaken>,
    thinking_out: Writer<'_, Thinking>,
    sleeping_out: Writer<'_, Sleeping>,
    mut initiative_in: Reader<'_, Initiative>,
    reminders_in: Reader<'_, Reminders>,
    mut reminder_due_in: Reader<'_, ReminderDue>,
    reminder_change_out: Writer<'_, ReminderChange>,
    availability_out: Writer<'_, Availability>,
    agenda_in: Reader<'_, Agenda>,
    remembered_out: Writer<'_, Remembered>,
    remembered_taken_in: Reader<'_, RememberedTaken>,
    memory_in: Reader<'_, Memory>,
) -> std::convert::Infallible {
    let mut junior = Junior::default();
    let mut shell = Shell {
        client: &client,
        commands_out,
        body_taken_in,
        outbox: Outbox::default(),
        thinking_out,
        sleeping_out,
        asleep: false,
        availability_out,
        availability: Default::default(),
        reminders_in,
        reminder_change_out,
        change_seq: 0,
        agenda_in,
        remembered_out,
        remembered_taken_in,
        notes: Outbox::default(),
        memory_in,
        restored: false,
    };

    loop {
        // A waiting initiative goes first: it was written while Junior was idle (the
        // initiative actor skips busy moments), so it is older than any waiting audio.
        let (event, payload) = loop { tokio::select! {
            biased;
            _ = shell.body_taken_in.wait_for_update() => {
                shell.send().await;
                continue;
            }
            _ = shell.remembered_taken_in.wait_for_update() => {
                shell.send_notes().await;
                continue;
            }
            agenda = shell.agenda_in.wait_for_update() => {
                junior.set_agenda(agenda.read_cloned().map(|a| a.events), Local::now());
                continue;
            }
            // Before the reminders: when a meeting ends, Junior wakes up before it says them.
            event = at_calendar_time(junior.next_calendar_event(Local::now())) => break (event, Payload::None),
            due = reminder_due_in.wait_for_update() => {
                let Some(due) = due.read_cloned() else { continue };
                break (Event::ReminderDue(due.reminders), Payload::None);
            }
            initiative = initiative_in.wait_for_update() => {
                let Some(initiative) = initiative.read_cloned() else { continue };
                break (Event::NobodyTalked { minutes: initiative.idle_minutes, roll: initiative.roll }, Payload::None);
            }
            () = camera_turns_off(junior.camera_until()) => break (Event::CameraTimedOut, Payload::None),
            chunk = audio_in.wait_for_update() => {
                let Some(chunk) = chunk.read_cloned() else { continue };
                // Asleep, the core only checks the wake-up phrase: no need for the VAD. If the
                // check fails, the chunk still goes to the model: better a reply to noise than
                // a deaf robot.
                let speech_ms = if junior.is_asleep() {
                    None
                } else {
                    match LocalListener::speech_ms(&client, &chunk.samples, chunk.sample_rate).await {
                        Ok(ms) => Some(ms),
                        Err(e) => {
                            eprintln!("[Junior] speech check error: {e}");
                            None
                        }
                    }
                };
                break (Event::UserSpoke { speech_ms }, Payload::Audio(chunk));
            }
        } };
        shell.run(&mut junior, event, payload).await;
    }
}

/// What an event carries that the core doesn't need.
enum Payload {
    None,
    Audio(AudioChunk),
    Photo(Vec<u8>),
}

/// The I/O around the core: the clients and the slots the junior actor writes.
struct Shell<'a, C> {
    client: &'a C,
    commands_out: Writer<'a, BodyCommands>,
    /// What the executor took, read by `send`.
    body_taken_in: Reader<'a, BodyTaken>,
    outbox: Outbox<Vec<BodyCommand>>,
    thinking_out: Writer<'a, Thinking>,
    sleeping_out: Writer<'a, Sleeping>,
    /// The last value written to `sleeping_out`.
    asleep: bool,
    availability_out: Writer<'a, Availability>,
    /// The last value written to `availability_out`.
    availability: junior_core::Availability,
    reminders_in: Reader<'a, Reminders>,
    reminder_change_out: Writer<'a, ReminderChange>,
    change_seq: u64,
    agenda_in: Reader<'a, Agenda>,
    remembered_out: Writer<'a, Remembered>,
    /// What the memory actor took, read by `send_notes`.
    remembered_taken_in: Reader<'a, RememberedTaken>,
    notes: Outbox<Vec<Note>>,
    memory_in: Reader<'a, Memory>,
    /// Whether the session was brought back from the notes, once after startup.
    restored: bool,
}

impl<C: AudioPrompt + AudioToText + LocalListener + Camera> Shell<'_, C> {
    /// Runs the turn an event starts, and the turns that follow from it (a look, a wake-up
    /// check), until there is nothing left to do.
    async fn run(&mut self, junior: &mut Junior, mut event: Event, mut payload: Payload) {
        self.restore(junior);
        loop {
            let reminders = self.reminders_in.read(|r: Option<&Reminders>| r.map(|r| r.list.clone()));
            junior.set_open_reminders(reminders.unwrap_or_default());
            if let Some(lists) = self.memory_in.read(|m: Option<&Memory>| m.map(|m| m.lists.clone())) {
                junior.set_memory(lists);
            }

            let heard = match &event {
                Event::HeardWhileAsleep(heard) => Some(heard.clone()),
                _ => None,
            };
            let next = match junior.start_turn(event, now()) {
                Step::Nothing => None,
                Step::Say(plan) => {
                    self.body(plan.body).await;
                    self.reminders(plan.reminders).await;
                    None
                }
                Step::CheckWakePhrase => self.check_wake_phrase(&payload).await,
                Step::HeardWakePhrase(plan) => {
                    let woke_up = plan.is_some();
                    if let Some(plan) = plan {
                        self.body(plan.body).await;
                        self.reminders(plan.reminders).await;
                    }
                    if let (Some(heard), Payload::Audio(chunk)) = (&heard, &payload) {
                        let kept = LocalListener::record_wake(self.client, &chunk.samples, chunk.sample_rate, heard, woke_up);
                        if let Err(e) = kept.await {
                            eprintln!("[Junior] can't keep the wake-up phrase audio: {e}");
                        }
                    }
                    None
                }
                Step::AskModel(prompt) if prompt.ask == Ask::Audio => match &payload {
                    Payload::Audio(chunk) => self.answer(junior, prompt, chunk).await,
                    _ => None,
                },
                Step::AskModel(prompt) => self.ask(junior, prompt, &payload).await,
            };

            // After each turn, others see whether Junior sleeps (the face) and whether it may
            // talk (the initiative actor).
            if junior.is_asleep() != self.asleep {
                self.asleep = junior.is_asleep();
                self.sleeping_out.write(Sleeping { active: self.asleep }).await;
            }
            if junior.availability() != self.availability {
                self.availability = junior.availability();
                self.availability_out.write(Availability(self.availability)).await;
            }
            let notes = junior.take_notes();
            if !notes.is_empty() {
                self.notes.push(notes);
                self.send_notes().await;
            }

            let Some(next) = next else { return };
            (event, payload) = next;
        }
    }

    /// Transcribes the audio on the robot only, for the wake-up phrase.
    async fn check_wake_phrase(&mut self, payload: &Payload) -> Option<(Event, Payload)> {
        let Payload::Audio(chunk) = payload else { return None };
        match LocalListener::transcribe_locally(self.client, &chunk.samples, chunk.sample_rate).await {
            // The audio goes along, to be kept if it has the wake-up phrase.
            Ok(heard) => Some((Event::HeardWhileAsleep(heard), Payload::Audio(chunk.clone()))),
            Err(e) => {
                eprintln!("[Junior] wake listener error: {e}");
                None
            }
        }
    }

    /// A voice turn: the model answers the audio while it is transcribed. The transcript is
    /// only awaited after the commands are out, so it never delays the reply.
    async fn answer(
        &mut self,
        junior: &mut Junior,
        prompt: Prompt,
        chunk: &AudioChunk,
    ) -> Option<(Event, Payload)> {
        println!("[Junior] processing chunk seq={} samples={}", chunk.seq, chunk.samples.len());
        veecle_os::telemetry::info!("Junior: processing chunk", seq = format!("{}", chunk.seq));

        // It is usually, but not always, faster than the model.
        let transcription = AudioToText::transcribe(self.client, &chunk.samples, chunk.sample_rate);
        tokio::pin!(transcription);
        let mut transcript = None;

        self.thinking_out.write(Thinking { active: true }).await;
        let result = {
            let ask = AudioPrompt::ask(
                self.client,
                &chunk.samples,
                chunk.sample_rate,
                &prompt.history,
                &prompt.memory,
                &prompt.context,
            );
            tokio::pin!(ask);
            loop {
                tokio::select! {
                    result = &mut ask => break result,
                    text = &mut transcription, if transcript.is_none() => transcript = Some(text),
                }
            }
        };
        self.thinking_out.write(Thinking { active: false }).await;

        let plan = match result {
            Ok(reply) => junior.finish_turn(reply, now()),
            Err(e) => {
                eprintln!("[Junior] error: {e}");
                veecle_os::telemetry::error!("Junior: request error", error = format!("{e}"));
                junior.model_failed(now());
                return None;
            }
        };
        veecle_os::telemetry::info!("Junior: commands received", count = format!("{}", plan.body.len()));
        self.body(plan.body).await;
        self.reminders(plan.reminders).await;

        let transcript = match transcript {
            Some(text) => text,
            None => transcription.await,
        };
        let user = match transcript {
            Ok(text) if !text.is_empty() => Some(text),
            Ok(_) => None,
            Err(e) => {
                eprintln!("[Junior] transcription error: {e}");
                None
            }
        };
        if let Some(turn) = junior.add_transcript(user, now()) {
            eprintln!("[Junior] remembering: {turn:?}");
        }

        self.then(plan.then).await
    }

    /// A turn without the user's audio: an initiative, due reminders or a photo.
    async fn ask(
        &mut self,
        junior: &mut Junior,
        prompt: Prompt,
        payload: &Payload,
    ) -> Option<(Event, Payload)> {
        let Prompt { ask, history, memory, context } = prompt;
        let client = self.client;

        self.thinking_out.write(Thinking { active: true }).await;
        let result = match (&ask, payload) {
            (Ask::Initiative { idle_minutes, kind, note }, _) => {
                println!("[Junior] taking the initiative after {idle_minutes} min: {}", kind.as_deref().unwrap_or("any"));
                AudioPrompt::initiate(client, note, &history, &memory, &context).await
            }
            (Ask::Reminders { note } | Ask::Upcoming { note }, _) => AudioPrompt::remind(client, note, &history, &memory, &context).await,
            (Ask::Photo, Payload::Photo(jpeg)) => AudioPrompt::look(client, jpeg, &history, &memory, &context).await,
            (Ask::Audio | Ask::Photo, _) => Err(format!("nothing to send for {ask:?}").into()),
        };
        self.thinking_out.write(Thinking { active: false }).await;

        // A model that answered with nothing still counts as Junior doing something.
        let answered = result.is_ok();
        let plan = plan(junior, &ask, result);
        let said = plan.said();
        if answered || !plan.body.is_empty() {
            eprintln!("[Junior] {ask:?}: {said:?}");
            self.body(plan.body).await;
        }
        if let Payload::Photo(jpeg) = payload
            && let Err(e) = Camera::record(client, jpeg, said.as_deref()).await
        {
            eprintln!("[Camera] could not keep the photo: {e}");
        }

        self.then(plan.then).await
    }

    /// Carries out `then`; a look comes back as the next event.
    async fn then(&mut self, then: Then) -> Option<(Event, Payload)> {
        match then {
            Then::Look => match Camera::capture(self.client).await {
                Ok(jpeg) => {
                    println!("[Camera] took a photo ({} bytes)", jpeg.len());
                    Some((Event::PhotoTaken, Payload::Photo(jpeg)))
                }
                Err(e) => {
                    eprintln!("[Camera] capture error: {e}");
                    None
                }
            },
            // Junior already sleeps; `run` tells the others.
            Then::Sleep | Then::Nothing => None,
        }
    }

    /// Sends commands to the executor, through the outbox.
    async fn body(&mut self, commands: Vec<BodyCommand>) {
        self.outbox.push(commands);
        self.send().await;
    }

    /// Writes the next waiting commands, if the executor took the previous ones. It reads
    /// what the executor took without waiting, so commands pushed in the middle of a turn
    /// (e.g. the reaction to a photo, after the reply) go out at once, not after the turn.
    async fn send(&mut self) {
        let taken = self.body_taken_in.read(|t: Option<&BodyTaken>| t.map_or(0, |t| t.seq));
        self.outbox.taken(taken);
        if let Some((seq, commands)) = self.outbox.to_write() {
            self.commands_out.write(BodyCommands { commands, seq }).await;
        }
    }

    /// Brings back the last hour of conversation after a restart, once the memory actor
    /// published it (at startup, so usually before the first turn; if a turn came first, the
    /// session still puts the restored turns before it).
    fn restore(&mut self, junior: &mut Junior) {
        if self.restored {
            return;
        }
        let Some(session) = self.memory_in.read(|m: Option<&Memory>| m.map(|m| m.session.clone())) else {
            return;
        };
        self.restored = true;
        if !session.is_empty() {
            println!("[Junior] session restored: {} turns", session.len());
            junior.restore_session(&session, now());
        }
    }

    /// Writes the next waiting notes, if the memory actor took the previous ones.
    async fn send_notes(&mut self) {
        let taken = self.remembered_taken_in.read(|t: Option<&RememberedTaken>| t.map_or(0, |t| t.seq));
        self.notes.taken(taken);
        if let Some((seq, notes)) = self.notes.to_write() {
            self.remembered_out.write(Remembered { notes, seq }).await;
        }
    }

    async fn reminders(&mut self, change: Change) {
        if change.is_empty() {
            return;
        }
        self.change_seq += 1;
        self.reminder_change_out.write(ReminderChange { change, seq: self.change_seq }).await;
    }
}

/// The plan for the model's answer, or for its failure (a due reminder is still said).
fn plan(junior: &mut Junior, ask: &Ask, result: Result<Reply, ClientError>) -> Plan {
    match result {
        Ok(reply) => junior.finish_turn(reply, now()),
        Err(e) => {
            eprintln!("[Junior] {ask:?} error: {e}");
            junior.model_failed(now())
        }
    }
}

fn now() -> Now {
    Now { instant: Instant::now(), local: Local::now() }
}

/// Resolves with the calendar's event (a meeting starts or ends, an alert) at its time; never,
/// without one. Wall-clock time, so it never sleeps more than a minute at once: a clock jump
/// (e.g. the time sync after a boot) costs at most that.
async fn at_calendar_time(next: Option<(DateTime<Local>, Event)>) -> Event {
    let Some((at, event)) = next else { return std::future::pending().await };
    while let Ok(left) = (at - Local::now()).to_std() {
        if left.is_zero() {
            break;
        }
        tokio::time::sleep(left.min(Duration::from_secs(60))).await;
    }
    event
}

/// Resolves when the camera window ends; never, if the camera is off.
async fn camera_turns_off(until: Option<Instant>) {
    match until {
        Some(until) => tokio::time::sleep_until(until.into()).await,
        None => std::future::pending().await,
    }
}
