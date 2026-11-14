//! The junior actor: each turn, around the core's `Junior`.
mod actor;
mod slots;

pub use actor::JuniorActor;
pub use slots::{Availability, Sleeping, Thinking};
