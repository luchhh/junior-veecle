/// Memory actor: owns the rough notes (see [Notes]).
///
/// At startup it deletes the notes older than [NOTES_KEPT] and publishes the last hour of
/// conversation as [Memory], so the junior actor brings its session back. Then it appends each
/// [Remembered] batch from the junior actor to the notes, and says it took it.
use chrono::{Local, TimeDelta};
use junior_core::memory::NOTES_KEPT;
use junior_core::session::SESSION_WINDOW;
use veecle_os::runtime::{Reader, Writer};

use super::{Memory, Notes, Remembered, RememberedTaken};

#[veecle_os::runtime::actor]
pub async fn memory_actor(
    #[init_context] notes: Notes,
    mut remembered_in: Reader<'_, Remembered>,
    mut taken_out: Writer<'_, RememberedTaken>,
    mut memory_out: Writer<'_, Memory>,
) -> std::convert::Infallible {
    let now = Local::now();
    notes.delete_before((now - NOTES_KEPT).date_naive());
    let session = notes.since(Some(now - TimeDelta::from_std(SESSION_WINDOW).unwrap_or_default()));
    println!("[Memory] notes in {}, {} turns from the last hour", notes.dir().display(), session.len());
    memory_out.write(Memory { session }).await;

    loop {
        let Some(Remembered { notes: batch, seq }) = remembered_in.wait_for_update().await.read_cloned() else {
            continue;
        };
        for note in &batch {
            if let Err(e) = notes.append(note) {
                eprintln!("[Memory] can't write a note in {}: {e}", notes.dir().display());
            }
        }
        taken_out.write(RememberedTaken { seq }).await;
        // Junior may run for weeks: a new day's note is a good time to forget old days.
        notes.delete_before((Local::now() - NOTES_KEPT).date_naive());
    }
}
