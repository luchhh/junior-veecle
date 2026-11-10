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
/// After a `sleep` action, Junior is asleep: each chunk is only transcribed on the
/// robot (LocalListener) and checked for the wake-up phrase. Nothing goes to the cloud,
/// no commands run, and nothing is remembered until Junior wakes up.
use std::collections::VecDeque;
use std::time::{Duration, Instant};

use junior_protocol::Emotion;
use veecle_os::runtime::{InitializedReader, Reader, Writer};

use crate::llm_client::{AudioPrompt, AudioToText, MemoryClient, Turn, LocalListener};
use crate::types::{AudioChunk, CommandSequence, Initiative, RobotCommand, Sleeping, Thinking};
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
    C: AudioPrompt + AudioToText + MemoryClient + LocalListener + 'static,
>(
    #[init_context] client: C,
    mut audio_in: InitializedReader<'_, AudioChunk>,
    mut commands_out: Writer<'_, CommandSequence>,
    mut thinking_out: Writer<'_, Thinking>,
    mut sleeping_out: Writer<'_, Sleeping>,
    mut initiative_in: Reader<'_, Initiative>,
) -> std::convert::Infallible {
    let mut session = SessionHistory::default();
    let mut asleep = false;
    let mut unanswered = 0;

    loop {
        if asleep {
            let chunk = audio_in.wait_for_update().await.read_cloned();
            // The transcript is not logged: while asleep, what is said is private.
            match LocalListener::transcribe_locally(&client, &chunk.samples, chunk.sample_rate).await {
                Ok(text) if wake::is_wake_phrase(&text) => {
                    println!("[AudioLLM] woke up");
                    asleep = false;
                    sleeping_out.write(Sleeping { active: false }).await;
                    let hello = RobotCommand::SetEmotion { emotion: Emotion::Happy };
                    commands_out
                        .write(CommandSequence { commands: vec![hello], seq: chunk.seq })
                        .await;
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
        let chunk = tokio::select! {
            biased;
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
                let result =
                    AudioPrompt::initiate(&client, initiative.idle_minutes, &history, &memories).await;
                thinking_out.write(Thinking { active: false }).await;

                match result {
                    Ok(commands) => {
                        let junior = spoken_text(&commands);
                        let goes_to_sleep = commands.iter().any(|c| matches!(c, RobotCommand::Sleep));
                        commands_out
                            .write(CommandSequence { commands, seq: initiative.seq })
                            .await;
                        if junior.is_some() {
                            let turn = Turn { user: None, junior };
                            eprintln!("[AudioLLM] initiative: {turn:?}");
                            session.push(Instant::now(), turn);
                        }
                        if goes_to_sleep {
                            println!("[AudioLLM] going to sleep");
                            asleep = true;
                            sleeping_out.write(Sleeping { active: true }).await;
                        }
                    }
                    Err(e) => eprintln!("[AudioLLM] initiative error: {e}"),
                }
                continue;
            }
            chunk = audio_in.wait_for_update() => chunk.read_cloned(),
        };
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

                let junior = spoken_text(&commands);
                let goes_to_sleep = commands.iter().any(|c| matches!(c, RobotCommand::Sleep));

                commands_out
                    .write(CommandSequence { commands, seq: chunk.seq })
                    .await;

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
                    eprintln!("[AudioLLM] remembering: {turn:?}");
                    if let Err(e) = MemoryClient::add(&client, &turn).await {
                        eprintln!("[AudioLLM] mem0 add error: {e}");
                    }
                    session.push(Instant::now(), turn);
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

/// Everything Junior says in this turn, joined into one line.
fn spoken_text(commands: &[RobotCommand]) -> Option<String> {
    let said: Vec<&str> = commands
        .iter()
        .filter_map(|c| match c {
            RobotCommand::Speak { body } => Some(body.as_str()),
            _ => None,
        })
        .collect();
    (!said.is_empty()).then(|| said.join(" "))
}
