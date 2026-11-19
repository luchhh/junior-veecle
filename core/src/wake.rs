//! Deterministic, forgiving check for the wake-up phrase in a local transcript.
//!
//! The transcript comes from a small on-device model, so words can come out slightly
//! wrong ("Júnior", "despiértate", "Junior, wake up."). A transcript wakes Junior when
//! one word is close enough to the name and one word (or two adjacent words, for
//! "wake up") is close enough to a wake word, by edit distance, right next to each other
//! or with one word between ("Junior, despierta ya", "O Junior, despierta").
//!
//! The model is primed with the wake-up phrase, and on unclear audio it may write it out
//! without anyone saying it. So the transcript must also be sure enough ([MIN_LOGPROB]).

/// What the on-device model heard while Junior sleeps, and how sure it was.
#[derive(Debug, Clone, PartialEq)]
pub struct Heard {
    pub text: String,
    /// The model's average log-probability per word, in its least sure segment: 0 is sure.
    pub logprob: f64,
}

/// Below this, a wake-up phrase is likely made up. Measured on the robot: real wake-ups
/// scored -0.35 to -0.53, made-up ones -0.68 and -0.75.
pub const MIN_LOGPROB: f64 = -0.6;

/// How Junior's name may be written once normalized.
const NAMES: &[&str] = &["junior"];
/// Words close to the name that are other words: "junio" (June) is one letter away.
const NOT_NAMES: &[&str] = &["junio"];
/// Wake words, normalized; "wakeup" matches the two words "wake up".
const WAKE_WORDS: &[&str] = &["despierta", "despiertate", "wakeup"];
/// Minimum similarity (1 - edit distance / longer length) for a word to count.
/// Measured on real recordings: wake phrases scored 1.0, other sentences at most 0.64.
pub const MIN_SIMILARITY: f64 = 0.75;
/// At most this many words between the name and the wake word. Farther apart, they are two
/// words in some other sentence ("desde junio estamos en el despliegue").
const MAX_WORDS_BETWEEN: usize = 1;

pub fn is_wake_phrase(text: &str) -> bool {
    let words = normalize(text);
    let names: Vec<usize> = (0..words.len())
        .filter(|&i| matches_any(&words[i], NAMES) && !NOT_NAMES.contains(&words[i].as_str()))
        .collect();
    // Where each wake word starts and ends: one word, or two ("wake up").
    let wake_words = (0..words.len()).filter(|&i| matches_any(&words[i], WAKE_WORDS)).map(|i| (i, i));
    let pairs = (1..words.len())
        .filter(|&i| matches_any(&format!("{}{}", words[i - 1], words[i]), WAKE_WORDS))
        .map(|i| (i - 1, i));
    wake_words.chain(pairs).any(|(start, end)| {
        names.iter().any(|&name| {
            let between = if name < start { start - name - 1 } else { name.saturating_sub(end + 1) };
            name != start && name != end && between <= MAX_WORDS_BETWEEN
        })
    })
}

fn matches_any(word: &str, targets: &[&str]) -> bool {
    targets.iter().any(|t| similarity(word, t) >= MIN_SIMILARITY)
}

/// Lowercase words without accents or punctuation.
fn normalize(text: &str) -> Vec<String> {
    text.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ñ' => 'n',
            c if c.is_alphabetic() => c,
            _ => ' ',
        })
        .collect::<String>()
        .split_whitespace()
        .map(str::to_owned)
        .collect()
}

/// 1 - Levenshtein distance / length of the longer word.
fn similarity(a: &str, b: &str) -> f64 {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut cur = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            cur.push((prev[j + 1] + 1).min(cur[j] + 1).min(prev[j] + usize::from(ca != cb)));
        }
        prev = cur;
    }
    1.0 - prev[b.len()] as f64 / a.len().max(b.len()).max(1) as f64
}
