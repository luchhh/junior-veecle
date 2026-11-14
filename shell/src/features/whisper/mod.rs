//! The Whisper pipeline: transcribe first, then ask a text model. Kept as an alternative to
//! the audio pipeline (`junior-whisper`); it has none of Junior's rules.
mod llm;
mod slots;
mod stt;

pub use llm::LlmActor;
pub use slots::TranscribedText;
pub use stt::SttActor;
