/// Junior — Whisper pipeline entry point.
///
/// Data flow:
///   AudioChunk → [stt_actor] → TranscribedText → [llm_actor] → BodyCommands
///                                                              → [command_executor_actor]
///   [command_executor_actor] → BodyTaken → [llm_actor]
///   CaptureState ←──────────────────────────────────────────────────────────────
///   CaptureState, Thinking, VoiceActivity, EmotionCue → [display_actor] → LED face
use junior_veecle::features::{
    body::CommandExecutorActor,
    face::DisplayActor,
    hearing::AudioCaptureActor,
    whisper::{LlmActor, SttActor},
};
use junior_veecle::clients::OpenAiClient;

#[veecle_os::osal::std::main(telemetry = true)]
async fn main() {
    dotenvy::dotenv().ok();
    veecle_os::telemetry::info!("Junior starting", pipeline = "whisper");

    veecle_os::runtime::execute! {
        store: [
            junior_veecle::features::hearing::AudioChunk,
            junior_veecle::features::whisper::TranscribedText,
            junior_veecle::features::body::BodyCommands,
            junior_veecle::features::body::BodyTaken,
            junior_veecle::features::hearing::CaptureState,
            junior_veecle::features::junior::Thinking,
            junior_veecle::features::hearing::VoiceActivity,
            junior_veecle::features::body::EmotionCue,
            junior_veecle::features::junior::Sleeping,
        ],

        actors: [
            AudioCaptureActor,
            SttActor<OpenAiClient>: OpenAiClient::from_env(),
            LlmActor<OpenAiClient>: OpenAiClient::from_env(),
            CommandExecutorActor,
            DisplayActor,
        ],
    }
    .await;
}
