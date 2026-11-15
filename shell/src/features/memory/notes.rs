/// The rough notes: every turn, as it happened, in a file per day on the robot (`JUNIOR_NOTES`,
/// by default `~/.junior/notes/YYYY-MM-DD.jsonl`), one JSON line per turn.
///
/// Lines are only ever added, never changed: an append is safe if the power goes off, a
/// rewrite isn't. A half-written last line is skipped. Old days are deleted as whole files.
/// The notes are personal, so they never leave the robot except in the tidy-up.
use std::io::{Read as _, Seek as _, SeekFrom, Write as _};
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};

use chrono::{DateTime, Local, NaiveDate};
use junior_core::Note;

const EXTENSION: &str = "jsonl";

#[derive(Debug, Clone)]
pub struct Notes {
    dir: PathBuf,
}

impl Notes {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// `JUNIOR_NOTES`, by default `~/.junior/notes`.
    pub fn from_env() -> Self {
        Self::new(
            std::env::var("JUNIOR_NOTES")
                .unwrap_or_else(|_| format!("{}/.junior/notes", std::env::var("HOME").unwrap_or_default())),
        )
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Adds a note at the end of its day's file, readable only by the robot's user.
    pub fn append(&self, note: &Note) -> std::io::Result<()> {
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&self.dir)?;
        let mut file = std::fs::OpenOptions::new()
            .read(true)
            .append(true)
            .create(true)
            .mode(0o600)
            .open(self.path(note.at.date_naive()))?;
        let mut line = serde_json::to_string(note)?;
        line.push('\n');
        // After a half-written line, start a new one, so this note isn't glued to it.
        if file.seek(SeekFrom::End(0))? > 0 {
            let mut last = [0];
            file.seek(SeekFrom::End(-1))?;
            file.read_exact(&mut last)?;
            if last[0] != b'\n' {
                line.insert(0, '\n');
            }
        }
        file.write_all(line.as_bytes())?;
        file.sync_data()
    }

    /// The notes after `after` (all of them, if None), oldest first.
    pub fn since(&self, after: Option<DateTime<Local>>) -> Vec<Note> {
        let first_day = after.map(|a| a.date_naive());
        let mut notes: Vec<Note> = self
            .days()
            .into_iter()
            .filter(|day| first_day.is_none_or(|first| *day >= first))
            .flat_map(|day| self.read(day))
            .filter(|note| after.is_none_or(|after| note.at > after))
            .collect();
        notes.sort_by_key(|n| n.at);
        notes
    }

    /// Deletes the files of the days before `day`.
    pub fn delete_before(&self, day: NaiveDate) {
        for old in self.days().into_iter().filter(|d| *d < day) {
            let path = self.path(old);
            match std::fs::remove_file(&path) {
                Ok(()) => println!("[Memory] deleted the old notes {}", path.display()),
                Err(e) => eprintln!("[Memory] can't delete {}: {e}", path.display()),
            }
        }
    }

    fn read(&self, day: NaiveDate) -> Vec<Note> {
        let path = self.path(day);
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) => {
                eprintln!("[Memory] can't read {}: {e}", path.display());
                return vec![];
            }
        };
        text.lines()
            .filter(|line| !line.trim().is_empty())
            .filter_map(|line| match serde_json::from_str(line) {
                Ok(note) => Some(note),
                Err(e) => {
                    eprintln!("[Memory] a broken line in {} skipped: {e}", path.display());
                    None
                }
            })
            .collect()
    }

    /// The days with a file, oldest first.
    fn days(&self) -> Vec<NaiveDate> {
        let Ok(entries) = std::fs::read_dir(&self.dir) else { return vec![] };
        let mut days: Vec<NaiveDate> = entries
            .flatten()
            .filter_map(|entry| {
                let path = entry.path();
                if path.extension()? != EXTENSION {
                    return None;
                }
                NaiveDate::parse_from_str(path.file_stem()?.to_str()?, "%Y-%m-%d").ok()
            })
            .collect();
        days.sort();
        days
    }

    fn path(&self, day: NaiveDate) -> PathBuf {
        self.dir.join(format!("{}.{EXTENSION}", day.format("%Y-%m-%d")))
    }
}
