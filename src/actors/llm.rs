/// LLM actor (Whisper pipeline).
///
/// Reads transcribed text, asks the AI model to generate commands via tool
/// calls, and publishes the command sequence to the Store.
/// Thinking is set for as long as the request is in flight.
/// This pipeline has no sleep mode: it reports Junior as awake once, for the LED face.
/// Like the audio pipeline, the commands go out through an [Outbox].
use veecle_os::runtime::{InitializedReader, Reader, Writer};

use crate::llm_client::TextPrompt;
use crate::outbox::Outbox;
use crate::types::{BodyTaken, CommandSequence, Sleeping, Thinking, TranscribedText};

#[veecle_os::runtime::actor]
pub async fn llm_actor<C: TextPrompt + 'static>(
    #[init_context] client: C,
    mut text_in: InitializedReader<'_, TranscribedText>,
    mut commands_out: Writer<'_, CommandSequence>,
    mut body_taken_in: Reader<'_, BodyTaken>,
    mut thinking_out: Writer<'_, Thinking>,
    mut sleeping_out: Writer<'_, Sleeping>,
) -> std::convert::Infallible {
    sleeping_out.write(Sleeping { active: false }).await;
    let mut outbox = Outbox::default();

    loop {
        let input = tokio::select! {
            taken = body_taken_in.wait_for_update() => {
                if let Some(taken) = taken.read_cloned() {
                    outbox.taken(taken.seq);
                }
                if let Some((seq, commands)) = outbox.next() {
                    commands_out.write(CommandSequence { commands, seq }).await;
                }
                continue;
            }
            input = text_in.wait_for_update() => input.read_cloned(),
        };
        veecle_os::telemetry::info!("LLM: sending text", text = format!("{}", input.text));

        thinking_out.write(Thinking { active: true }).await;
        let result = client.ask(&input.text).await;
        thinking_out.write(Thinking { active: false }).await;

        match result {
            Ok(commands) => {
                veecle_os::telemetry::info!(
                    "LLM: commands received",
                    count = format!("{}", commands.len())
                );
                outbox.push(commands);
                if let Some((seq, commands)) = outbox.next() {
                    commands_out.write(CommandSequence { commands, seq }).await;
                }
            }
            Err(e) => veecle_os::telemetry::error!("LLM: request error", error = format!("{e}")),
        }
    }
}
