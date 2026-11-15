/// Memory actor: owns the rough notes (see [Notes]) and Junior's memory (see [MemoryFiles]).
///
/// At startup it deletes the notes older than [NOTES_KEPT] and publishes the lists and the
/// last hour of conversation as [Memory], so the junior actor brings its session back. Then it
/// appends each [Remembered] batch from the junior actor to the notes, and says it took it.
///
/// When a conversation ended, or its start is about to leave the session (see
/// [memory::tidy_at]), and at startup for what was left, the [Tidier] tidies the new notes
/// up. The new lists are saved, the change is logged, and they are published again. After a
/// failure it tries again later, and gives up for a while after a few (see [TidySchedule]).
/// The new diary lines go to mem0 ([MemoryClient]); if it fails, the history file still has
/// them.
///
/// The tidy-up time is wall-clock time, so the actor never sleeps more than a minute at once:
/// a clock jump (e.g. the time sync after a boot) costs at most that.
use std::time::Duration;

use chrono::{DateTime, Local, TimeDelta};
use junior_core::memory::{self, DiaryLine, Lists, NOTES_KEPT, Note, TidySchedule};
use junior_core::session::SESSION_WINDOW;
use junior_core::tidy;
use veecle_os::runtime::{Reader, Writer};

use super::{Memory, MemoryFiles, Notes, Remembered, RememberedTaken};
use crate::clients::{MemoryClient, Tidier};

/// What the memory actor needs: where the notes and the lists are, the tidy-up model and the
/// diary.
pub struct MemorySetup<T, D> {
    pub notes: Notes,
    pub files: MemoryFiles,
    pub tidier: T,
    pub diary: D,
}

#[veecle_os::runtime::actor]
pub async fn memory_actor<T: Tidier + 'static, D: MemoryClient + 'static>(
    #[init_context] setup: MemorySetup<T, D>,
    mut remembered_in: Reader<'_, Remembered>,
    mut taken_out: Writer<'_, RememberedTaken>,
    mut memory_out: Writer<'_, Memory>,
) -> std::convert::Infallible {
    let MemorySetup { notes, files, tidier, diary } = &setup;
    let now = Local::now();
    notes.delete_before((now - NOTES_KEPT).date_naive());
    let mut lists = files.load();
    lists.expire(now.date_naive());
    let session = notes.since(Some(now - TimeDelta::from_std(SESSION_WINDOW).unwrap_or_default()));
    let mut untidied = notes.since(files.tidied_until());
    println!(
        "[Memory] {} facts, {} lines of these days in {}; notes in {}: {} turns from the last hour, {} not tidied up",
        lists.facts.len(),
        lists.these_days.len(),
        files.dir().display(),
        notes.dir().display(),
        session.len(),
        untidied.len(),
    );
    let mut memory = Memory { lists: lists.clone(), session };
    memory_out.write(memory.clone()).await;

    let mut schedule = TidySchedule::default();

    loop {
        let next = schedule.next(&untidied, Local::now());
        tokio::select! {
            remembered = remembered_in.wait_for_update() => {
                let Some(Remembered { notes: batch, seq }) = remembered.read_cloned() else { continue };
                for note in &batch {
                    if let Err(e) = notes.append(note) {
                        eprintln!("[Memory] can't write a note in {}: {e}", notes.dir().display());
                    }
                }
                if batch.iter().any(|n| n.user.is_some()) {
                    schedule.new_note();
                }
                untidied.extend(batch);
                taken_out.write(RememberedTaken { seq }).await;
                // Junior may run for weeks: a new day's note is a good time to forget old days.
                notes.delete_before((Local::now() - NOTES_KEPT).date_naive());
            }
            () = at_time(next) => {
                let (lines, result) = tidy_up(tidier, files, &mut lists, &mut untidied).await;
                match result {
                    Ok(()) => schedule.succeeded(),
                    Err(e) if schedule.failed(Local::now()) => eprintln!(
                        "[Memory] ERROR: tidy-up failed {} times in a row, giving up until a new note or a restart: {e}",
                        memory::MAX_FAILURES
                    ),
                    Err(e) => eprintln!("[Memory] tidy-up failed, trying again in {} min: {e}", memory::RETRY_AFTER.num_minutes()),
                }
                if let Err(e) = diary.add_diary(&lines).await {
                    eprintln!("[Memory] can't add {} lines to the diary (they are in the history): {e}", lines.len());
                }
                lists.expire(Local::now().date_naive());
                if lists != memory.lists {
                    memory.lists = lists.clone();
                    memory_out.write(memory.clone()).await;
                }
            }
        }
    }
}

/// Tidies the notes up, in batches, and saves the lists after each one. Returns the new diary
/// lines of the batches that were saved, even if a later one failed.
async fn tidy_up<T: Tidier>(
    tidier: &T,
    files: &MemoryFiles,
    lists: &mut Lists,
    untidied: &mut Vec<Note>,
) -> (Vec<DiaryLine>, Result<(), String>) {
    let mut diary = vec![];
    let result = tidy_batches(tidier, files, lists, untidied, &mut diary).await;
    (diary, result)
}

async fn tidy_batches<T: Tidier>(
    tidier: &T,
    files: &MemoryFiles,
    lists: &mut Lists,
    untidied: &mut Vec<Note>,
    diary: &mut Vec<DiaryLine>,
) -> Result<(), String> {
    while !untidied.is_empty() {
        let now = Local::now();
        lists.expire(now.date_naive());
        let batch = &untidied[..untidied.len().min(tidy::MAX_NOTES)];
        let until = batch[batch.len() - 1].at;
        println!("[Memory] tidying up {} turns, until {}", batch.len(), until.format("%Y-%m-%d %H:%M"));

        let answer = tidier.tidy(&tidy::input(lists, batch, now)).await.map_err(|e| e.to_string())?;
        let tidied = tidy::check(&answer, lists, now)?;
        for change in tidy::diff(lists, &tidied.lists) {
            println!("[Memory] {change}");
        }
        for line in &tidied.diary {
            println!("[Memory] diario: {line}");
        }

        files.save(lists, &tidied.lists, &tidied.diary, now).map_err(|e| format!("can't save the lists: {e}"))?;
        files.set_tidied_until(until).map_err(|e| format!("can't save tidied-until: {e}"))?;
        *lists = tidied.lists;
        untidied.retain(|n| n.at > until);
        diary.extend(tidied.diary);
    }
    Ok(())
}

/// Resolves at `at` (at once, if it passed); never, without it.
async fn at_time(at: Option<DateTime<Local>>) {
    let Some(at) = at else { return std::future::pending().await };
    while let Ok(left) = (at - Local::now()).to_std() {
        if left.is_zero() {
            break;
        }
        tokio::time::sleep(left.min(Duration::from_secs(60))).await;
    }
}
