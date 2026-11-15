//! Memory: the rough notes of every turn, kept on the robot.
mod actor;
mod notes;
mod slots;

pub use actor::MemoryActor;
pub use notes::Notes;
pub use slots::{Memory, Remembered, RememberedTaken};
