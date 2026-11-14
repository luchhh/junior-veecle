use serde::{Deserialize, Serialize};
use veecle_os::runtime::Storable;

/// May Junior talk now? Written by the junior actor after each turn; the others only read it.
/// The default (no slot value yet) is free.
#[derive(Debug, Clone, Copy, Default, PartialEq, Storable)]
pub struct Availability(pub junior_core::Availability);

/// Whether a request to the AI model is in flight.
#[derive(Debug, Clone, Default, PartialEq, Storable, Serialize, Deserialize)]
pub struct Thinking {
    pub active: bool,
}

/// Whether Junior is asleep: it only listens, locally, for the wake-up phrase.
#[derive(Debug, Clone, Default, PartialEq, Storable, Serialize, Deserialize)]
pub struct Sleeping {
    pub active: bool,
}
