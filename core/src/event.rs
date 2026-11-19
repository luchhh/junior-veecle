/// Something that happened, and what Junior may do in the turn it starts.
use chrono::{DateTime, Local};

use crate::calendar::CalendarEvent;
use crate::reminders::Reminder;

/// A fact, named in the past tense. What the core doesn't need (the audio, the photo) stays
/// in the shell.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Someone made a sound. `speech_ms` is how much human speech it has, per the local VAD,
    /// or `None` if the check failed.
    UserSpoke { speech_ms: Option<u64> },
    /// The local transcript of a sound heard while asleep.
    HeardWhileAsleep(crate::wake::Heard),
    /// Nobody talked to Junior for this many minutes: it may start something on its own.
    /// `roll` is a random number, to draw what kind of initiative (see [crate::initiative]).
    NobodyTalked { minutes: u64, roll: u64 },
    /// These reminders are due: Junior says them in its own words.
    ReminderDue(Vec<Reminder>),
    /// Junior took a photo: it reacts to what it sees.
    PhotoTaken,
    /// The camera window ended.
    CameraTimedOut,
    /// A meeting started (see [crate::CalendarEvent::is_meeting]): Junior sleeps through it.
    MeetingStarted,
    /// The meeting ended, and its grace time too: Junior wakes up.
    MeetingEnded,
    /// The alert time of these events came (see [CalendarEvent::alert_times]): Junior tells
    /// the user they are coming. `at` is the alert time, so the next alerts come after it.
    Upcoming { at: DateTime<Local>, events: Vec<CalendarEvent> },
}

/// Who may do what: the event of a turn decides which requests of the model count.
///
/// | Event          | Change reminders | Allow the camera | Look        | Sleep |
/// |----------------|------------------|------------------|-------------|-------|
/// | `UserSpoke`    | yes              | yes              | if allowed  | yes   |
/// | `NobodyTalked` | no               | no               | if allowed  | yes   |
/// | `ReminderDue`  | no               | no               | no          | no    |
/// | `Upcoming`     | no               | no               | no          | no    |
/// | `PhotoTaken`  | no               | no               | no          | no    |
///
/// When Junior can't talk freely ([Speech::SystemVoice]), or the user is in a meeting
/// ([Speech::Brief]):
///
/// | Event            | `SystemVoice`                              | `Brief`                                          |
/// |------------------|--------------------------------------------|--------------------------------------------------|
/// | `NobodyTalked`   | dropped                                    | dropped                                          |
/// | `ReminderDue`    | a fixed sentence: "Recordatorio: la ropa." | "Recordatorio.", and postponed to the meeting's end |
/// | `Upcoming`       | a fixed sentence: "Dentista en 1 hora."    | "Evento.", and announced when the meeting ends, if it hasn't started |
/// | `CameraTimedOut` | a fixed sentence: "Cámara apagada."        | can't happen: the camera turns off when a meeting starts |
///
/// [Speech::SystemVoice]: crate::Speech::SystemVoice
/// [Speech::Brief]: crate::Speech::Brief
impl Event {
    /// Someone talked: Junior may change reminders and allow the camera.
    pub fn from_user(&self) -> bool {
        matches!(self, Event::UserSpoke { .. })
    }

    /// Junior may look (if the camera is allowed) and go to sleep.
    pub fn may_look_and_sleep(&self) -> bool {
        matches!(self, Event::UserSpoke { .. } | Event::NobodyTalked { .. })
    }
}
