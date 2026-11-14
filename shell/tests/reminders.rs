use chrono::{DateTime, Local, TimeZone as _};
use junior_veecle::features::reminders::{ReminderActor, ReminderChange, ReminderDue, ReminderList, Reminders};
use veecle_os::runtime::{Reader, Writer};

/// Thursday 2026-11-12 18:51 local time.
fn now() -> DateTime<Local> {
    Local.with_ymd_and_hms(2026, 11, 12, 18, 51, 30).unwrap()
}

fn at(text: &str) -> DateTime<Local> {
    junior_core::reminders::parse_at(text, now()).unwrap()
}

#[test]
fn the_list_gives_ids_keeps_order_and_takes_due_reminders() {
    let mut list = ReminderList::default();
    let haircut = list.add("el pelo".into(), at("2026-11-13 11:00"));
    let laundry = list.add("la ropa".into(), at("2026-11-12 20:51"));
    assert_eq!((haircut.id, laundry.id), (1, 2));
    assert_eq!(list.items(), [laundry.clone(), haircut.clone()]);
    assert_eq!(list.next_due(), Some(laundry.at));

    assert!(list.take_due(at("2026-11-12 20:50")).is_empty());
    assert_eq!(list.take_due(at("2026-11-12 20:51")), [laundry]);
    assert_eq!(list.items(), [haircut.clone()]);

    assert!(list.cancel(haircut.id));
    assert!(!list.cancel(haircut.id));
    assert_eq!(list.next_due(), None);
    // Ids are never given twice, even after a cancel.
    assert_eq!(list.add("otra".into(), at("2026-11-14 10:00")).id, 3);
}

#[test]
fn the_list_survives_a_restart_and_a_broken_file_is_kept_aside() {
    let dir = std::env::temp_dir().join(format!("junior-reminders-{}", std::process::id()));
    let path = dir.join("reminders.json");

    let mut list = ReminderList::default();
    list.add("la ropa".into(), at("2026-11-12 20:51"));
    list.save(&path).unwrap();
    assert_eq!(ReminderList::load(&path), list);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    }

    std::fs::write(&path, "{ not json").unwrap();
    assert_eq!(ReminderList::load(&path), ReminderList::default());
    assert!(dir.join("reminders.json.broken").exists());

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_postponed_reminder_goes_back_with_its_id() {
    let mut list = ReminderList::default();
    let laundry = list.add("la ropa".into(), at("2026-11-12 19:00"));
    let haircut = list.add("el pelo".into(), at("2026-11-12 20:00"));
    assert_eq!(list.take_due(at("2026-11-12 19:00")), std::slice::from_ref(&laundry));

    let later = junior_core::Reminder { at: at("2026-11-12 20:30"), ..laundry };
    list.put_back(later.clone());
    assert_eq!(list.items(), [haircut, later.clone()]);
    // Twice is still once.
    list.put_back(later);
    assert_eq!(list.items().len(), 2);
    // New ids go on after it.
    assert_eq!(list.add("otra".into(), at("2026-11-14 10:00")).id, 3);
}

#[test]
fn the_actor_saves_a_postponed_reminder() {
    let dir = std::env::temp_dir().join(format!("junior-reminders-actor-{}", std::process::id()));
    let path = dir.join("reminders.json");
    // SAFETY: no other test in this binary reads `JUNIOR_REMINDERS`.
    unsafe { std::env::set_var("JUNIOR_REMINDERS", &path) };

    // The actor waits for the next due reminder with a tokio timer.
    let runtime = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
    runtime.block_on(veecle_os_test::execute! {
        store: [ReminderChange, Reminders, ReminderDue],

        actors: [ReminderActor],

        validation: async |
            mut changes_out: Writer<'a, ReminderChange>,
            mut reminders_in: Reader<'a, Reminders>,
            mut _due: Reader<'a, ReminderDue>,
        | {
            // The empty list at startup.
            assert!(reminders_in.wait_for_update().await.read_cloned().unwrap().list.is_empty());

            let later = junior_core::Reminder { id: 7, what: "la ropa".into(), at: Local::now() + chrono::TimeDelta::hours(1) };
            let change = junior_core::ReminderChange { postpone: vec![later.clone()], ..Default::default() };
            changes_out.write(ReminderChange { change, seq: 1 }).await;
            assert_eq!(reminders_in.wait_for_update().await.read_cloned().unwrap().list, [later]);
        },
    });

    // Saved, so a restart doesn't lose it.
    assert_eq!(ReminderList::load(&path).items().iter().map(|r| r.id).collect::<Vec<_>>(), [7]);
    let _ = std::fs::remove_dir_all(dir);
}
