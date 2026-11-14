use chrono::{DateTime, Local, TimeDelta, TimeZone as _};
use junior_veecle::reminder::{
    MAX_IN_PROMPT, NOT_SAVED, ReminderList, due_note, fixed_sentence, parse_at, situation, split,
};
use junior_veecle::types::{Reminder, RobotCommand};

/// Thursday 2026-11-12 18:51 local time.
fn now() -> DateTime<Local> {
    Local.with_ymd_and_hms(2026, 11, 12, 18, 51, 30).unwrap()
}

fn at(text: &str) -> DateTime<Local> {
    parse_at(text, now()).unwrap()
}

#[test]
fn reminder_times_are_local_and_in_the_coming_year() {
    assert_eq!(at("2026-11-12 20:51"), now() + TimeDelta::seconds(2 * 3600 - 30));
    // The current minute still counts: the model only knows minutes.
    assert!(parse_at("2026-11-12 18:51", now()).is_ok());
    assert!(parse_at("2026-11-12 18:50", now()).unwrap_err().contains("past"));
    assert!(parse_at("2027-11-14 09:00", now()).unwrap_err().contains("year"));
    assert!(parse_at("mañana a las 11", now()).unwrap_err().contains("can't read"));
}

#[test]
fn only_a_voice_turn_changes_reminders() {
    let commands = || {
        vec![
            RobotCommand::Speak { body: "Vale".into() },
            RobotCommand::CancelReminder { id: 3 },
            RobotCommand::Remind { what: "la ropa".into(), at: "2026-11-12 20:51".into() },
        ]
    };

    let (out, change) = split(commands(), true, now());
    assert!(matches!(out.as_slice(), [RobotCommand::Speak { .. }]), "{out:?}");
    assert_eq!(change.cancel, [3]);
    assert_eq!(change.add.len(), 1);
    assert_eq!((change.add[0].what.as_str(), change.add[0].at), ("la ropa", at("2026-11-12 20:51")));

    let (out, change) = split(commands(), false, now());
    assert!(matches!(out.as_slice(), [RobotCommand::Speak { .. }]), "{out:?}");
    assert!(change.is_empty(), "{change:?}");
}

#[test]
fn a_reminder_that_cant_be_saved_is_said_out_loud() {
    let commands = vec![RobotCommand::Remind { what: "el pelo".into(), at: "ayer".into() }];
    let (out, change) = split(commands, true, now());
    assert!(matches!(out.as_slice(), [RobotCommand::Notice { body }] if body == NOT_SAVED), "{out:?}");
    assert!(change.is_empty());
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
fn the_situation_shows_the_time_and_the_soonest_reminders() {
    let offset = now().format("%:z");
    assert_eq!(situation(now(), &[]), format!("Now: Thursday 2026-11-12 18:51 (UTC{offset}).\nOpen reminders: none."));

    let reminders: Vec<Reminder> = (1..=MAX_IN_PROMPT as u64 + 5)
        .map(|id| Reminder { id, what: format!("cosa {id}"), at: at("2026-11-13 11:00") })
        .collect();
    let text = situation(now(), &reminders);
    assert!(text.contains("\n- #1 at Friday 2026-11-13 11:00: cosa 1"), "{text}");
    assert_eq!(text.matches("\n- #").count(), MAX_IN_PROMPT);
}

#[test]
fn late_reminders_say_how_late_they_are() {
    let laundry = Reminder { id: 1, what: "la ropa".into(), at: at("2026-11-12 18:51") };
    assert!(!due_note(&[laundry.clone()], now()).contains("ago"));
    let note = due_note(&[laundry.clone()], now() + TimeDelta::minutes(40));
    assert!(note.contains("- la ropa (it was due at 18:51, 40 minutes ago)"), "{note}");

    assert_eq!(fixed_sentence(&laundry), "Recordatorio: la ropa.");
}
