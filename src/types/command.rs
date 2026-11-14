use junior_protocol::Emotion;
use serde::{Deserialize, Serialize};
use veecle_os::runtime::Storable;

/// Sequence of robot commands parsed from the LLM response.
///
/// An event slot: a sequence written over before the executor took it would be lost. So the
/// writer keeps an [Outbox](crate::outbox::Outbox) and writes the next sequence only after
/// the executor reports this `seq` in [BodyTaken].
#[derive(Debug, Clone, Default, Storable, Serialize, Deserialize)]
pub struct CommandSequence {
    pub commands: Vec<RobotCommand>,
    /// Given by the writer's outbox: 1, 2, 3…
    pub seq: u64,
}

/// The `seq` of the last [CommandSequence] the executor took, written back by the executor.
#[derive(Debug, Clone, Default, PartialEq, Storable, Serialize, Deserialize)]
pub struct BodyTaken {
    pub seq: u64,
}

/// A single robot command, as executed by the command executor.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "command", rename_all = "lowercase")]
pub enum RobotCommand {
    Speak { body: String },
    Forward { secs: f64 },
    Backward { secs: f64 },
    Left { deg: f64 },
    Right { deg: f64 },
    #[serde(rename = "happy_dance")]
    HappyDance,
    #[serde(rename = "happy_birthday_giorgio")]
    HappyBirthdayGiorgio,
    #[serde(rename = "set_emotion")]
    SetEmotion { emotion: Emotion },
    /// Skip `speak` for this many minutes; 0 lets Junior talk again.
    #[serde(rename = "be_quiet")]
    BeQuiet { minutes: f64 },
    /// Go to sleep after this turn. Handled by the audio actor, which then only listens
    /// locally for the wake-up phrase.
    Sleep,
    /// Remind the user of `what` at `at` (local time, as the model wrote it). Checked and
    /// handed to the reminder actor by the audio actor.
    Remind { what: String, at: String },
    #[serde(rename = "cancel_reminder")]
    CancelReminder { id: u64 },
    /// Take a photo and react to it. Handled by the audio actor, only while the camera is allowed.
    Look,
    /// Allow the camera for this many minutes; 0 turns it off. Handled by the audio actor.
    #[serde(rename = "allow_camera")]
    AllowCamera { minutes: f64 },
    /// A fixed sentence from Junior's code, never from the model (e.g. a reminder while
    /// asleep, "the camera is on"). Said in the system voice, even while quiet, so it can't be missed.
    Notice { body: String },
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

impl RobotCommand {
    /// Turns the `respond` tool arguments into commands: the emotion first, so the face
    /// reacts right away, then `be_quiet`, so "you can talk again" isn't itself muted,
    /// then what to say, then the other actions in order, then the reminders. Empty parts
    /// ("" to say, "none" emotion, no actions) produce no command.
    pub fn from_response(args: &str) -> Result<Vec<Self>, serde_json::Error> {
        let response: Response = serde_json::from_str(args)?;
        let mut commands = Vec::with_capacity(response.actions.len() + 2);

        if response.emotion != "none" {
            let emotion = serde_json::from_value(serde_json::Value::String(response.emotion))?;
            commands.push(RobotCommand::SetEmotion { emotion });
        }

        let (quiet, actions): (Vec<Action>, Vec<Action>) =
            response.actions.into_iter().partition(|a| matches!(a.kind, ActionKind::BeQuiet));
        commands.extend(quiet.into_iter().map(Action::into_command));

        let say = response.say.trim();
        if !say.is_empty() {
            commands.push(RobotCommand::Speak { body: say.to_owned() });
        }
        commands.extend(actions.into_iter().map(Action::into_command));
        commands.extend(
            response.reminders.into_iter().map(|r| RobotCommand::Remind { what: r.what, at: r.at }),
        );

        Ok(commands)
    }
}

impl Action {
    fn into_command(self) -> RobotCommand {
        match self.kind {
            ActionKind::Forward => RobotCommand::Forward { secs: self.value },
            ActionKind::Backward => RobotCommand::Backward { secs: self.value },
            ActionKind::Left => RobotCommand::Left { deg: self.value },
            ActionKind::Right => RobotCommand::Right { deg: self.value },
            ActionKind::HappyDance => RobotCommand::HappyDance,
            ActionKind::HappyBirthdayGiorgio => RobotCommand::HappyBirthdayGiorgio,
            ActionKind::BeQuiet => RobotCommand::BeQuiet { minutes: self.value },
            ActionKind::Sleep => RobotCommand::Sleep,
            // A reminder number is a small whole number; anything else matches no reminder.
            ActionKind::CancelReminder => RobotCommand::CancelReminder { id: self.value as u64 },
            ActionKind::Look => RobotCommand::Look,
            ActionKind::AllowCamera => RobotCommand::AllowCamera { minutes: self.value },
        }
    }
}
