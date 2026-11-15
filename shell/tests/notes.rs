use chrono::{DateTime, Local, TimeDelta, TimeZone as _};
use junior_core::Note;
use junior_veecle::features::memory::Notes;

/// Thursday 2026-11-12 18:51 local time.
fn now() -> DateTime<Local> {
    Local.with_ymd_and_hms(2026, 11, 12, 18, 51, 30).unwrap()
}

fn note(at: DateTime<Local>, n: u32) -> Note {
    Note { at, user: Some(format!("user {n}")), junior: Some(format!("junior {n}")) }
}

/// An empty folder for one test's notes.
fn dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("junior-notes-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn notes_are_appended_per_day_and_read_back_in_order() {
    let dir = dir("append");
    let notes = Notes::new(&dir);
    let yesterday = note(now() - TimeDelta::days(1), 1);
    let earlier = note(now() - TimeDelta::hours(1), 2);
    let later = note(now(), 3);
    for n in [&yesterday, &earlier, &later] {
        notes.append(n).unwrap();
    }

    assert!(dir.join("2026-11-11.jsonl").exists());
    assert_eq!(notes.since(None), [yesterday.clone(), earlier.clone(), later.clone()]);
    assert_eq!(notes.since(Some(earlier.at)), [later]);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(std::fs::metadata(dir.join("2026-11-12.jsonl")).unwrap().permissions().mode() & 0o777, 0o600);
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_half_written_line_is_skipped_and_the_next_note_is_not_lost() {
    let dir = dir("half");
    let notes = Notes::new(&dir);
    notes.append(&note(now() - TimeDelta::minutes(2), 1)).unwrap();
    // The power went off in the middle of a line.
    let path = dir.join("2026-11-12.jsonl");
    let mut text = std::fs::read_to_string(&path).unwrap();
    text.push_str(r#"{"at":"2026-11-12T18:50:00+01:00","user":"user"#);
    std::fs::write(&path, text).unwrap();

    notes.append(&note(now(), 3)).unwrap();
    assert_eq!(notes.since(None), [note(now() - TimeDelta::minutes(2), 1), note(now(), 3)]);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn old_days_are_deleted() {
    let dir = dir("old");
    let notes = Notes::new(&dir);
    let old = note(now() - TimeDelta::days(31), 1);
    let kept = note(now() - TimeDelta::days(30), 2);
    notes.append(&old).unwrap();
    notes.append(&kept).unwrap();
    std::fs::write(dir.join("other.txt"), "not a note").unwrap();

    notes.delete_before((now() - junior_core::memory::NOTES_KEPT).date_naive());
    assert_eq!(notes.since(None), [kept]);
    assert!(dir.join("other.txt").exists());
    let _ = std::fs::remove_dir_all(dir);
}

use junior_core::memory::{Current, DiaryLine, Lists};
use junior_veecle::features::memory::MemoryFiles;

#[test]
fn the_lists_are_saved_with_a_history_and_a_broken_file_is_kept_aside() {
    let dir = dir("lists");
    let files = MemoryFiles::new(&dir);
    assert_eq!(files.load(), Lists::default());
    assert_eq!(files.tidied_until(), None);

    let first = Lists { facts: vec!["Marta tiene 35 años.".into()], these_days: vec![] };
    let second = Lists {
        facts: vec!["Marta tiene 36 años.".into()],
        these_days: vec![Current { what: "12 nov: cumpleaños.".into(), until: now().date_naive() }],
    };
    let diary = [DiaryLine { date: now().date_naive(), what: "Marta celebró su cumpleaños.".into() }];
    files.save(&Lists::default(), &first, &[], now()).unwrap();
    files.save(&first, &second, &diary, now()).unwrap();
    files.set_tidied_until(now()).unwrap();

    assert_eq!(files.load(), second);
    assert_eq!(files.tidied_until(), Some(now()));
    // Each version before a change, and the diary lines, are in the history.
    let history = std::fs::read_to_string(dir.join("memory-history.jsonl")).unwrap();
    assert_eq!(history.lines().count(), 2);
    assert!(history.lines().nth(1).unwrap().contains("Marta tiene 35 años."), "{history}");
    assert!(history.contains("Marta celebró su cumpleaños."), "{history}");

    std::fs::write(dir.join("facts.json"), "[ not json").unwrap();
    assert_eq!(files.load().facts, Vec::<String>::new());
    assert!(dir.join("facts.json.broken").exists());
    let _ = std::fs::remove_dir_all(dir);
}
