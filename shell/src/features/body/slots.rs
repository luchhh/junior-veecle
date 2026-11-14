use junior_core::BodyCommand;
use junior_protocol::Emotion;
use serde::{Deserialize, Serialize};
use veecle_os::runtime::Storable;

/// Commands for the executor, in order (see [junior_core::Plan]).
///
/// An event slot: commands written over before the executor took them would be lost. So the
/// writer keeps an [Outbox](crate::outbox::Outbox) and writes the next commands only after
/// the executor reports this `seq` in [BodyTaken].
#[derive(Debug, Clone, Default, Storable, Serialize, Deserialize)]
pub struct BodyCommands {
    pub commands: Vec<BodyCommand>,
    /// Given by the writer's outbox: 1, 2, 3…
    pub seq: u64,
}

/// The `seq` of the last [BodyCommands] the executor took, written back by the executor.
#[derive(Debug, Clone, Default, PartialEq, Storable, Serialize, Deserialize)]
pub struct BodyTaken {
    pub seq: u64,
}

/// Latest emotion requested by the AI model, for the LED face.
#[derive(Debug, Clone, Default, Storable, Serialize, Deserialize)]
pub struct EmotionCue {
    pub emotion: Option<Emotion>,
    /// Monotonic counter, so repeating the same emotion still shows it again.
    pub seq: u64,
}
