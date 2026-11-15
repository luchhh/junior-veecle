/// The tidy-up: a model reads the new rough notes and Junior's memory, and returns the
/// updated lists and the new diary lines (see [crate::memory]).
///
/// The prompt is `prompts/tidy.md`, the input is [input], and the answer follows [SCHEMA]
/// (structured output). [check] reads the answer and fixes or rejects what can't be right.
use chrono::{DateTime, Local, NaiveDate};
use serde::Deserialize;

use crate::memory::{Current, DiaryLine, Lists, Note};

/// What the tidy-up model is told to do.
pub const INSTRUCTIONS: &str = include_str!("../../prompts/tidy.md");

/// The answer's JSON schema, for `response_format` (strict: every field is there).
pub const SCHEMA: &str = r#"{
  "type": "object",
  "properties": {
    "facts": { "type": "array", "items": { "type": "string" } },
    "these_days": {
      "type": "array",
      "items": {
        "type": "object",
        "properties": {
          "what": { "type": "string" },
          "until": { "type": "string", "description": "The last day it matters, YYYY-MM-DD." }
        },
        "required": ["what", "until"],
        "additionalProperties": false
      }
    },
    "diary": {
      "type": "array",
      "items": {
        "type": "object",
        "properties": {
          "date": { "type": "string", "description": "YYYY-MM-DD." },
          "what": { "type": "string" }
        },
        "required": ["date", "what"],
        "additionalProperties": false
      }
    }
  },
  "required": ["facts", "these_days", "diary"],
  "additionalProperties": false
}"#;

/// Notes in one tidy-up at most; more (e.g. after days off) are tidied up in batches.
pub const MAX_NOTES: usize = 150;
/// A tidy-up that drops more than half of the facts (when there are at least this many) is
/// rejected: it is much more likely a mistake than a change of life.
pub const MIN_FACTS_TO_GUARD: usize = 6;

const DATE: &str = "%Y-%m-%d";

/// What the tidy-up gave, checked.
#[derive(Debug, Clone, PartialEq)]
pub struct Tidied {
    pub lists: Lists,
    pub diary: Vec<DiaryLine>,
}

/// The model's input: the time, the current lists and the new notes.
pub fn input(lists: &Lists, notes: &[Note], now: DateTime<Local>) -> String {
    let mut text = header(lists, now);
    text.push_str("\n\n## New notes\n");
    for note in notes {
        let at = note.at.format("%Y-%m-%d %H:%M");
        for (who, said) in [("Persona", &note.user), ("Junior", &note.junior)] {
            if let Some(said) = said {
                text.push_str(&format!("[{at}] {who}: {said}\n"));
            }
        }
    }
    text
}

/// The input to start from the memories of the old memory system (mem0), with the time each
/// was saved, instead of notes.
pub fn migration_input(lists: &Lists, old: &[(DateTime<Local>, String)], now: DateTime<Local>) -> String {
    let mut text = header(lists, now);
    text.push_str(
        "\n\n## Old memories\nInstead of notes: the memories of Junior's old memory system, with the \
         day each was saved. They were taken from single sentences, so many are passing states, \
         repeats, song lyrics or misheard words. Apply the same rules. In `these_days`, only what \
         still matters after now; the diary can have what happened, with its day.\n",
    );
    for (at, memory) in old {
        text.push_str(&format!("[{}] {memory}\n", at.format("%Y-%m-%d %H:%M")));
    }
    text
}

fn header(lists: &Lists, now: DateTime<Local>) -> String {
    let mut text = format!("{}\n\n## Quién soy (facts)\n", crate::time::context(now));
    if lists.facts.is_empty() {
        text.push_str("(empty)\n");
    }
    for fact in &lists.facts {
        text.push_str(&format!("- {fact}\n"));
    }
    text.push_str("\n## Estos días (these_days)\n");
    if lists.these_days.is_empty() {
        text.push_str("(empty)\n");
    }
    for current in &lists.these_days {
        text.push_str(&format!("- [until {}] {}\n", current.until.format(DATE), current.what));
    }
    text.trim_end().to_string()
}

/// The answer, as the schema says.
#[derive(Debug, Deserialize)]
struct Answer {
    facts: Vec<String>,
    these_days: Vec<AnswerCurrent>,
    diary: Vec<AnswerDiary>,
}

#[derive(Debug, Deserialize)]
struct AnswerCurrent {
    what: String,
    until: String,
}

#[derive(Debug, Deserialize)]
struct AnswerDiary {
    date: String,
    what: String,
}

/// Reads the model's answer. Empty and repeated lines are dropped, and so are lines of "estos
/// días" that already ended and diary lines from the future, with a log. An answer that drops
/// too many facts is rejected: the current lists stay.
pub fn check(answer: &str, before: &Lists, now: DateTime<Local>) -> Result<Tidied, String> {
    let answer: Answer = serde_json::from_str(answer).map_err(|e| format!("can't read the answer: {e}"))?;
    let today = now.date_naive();

    let mut facts: Vec<String> = vec![];
    for fact in answer.facts {
        let fact = fact.trim().to_string();
        if !fact.is_empty() && !facts.contains(&fact) {
            facts.push(fact);
        }
    }
    if before.facts.len() >= MIN_FACTS_TO_GUARD && facts.len() * 2 < before.facts.len() {
        return Err(format!("it drops too many facts: {} of {}", before.facts.len() - facts.len(), before.facts.len()));
    }

    let mut these_days: Vec<Current> = vec![];
    for c in answer.these_days {
        let what = c.what.trim().to_string();
        if what.is_empty() || these_days.iter().any(|t| t.what == what) {
            continue;
        }
        match NaiveDate::parse_from_str(c.until.trim(), DATE) {
            Ok(until) if until >= today => these_days.push(Current { what, until }),
            Ok(until) => println!("[Memory] dropped, it ended on {until}: {what:?}"),
            Err(e) => eprintln!("[Memory] dropped, can't read its end {:?} ({e}): {what:?}", c.until),
        }
    }

    let mut diary = vec![];
    for d in answer.diary {
        let what = d.what.trim().to_string();
        if what.is_empty() {
            continue;
        }
        match NaiveDate::parse_from_str(d.date.trim(), DATE) {
            Ok(date) if date <= today => diary.push(DiaryLine { date, what }),
            Ok(date) => eprintln!("[Memory] diary line dropped, {date} is in the future: {what:?}"),
            Err(e) => eprintln!("[Memory] diary line dropped, can't read its date {:?} ({e}): {what:?}", d.date),
        }
    }

    Ok(Tidied { lists: Lists { facts, these_days }, diary })
}

/// What changed between two versions of the lists, one line each, for the log.
pub fn diff(before: &Lists, after: &Lists) -> Vec<String> {
    let mut changes = vec![];
    for fact in before.facts.iter().filter(|f| !after.facts.contains(f)) {
        changes.push(format!("- quién soy: {fact}"));
    }
    for fact in after.facts.iter().filter(|f| !before.facts.contains(f)) {
        changes.push(format!("+ quién soy: {fact}"));
    }
    let line = |c: &Current| format!("{} (hasta {})", c.what, c.until.format(DATE));
    for c in before.these_days.iter().filter(|c| !after.these_days.contains(c)) {
        changes.push(format!("- estos días: {}", line(c)));
    }
    for c in after.these_days.iter().filter(|c| !before.these_days.contains(c)) {
        changes.push(format!("+ estos días: {}", line(c)));
    }
    changes
}
