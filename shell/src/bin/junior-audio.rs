/// Junior — Audio pipeline entry point.
///
/// GPT-4o Audio handles STT + LLM in a single API call.
///
/// Data flow:
///   AudioChunk → [junior_actor] → BodyCommands → [command_executor_actor]
///   [command_executor_actor] → BodyTaken → [junior_actor]
///   CaptureState ←──────────────────────────────────────────────────────────────
///   CaptureState, Thinking, VoiceActivity, EmotionCue, Sleeping → [display_actor] → LED face
///   BodyCommands, Availability, Thinking, VoiceActivity → [initiative_actor] → Initiative → [junior_actor]
///   ReminderChange → [reminder_actor] → Reminders, ReminderDue → [junior_actor]
///   [junior_actor] → Availability → [initiative_actor]
///   [calendar_actor] → Agenda → [junior_actor]
///   [junior_actor] → Remembered → [memory_actor] → RememberedTaken, Memory → [junior_actor]
use junior_veecle::features::{
    body::CommandExecutorActor, calendar::CalendarActor, face::DisplayActor, hearing::AudioCaptureActor,
    initiative::InitiativeActor, junior::JuniorActor, memory::{MemoryActor, MemoryFiles, MemorySetup, Notes}, reminders::ReminderActor,
};
use junior_veecle::clients::{JuniorClient, LocalListenerClient, Mem0Client, OpenAiClient, OpenAiTidier};
use junior_veecle::osal::camera::V4l2Camera;

#[veecle_os::osal::std::main(telemetry = false)]
async fn main() {
    dotenvy::dotenv().ok();
    veecle_os::telemetry::info!("Junior starting", pipeline = "audio");

    veecle_os::runtime::execute! {
        store: [
            junior_veecle::features::hearing::AudioChunk,
            junior_veecle::features::body::BodyCommands,
            junior_veecle::features::body::BodyTaken,
            junior_veecle::features::hearing::CaptureState,
            junior_veecle::features::junior::Thinking,
            junior_veecle::features::hearing::VoiceActivity,
            junior_veecle::features::body::EmotionCue,
            junior_veecle::features::junior::Sleeping,
            junior_veecle::features::initiative::Initiative,
            junior_veecle::features::reminders::ReminderChange,
            junior_veecle::features::reminders::Reminders,
            junior_veecle::features::reminders::ReminderDue,
            junior_veecle::features::junior::Availability,
            junior_veecle::features::calendar::Agenda,
            junior_veecle::features::memory::Remembered,
            junior_veecle::features::memory::RememberedTaken,
            junior_veecle::features::memory::Memory,
        ],

        actors: [
            AudioCaptureActor,
            JuniorActor<JuniorClient<OpenAiClient, LocalListenerClient, V4l2Camera>>: JuniorClient {
                audio: OpenAiClient::from_env(),
                local: LocalListenerClient::from_env(),
                camera: V4l2Camera::from_env(),
            },
            CommandExecutorActor,
            DisplayActor,
            InitiativeActor,
            ReminderActor,
            CalendarActor,
            MemoryActor<OpenAiTidier, Mem0Client>: MemorySetup {
                notes: Notes::from_env(),
                files: MemoryFiles::from_env(),
                tidier: OpenAiTidier::from_env(),
                diary: Mem0Client::from_env(),
            },
        ],
    }
    .await;
}
