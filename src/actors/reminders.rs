/// Reminder actor: keeps the reminders and says when one is due.
///
/// It is the only owner of the list (see [crate::reminder]): it reads it from its file at
/// startup, applies each [ReminderChange] from the audio actor, saves the file and
/// publishes the open list as [Reminders] for the prompt. When reminders are due, it
/// removes them and writes a [ReminderDue]; the audio actor says them.
///
/// Reminders use the wall clock, tokio timers don't, so the actor never sleeps more than
/// [MAX_SLEEP]: a clock jump (e.g. the time sync after a boot) costs at most that.
/// Reminders that came due while Junior was off are said right after startup.
use std::time::Duration;

use chrono::Local;
use veecle_os::runtime::{Reader, Writer};

use crate::reminder::{self, ReminderList};
use crate::types::{ReminderChange, ReminderDue, Reminders};

const MAX_SLEEP: Duration = Duration::from_secs(60);

#[veecle_os::runtime::actor]
pub async fn reminder_actor(
    mut changes_in: Reader<'_, ReminderChange>,
    mut reminders_out: Writer<'_, Reminders>,
    mut due_out: Writer<'_, ReminderDue>,
) -> std::convert::Infallible {
    let path = reminder::path_from_env();
    let mut list = ReminderList::load(&path);
    println!("[Reminder] {} open, in {}", list.items().len(), path.display());
    reminders_out.write(Reminders { list: list.items().to_vec() }).await;
    let mut seq = 0;

    loop {
        let sleep = list
            .next_due()
            .map(|at| (at - Local::now()).to_std().unwrap_or(Duration::ZERO))
            .unwrap_or(MAX_SLEEP)
            .min(MAX_SLEEP);

        tokio::select! {
            change = changes_in.wait_for_update() => {
                let Some(change) = change.read_cloned() else { continue };
                for id in change.cancel {
                    if list.cancel(id) {
                        println!("[Reminder] #{id} cancelled");
                    } else {
                        eprintln!("[Reminder] no reminder #{id} to cancel");
                    }
                }
                for new in change.add {
                    let added = list.add(new.what, new.at);
                    println!("[Reminder] #{} at {}: {}", added.id, added.at.format("%Y-%m-%d %H:%M"), added.what);
                }
            }
            () = tokio::time::sleep(sleep) => {
                let due = list.take_due(Local::now());
                if due.is_empty() {
                    continue;
                }
                seq += 1;
                println!("[Reminder] due: {:?}", due.iter().map(|r| r.id).collect::<Vec<_>>());
                due_out.write(ReminderDue { reminders: due, seq }).await;
            }
        }

        if let Err(e) = list.save(&path) {
            eprintln!("[Reminder] can't save {}: {e}", path.display());
        }
        reminders_out.write(Reminders { list: list.items().to_vec() }).await;
    }
}
