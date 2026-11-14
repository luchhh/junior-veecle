/// What the model asks for ([Reply]), and what really happens ([Plan]).
///
/// The model only asks. The rules in [crate::junior] turn its [Reply] into a [Plan]: the
/// commands for the body, in order, and the rest for the actors that carry it out.
use junior_protocol::Emotion;
use serde::{Deserialize, Serialize};

use crate::reminders::ReminderChange;

/// What the model returned for one turn, in order: the emotion first, so the face reacts
/// right away, then `be_quiet`, so "you can talk again" isn't itself muted, then what to say,
/// then the other actions, then the reminders.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Reply {
    pub intents: Vec<Intent>,
}

/// One thing the model asked for.
#[derive(Debug, Clone, PartialEq)]
pub enum Intent {
    Say(String),
    Emotion(Emotion),
    Move(Move),
    Play(Sound),
    /// Junior's own voice is muted for this many minutes; 0 lets Junior talk again.
    BeQuiet { minutes: f64 },
    /// Go to sleep after this turn: Junior then only listens, locally, for the wake-up phrase.
    Sleep,
    /// Remind the user of `what` at `at` (local time, as the model wrote it).
    Remind { what: String, at: String },
    CancelReminder(u64),
    /// Take a photo and react to it.
    Look,
    /// Allow the camera for this many minutes; 0 turns it off.
    AllowCamera { minutes: f64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Move {
    Forward { secs: f64 },
    Backward { secs: f64 },
    Left { deg: f64 },
    Right { deg: f64 },
    HappyDance,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Sound {
    HappyBirthdayGiorgio,
}

/// What the executor runs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum BodyCommand {
    /// In Junior's own voice.
    Say(String),
    /// A fixed sentence from Junior's code, never from the model (e.g. a reminder while
    /// asleep, "the camera is on"). Said in the system voice, even while quiet, so it can't be missed.
    Notice(String),
    Emotion(Emotion),
    Move(Move),
    Play(Sound),
}

/// What really happens after the model answered. The shell carries it out in this order:
/// the body, the reminders, the memory, then `then`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Plan {
    /// To the executor, in order.
    pub body: Vec<BodyCommand>,
    /// To the reminder actor.
    pub reminders: ReminderChange,
    pub remember: Remember,
    pub then: Then,
}

/// Where the turn is remembered.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Remember {
    /// The session and long-term memory (mem0).
    LongTerm,
    /// Only the session (the last hour, word for word).
    SessionOnly,
    #[default]
    Nothing,
}

/// What follows the turn. One enum, so "look and sleep" can't be written.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Then {
    #[default]
    Nothing,
    /// Take a photo and let the model react to it.
    Look,
    /// From the next audio on, Junior sleeps.
    Sleep,
}

/// A plan that is only the body: a fixed sentence or a face.
impl From<Vec<BodyCommand>> for Plan {
    fn from(body: Vec<BodyCommand>) -> Self {
        Self { body, ..Self::default() }
    }
}

impl Plan {
    /// Everything said in this plan, in both voices, joined into one line.
    pub fn said(&self) -> Option<String> {
        said(&self.body)
    }
}

/// Everything said in these commands, in both voices, joined into one line.
pub fn said(body: &[BodyCommand]) -> Option<String> {
    let said: Vec<&str> = body
        .iter()
        .filter_map(|c| match c {
            BodyCommand::Say(text) | BodyCommand::Notice(text) => Some(text.as_str()),
            _ => None,
        })
        .collect();
    (!said.is_empty()).then(|| said.join(" "))
}

/// Arguments of the `respond` tool: the model's whole answer for one turn.
#[derive(Debug, Deserialize)]
struct Response {
    say: String,
    /// One of the emotions, or "none".
    emotion: String,
    actions: Vec<Action>,
    reminders: Vec<ReminderArgs>,
}

#[derive(Debug, Deserialize)]
struct ReminderArgs {
    what: String,
    at: String,
}

#[derive(Debug, Deserialize)]
struct Action {
    #[serde(rename = "type")]
    kind: ActionKind,
    /// Seconds for forward/backward, degrees for left/right, minutes for be_quiet and
    /// allow_camera, the reminder number for cancel_reminder, unused otherwise.
    value: f64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ActionKind {
    Forward,
    Backward,
    Left,
    Right,
    HappyDance,
    HappyBirthdayGiorgio,
    BeQuiet,
    Sleep,
    CancelReminder,
    Look,
    AllowCamera,
}

impl Reply {
    /// Reads the `respond` tool arguments, in the order of [Reply]. Empty parts ("" to say,
    /// "none" emotion, no actions) produce no intent.
    pub fn from_response(args: &str) -> Result<Self, serde_json::Error> {
        let response: Response = serde_json::from_str(args)?;
        let mut intents = Vec::with_capacity(response.actions.len() + 2);

        if response.emotion != "none" {
            let emotion = serde_json::from_value(serde_json::Value::String(response.emotion))?;
            intents.push(Intent::Emotion(emotion));
        }

        let (quiet, actions): (Vec<Action>, Vec<Action>) =
            response.actions.into_iter().partition(|a| matches!(a.kind, ActionKind::BeQuiet));
        intents.extend(quiet.into_iter().map(Action::into_intent));

        let say = response.say.trim();
        if !say.is_empty() {
            intents.push(Intent::Say(say.to_owned()));
        }
        intents.extend(actions.into_iter().map(Action::into_intent));
        intents.extend(
            response.reminders.into_iter().map(|r| Intent::Remind { what: r.what, at: r.at }),
        );

        Ok(Self { intents })
    }

    /// Only what the body can run, for a pipeline without Junior's rules (the Whisper one):
    /// what to say, the emotion, the movements and the sounds.
    pub fn into_body(self) -> Vec<BodyCommand> {
        self.intents
            .into_iter()
            .filter_map(|intent| match intent {
                Intent::Say(text) => Some(BodyCommand::Say(text)),
                Intent::Emotion(emotion) => Some(BodyCommand::Emotion(emotion)),
                Intent::Move(movement) => Some(BodyCommand::Move(movement)),
                Intent::Play(sound) => Some(BodyCommand::Play(sound)),
                _ => None,
            })
            .collect()
    }
}

impl Action {
    fn into_intent(self) -> Intent {
        match self.kind {
            ActionKind::Forward => Intent::Move(Move::Forward { secs: self.value }),
            ActionKind::Backward => Intent::Move(Move::Backward { secs: self.value }),
            ActionKind::Left => Intent::Move(Move::Left { deg: self.value }),
            ActionKind::Right => Intent::Move(Move::Right { deg: self.value }),
            ActionKind::HappyDance => Intent::Move(Move::HappyDance),
            ActionKind::HappyBirthdayGiorgio => Intent::Play(Sound::HappyBirthdayGiorgio),
            ActionKind::BeQuiet => Intent::BeQuiet { minutes: self.value },
            ActionKind::Sleep => Intent::Sleep,
            // A reminder number is a small whole number; anything else matches no reminder.
            ActionKind::CancelReminder => Intent::CancelReminder(self.value as u64),
            ActionKind::Look => Intent::Look,
            ActionKind::AllowCamera => Intent::AllowCamera { minutes: self.value },
        }
    }
}
