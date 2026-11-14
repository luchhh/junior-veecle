use chrono::{DateTime, Local, TimeZone as _};
use junior_veecle::features::reminders::ReminderList;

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
