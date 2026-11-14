/// Junior — Audio pipeline entry point.
///
/// GPT-4o Audio handles STT + LLM in a single API call.
///
/// Data flow:
///   AudioChunk → [audio_llm_actor] → CommandSequence → [command_executor_actor]
///   [command_executor_actor] → BodyTaken → [audio_llm_actor]
///   CaptureState ←──────────────────────────────────────────────────────────────
///   CaptureState, Thinking, VoiceActivity, EmotionCue, Sleeping → [display_actor] → LED face
///   CommandSequence, Sleeping, Thinking, VoiceActivity → [initiative_actor] → Initiative → [audio_llm_actor]
///   ReminderChange → [reminder_actor] → Reminders, ReminderDue → [audio_llm_actor]
///   [command_executor_actor] → Quiet → [audio_llm_actor], [initiative_actor]
use junior_veecle::actors::{
    audio_capture::AudioCaptureActor,
    audio_llm::AudioLlmActor,
    command_executor::CommandExecutorActor,
    display::DisplayActor,
    initiative::InitiativeActor,
    reminders::ReminderActor,
};
use junior_veecle::llm_client::{LocalListenerClient, Mem0Client, MemoryAwareClient, OpenAiClient};
use junior_veecle::osal::camera::V4l2Camera;

#[veecle_os::osal::std::main(telemetry = false)]
async fn main() {
    dotenvy::dotenv().ok();
    veecle_os::telemetry::info!("Junior starting", pipeline = "audio");

    veecle_os::runtime::execute! {
        store: [
            junior_veecle::types::AudioChunk,
            junior_veecle::types::CommandSequence,
            junior_veecle::types::BodyTaken,
            junior_veecle::types::CaptureState,
            junior_veecle::types::Thinking,
            junior_veecle::types::VoiceActivity,
            junior_veecle::types::EmotionCue,
            junior_veecle::types::Sleeping,
            junior_veecle::types::Initiative,
            junior_veecle::types::ReminderChange,
            junior_veecle::types::Reminders,
            junior_veecle::types::ReminderDue,
            junior_veecle::types::Quiet,
        ],

        actors: [
            AudioCaptureActor,
            AudioLlmActor<MemoryAwareClient<OpenAiClient, Mem0Client, LocalListenerClient, V4l2Camera>>: MemoryAwareClient {
                audio: OpenAiClient::from_env(),
                memory: Mem0Client::from_env(),
                local: LocalListenerClient::from_env(),
                camera: V4l2Camera::from_env(),
            },
            CommandExecutorActor,
            DisplayActor,
            InitiativeActor,
            ReminderActor,
        ],
    }
    .await;
}
