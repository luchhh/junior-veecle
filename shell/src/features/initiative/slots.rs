use serde::{Deserialize, Serialize};
use veecle_os::runtime::Storable;

/// Nobody has interacted with Junior for a while: a chance to start something on its own.
#[derive(Debug, Clone, Default, PartialEq, Storable, Serialize, Deserialize)]
pub struct Initiative {
    /// Minutes since Junior last did something (spoke, moved or showed an emotion).
    pub idle_minutes: u64,
    /// A random number, to draw what kind of initiative (see `junior_core::initiative`).
    pub roll: u64,
    /// Monotonic counter, so each initiative is a new update.
    pub seq: u64,
}
