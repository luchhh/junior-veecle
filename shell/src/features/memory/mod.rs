//! Memory: the rough notes of every turn, and what Junior remembers of the user, kept on the
//! robot and tidied up by a model after each conversation.
mod actor;
mod files;
mod notes;
mod slots;

pub use actor::{MemoryActor, MemorySetup};
pub use files::MemoryFiles;
pub use notes::Notes;
pub use slots::{Memory, Remembered, RememberedTaken};
