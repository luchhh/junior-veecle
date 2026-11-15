use junior_core::{Lists, Note};
use serde::{Deserialize, Serialize};
use veecle_os::runtime::Storable;

/// Turns Junior kept in the session, for the rough notes. From the junior actor to the memory
/// actor, through an outbox.
#[derive(Debug, Clone, Default, PartialEq, Storable, Serialize, Deserialize)]
pub struct Remembered {
    pub notes: Vec<Note>,
    /// Monotonic counter, so each batch is a new update.
    pub seq: u64,
}

/// The last [Remembered] the memory actor took.
#[derive(Debug, Clone, Default, PartialEq, Storable, Serialize, Deserialize)]
pub struct RememberedTaken {
    pub seq: u64,
}

/// What the memory actor publishes for the junior actor: "quién soy" and "estos días" for the
/// prompt, and the last hour of conversation from the notes, to bring the session back after
/// a restart.
#[derive(Debug, Clone, Default, PartialEq, Storable, Serialize, Deserialize)]
pub struct Memory {
    pub lists: Lists,
    pub session: Vec<Note>,
}
