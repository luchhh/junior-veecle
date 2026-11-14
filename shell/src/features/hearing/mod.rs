//! Hearing: the microphone, cut into chunks of speech.
mod capture;
mod slots;

pub use capture::AudioCaptureActor;
pub use slots::{AudioChunk, CaptureState, VoiceActivity};
