//! The body: the executor runs the commands (voice, motors, emotions).
mod executor;
mod slots;

pub use executor::CommandExecutorActor;
pub use slots::{BodyCommands, BodyTaken, EmotionCue};
