use serde::{Deserialize, Serialize};
use veecle_os::runtime::Storable;

/// Audio segment captured from the microphone, preprocessed to 16 kHz mono f32.
#[derive(Debug, Clone, Default, Storable, Serialize, Deserialize)]
pub struct AudioChunk {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
    /// Monotonic counter — lets downstream actors detect each new chunk.
    pub seq: u64,
}

/// Whether the mic's VAD currently hears someone talking.
#[derive(Debug, Clone, Default, PartialEq, Storable, Serialize, Deserialize)]
pub struct VoiceActivity {
    pub active: bool,
}

/// Whether audio capture should be paused (e.g. while Junior speaks, so it doesn't hear itself).
#[derive(Debug, Clone, Default, PartialEq, Storable, Serialize, Deserialize)]
pub struct CaptureState {
    pub paused: bool,
}
