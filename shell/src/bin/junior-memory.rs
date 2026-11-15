/// Junior — memory check.
///
/// Prints what Junior remembers, on the robot (or wherever `JUNIOR_MEMORY` and `JUNIOR_NOTES`
/// point):
///
/// ```sh
/// cargo run --bin junior-memory
/// ```
///
/// To see what a tidy-up of the notes not tidied yet would give, without saving anything:
///
/// ```sh
/// cargo run --bin junior-memory try
/// ```
///
/// And starts the memory from the old one (mem0), once, in two steps, so the result is
/// reviewed (and corrected by hand) before Junior uses it:
///
/// ```sh
/// cargo run --bin junior-memory migrate [FILE]   # one tidy-up of mem0's memories, to FILE
/// cargo run --bin junior-memory apply FILE       # FILE becomes "quién soy" and "estos días",
///                                                # and its diary lines go to mem0
/// ```
///
/// `apply` needs Junior stopped: its memory actor keeps its own copy of the lists, and a
/// tidy-up would write it over the new ones.
///
/// ```sh
/// sudo systemctl stop junior && cargo run --bin junior-memory apply && sudo systemctl start junior
/// ```
///
/// `FILE` is by default `migration.json` in the memory's folder. The tidy-up model is
/// `JUNIOR_TIDY_MODEL` (see `OpenAiTidier`).
use std::path::PathBuf;

use chrono::Local;
use junior_core::memory::Lists;
use junior_core::tidy::{self, Tidied};
use junior_veecle::clients::{Mem0Client, MemoryClient as _, OpenAiTidier, Tidier as _};
use junior_veecle::features::memory::{MemoryFiles, Notes};

#[veecle_os::osal::std::main(telemetry = false)]
async fn main() {
    dotenvy::dotenv().ok();
    let files = MemoryFiles::from_env();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let file = |arg: Option<&String>| arg.map(PathBuf::from).unwrap_or_else(|| files.dir().join("migration.json"));
    let result = match args.first().map(String::as_str) {
        None => {
            show(&files);
            Ok(())
        }
        Some("try") => try_tidy_up(&files).await,
        Some("migrate") => migrate(&files, file(args.get(1))).await,
        Some("apply") => apply(&files, file(args.get(1))).await,
        Some(other) => Err(format!("unknown command {other:?}: use try, migrate or apply")),
    };
    if let Err(e) = result {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

fn show(files: &MemoryFiles) {
    let lists = files.load();
    print_lists(&lists);
    let tidied_until = files.tidied_until();
    let untidied = Notes::from_env().since(tidied_until);
    match tidied_until {
        Some(at) => println!("\nTidied up until {}; {} turns since.", at.format("%Y-%m-%d %H:%M"), untidied.len()),
        None => println!("\nNever tidied up; {} turns in the notes.", untidied.len()),
    }
}

async fn try_tidy_up(files: &MemoryFiles) -> Result<(), String> {
    let notes = Notes::from_env().since(files.tidied_until());
    let notes = &notes[..notes.len().min(tidy::MAX_NOTES)];
    let tidier = OpenAiTidier::from_env();
    println!("Tidying up {} turns with {}, without saving...\n", notes.len(), tidier.model());

    let now = Local::now();
    let before = files.load();
    let started = std::time::Instant::now();
    let answer = tidier.tidy(&tidy::input(&before, notes, now)).await.map_err(|e| e.to_string())?;
    let tidied = tidy::check(&answer, &before, now)?;
    print_tidied(&tidied);
    println!("\nChanges:");
    for change in tidy::diff(&before, &tidied.lists) {
        println!("{change}");
    }
    println!("\n{:.1} s", started.elapsed().as_secs_f64());
    Ok(())
}

async fn migrate(files: &MemoryFiles, out: PathBuf) -> Result<(), String> {
    let old = Mem0Client::from_env().all().await.map_err(|e| format!("can't read mem0: {e}"))?;
    let tidier = OpenAiTidier::from_env();
    println!("{} memories in mem0; tidying them up with {}...", old.len(), tidier.model());

    let now = Local::now();
    let before = files.load();
    let answer = tidier.tidy(&tidy::migration_input(&before, &old, now)).await.map_err(|e| e.to_string())?;
    let tidied = tidy::check(&answer, &before, now)?;
    print_tidied(&tidied);

    std::fs::write(&out, answer).map_err(|e| format!("can't write {}: {e}", out.display()))?;
    println!("\nWritten to {}. Correct it if needed, then: junior-memory apply {}", out.display(), out.display());
    Ok(())
}

async fn apply(files: &MemoryFiles, file: PathBuf) -> Result<(), String> {
    if junior_is_running() {
        return Err("Junior is running, and a tidy-up would write over the new lists: \
                    sudo systemctl stop junior, apply, then sudo systemctl start junior"
            .into());
    }
    let text = std::fs::read_to_string(&file).map_err(|e| format!("can't read {}: {e}", file.display()))?;
    let now = Local::now();
    let before = files.load();
    // Checked like a tidy-up, but it may replace the lists completely.
    let tidied = tidy::check(&text, &Lists::default(), now)?;
    files.save(&before, &tidied.lists, &tidied.diary, now).map_err(|e| format!("can't save: {e}"))?;
    print_tidied(&tidied);
    Mem0Client::from_env().add_diary(&tidied.diary).await.map_err(|e| format!("can't add the diary to mem0: {e}"))?;
    println!("\nSaved in {}. Restart Junior to use it.", files.dir().display());
    Ok(())
}

/// Whether the `junior` service runs. Without systemd (e.g. on a laptop), it doesn't.
fn junior_is_running() -> bool {
    std::process::Command::new("systemctl")
        .args(["is-active", "--quiet", "junior"])
        .status()
        .is_ok_and(|status| status.success())
}

fn print_lists(lists: &Lists) {
    println!("Quién soy ({}):", lists.facts.len());
    for fact in &lists.facts {
        println!("- {fact}");
    }
    println!("\nEstos días ({}):", lists.these_days.len());
    for current in &lists.these_days {
        println!("- {} (hasta {})", current.what, current.until.format("%Y-%m-%d"));
    }
}

fn print_tidied(tidied: &Tidied) {
    print_lists(&tidied.lists);
    println!("\nDiario ({}):", tidied.diary.len());
    for line in &tidied.diary {
        println!("- {line}");
    }
}
