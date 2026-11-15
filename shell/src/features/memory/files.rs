/// Junior's memory on the robot, in `JUNIOR_MEMORY` (by default `~/.junior`), readable only by
/// the robot's user. The lists can be read at any time, and corrected by hand with Junior
/// stopped: the memory actor keeps its own copy, and writes it over the files after the next
/// tidy-up:
///
/// - `facts.json`: "quién soy", a list of lines.
/// - `these-days.json`: "estos días", each line with `until`.
/// - `memory-history.jsonl`: after each tidy-up, one line with the lists as they were before
///   it and the new diary lines, so a bad tidy-up can be undone.
/// - `tidied-until`: the time of the last note tidied up.
///
/// The rules for the lists are in [junior_core::memory].
use std::io::Write as _;
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};

use chrono::{DateTime, Local};
use junior_core::memory::{Current, DiaryLine, Lists};
use serde::Serialize;
use serde::de::DeserializeOwned;

#[derive(Debug, Clone)]
pub struct MemoryFiles {
    dir: PathBuf,
}

/// A line of `memory-history.jsonl`.
#[derive(Serialize)]
struct History<'a> {
    at: DateTime<Local>,
    before: &'a Lists,
    diary: &'a [DiaryLine],
}

impl MemoryFiles {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// `JUNIOR_MEMORY`, by default `~/.junior`.
    pub fn from_env() -> Self {
        Self::new(
            std::env::var("JUNIOR_MEMORY")
                .unwrap_or_else(|_| format!("{}/.junior", std::env::var("HOME").unwrap_or_default())),
        )
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The lists; a missing file is an empty list. A file that can't be read is moved aside
    /// (`.broken`), not overwritten, so nothing is lost for good.
    pub fn load(&self) -> Lists {
        Lists {
            facts: load(&self.dir.join("facts.json")),
            these_days: load::<Vec<Current>>(&self.dir.join("these-days.json")),
        }
    }

    /// Saves the new lists, after keeping the old ones and the new diary lines in the history.
    pub fn save(&self, before: &Lists, after: &Lists, diary: &[DiaryLine], now: DateTime<Local>) -> std::io::Result<()> {
        let mut line = serde_json::to_string(&History { at: now, before, diary })?;
        line.push('\n');
        self.private_file(&self.dir.join("memory-history.jsonl"), true)?.write_all(line.as_bytes())?;
        self.write(&self.dir.join("facts.json"), &serde_json::to_string_pretty(&after.facts)?)?;
        self.write(&self.dir.join("these-days.json"), &serde_json::to_string_pretty(&after.these_days)?)
    }

    pub fn tidied_until(&self) -> Option<DateTime<Local>> {
        let text = std::fs::read_to_string(self.dir.join("tidied-until")).ok()?;
        match DateTime::parse_from_rfc3339(text.trim()) {
            Ok(at) => Some(at.with_timezone(&Local)),
            Err(e) => {
                eprintln!("[Memory] can't read tidied-until ({e}): everything is tidied up again");
                None
            }
        }
    }

    pub fn set_tidied_until(&self, at: DateTime<Local>) -> std::io::Result<()> {
        self.write(&self.dir.join("tidied-until"), &at.to_rfc3339())
    }

    /// Written to a temporary file first, so a crash never leaves half a file.
    fn write(&self, path: &Path, text: &str) -> std::io::Result<()> {
        let tmp = path.with_extension("tmp");
        let mut file = self.private_file(&tmp, false)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        std::fs::rename(tmp, path)
    }

    fn private_file(&self, path: &Path, append: bool) -> std::io::Result<std::fs::File> {
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&self.dir)?;
        std::fs::OpenOptions::new()
            .write(true)
            .append(append)
            .truncate(!append)
            .create(true)
            .mode(0o600)
            .open(path)
    }
}

fn load<T: DeserializeOwned + Default>(path: &Path) -> T {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return T::default(),
        Err(e) => {
            eprintln!("[Memory] can't read {}: {e}", path.display());
            return T::default();
        }
    };
    serde_json::from_str(&text).unwrap_or_else(|e| {
        let broken = path.with_extension("json.broken");
        eprintln!("[Memory] {} is broken ({e}), moved to {}", path.display(), broken.display());
        let _ = std::fs::rename(path, broken);
        T::default()
    })
}
