/// `Junior`: the state, and the two decisions of a turn.
///
/// ```text
///  event ──▶ junior.start_turn() ──▶ Step
///                                      │ AskModel
///                                      ▼
///                          shell calls the model (I/O)
///                                      │ Reply
///                                      ▼
///                           junior.finish_turn() ──▶ Plan ──▶ shell carries it out (I/O)
/// ```
///
/// It is pure: no slots, no network, no clock. Anything that must survive a restart is saved
/// by the actor that owns it (e.g. the reminders); `Junior` only sees the open list.
use std::time::Instant;

use junior_protocol::Emotion;

use crate::availability::{Availability, Speech};
use crate::calendar::{self, CalendarEvent};
use crate::camera::{self, CameraPermission};
use crate::event::Event;
use crate::plan::{BodyCommand, Intent, Plan, Remember, Reply, Then};
use crate::quiet::Quiet;
use crate::reminders::{self, NewReminder, Reminder};
use crate::session::{Session, Turn};
use crate::time::{self, Now};
use crate::wake;

/// Sounds with less human speech than this (per the local VAD) are noise: a door, a cup,
/// music. They are dropped, so the model never answers a sound without words.
pub const MIN_SPEECH_MS: u64 = 250;
/// Initiatives in a row that nobody answered, after which Junior waits until someone talks.
pub const MAX_UNANSWERED_INITIATIVES: u32 = 2;

/// What to do with an event, decided before the model is asked.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// Ask the model. The shell adds the long-term memories, because fetching them is I/O.
    AskModel(Prompt),
    /// A fixed sentence (or a face); the model is not asked.
    Say(Vec<BodyCommand>),
    /// Transcribe the audio on the robot only, and come back with [Event::HeardWhileAsleep].
    CheckWakePhrase,
    /// Dropped.
    Nothing,
}

/// What the model gets: the request, the session and the "Now" part of the system prompt.
#[derive(Debug, Clone, PartialEq)]
pub struct Prompt {
    pub ask: Ask,
    pub history: Vec<Turn>,
    /// What the model needs to know about right now: the time, the open reminders and the
    /// calendar.
    pub context: String,
}

/// The request to the model.
#[derive(Debug, Clone, PartialEq)]
pub enum Ask {
    /// Answer the audio the user said.
    Audio,
    /// Start something, or do nothing.
    Initiative { idle_minutes: u64 },
    /// Say the due reminders; `note` says which.
    Reminders { note: String },
    /// React to the photo.
    Photo,
}

#[derive(Debug, Default)]
pub struct Junior {
    asleep: bool,
    /// Until when Junior's own voice is muted.
    quiet: Quiet,
    /// Initiatives in a row nobody answered.
    unanswered_initiatives: u32,
    session: Session,
    camera: CameraPermission,
    /// The open reminders, for the prompt.
    reminders: Vec<Reminder>,
    /// The events of the coming days, or None without calendars.
    agenda: Option<Vec<CalendarEvent>>,
    /// The event of the current turn, so `finish_turn` knows the rules for it.
    turn: Option<Event>,
    /// What Junior said in a voice turn, until the transcript of the user completes it.
    said: Option<String>,
}

impl Junior {
    pub fn is_asleep(&self) -> bool {
        self.asleep
    }

    /// May Junior talk now? From all the reasons to be silent.
    pub fn availability(&self) -> Availability {
        Availability::combine(self.asleep, &self.quiet)
    }

    /// When the camera turns off by itself, if it is on.
    pub fn camera_until(&self) -> Option<Instant> {
        self.camera.until()
    }

    /// The open reminders, as the reminder actor published them.
    pub fn set_open_reminders(&mut self, reminders: Vec<Reminder>) {
        self.reminders = reminders;
    }

    /// The events of the coming days, as the calendar actor published them. None: there are
    /// no calendars, so the prompt doesn't mention them.
    pub fn set_agenda(&mut self, agenda: Option<Vec<CalendarEvent>>) {
        self.agenda = agenda;
    }

    /// Decision 1: should we ask the model?
    pub fn start_turn(&mut self, event: Event, now: Now) -> Step {
        let free = self.availability().speech(now.instant) == Speech::Free;
        let ask = match &event {
            Event::UserSpoke { .. } if self.asleep => return Step::CheckWakePhrase,
            Event::UserSpoke { speech_ms: Some(ms) } if *ms < MIN_SPEECH_MS => {
                println!("[Junior] no speech ({ms} ms), dropped");
                return Step::Nothing;
            }
            Event::UserSpoke { .. } => {
                // Someone talked: Junior may take the initiative again later.
                self.unanswered_initiatives = 0;
                Ask::Audio
            }
            Event::HeardWhileAsleep(text) => {
                // The transcript is not logged: while asleep, what is said is private.
                if !wake::is_wake_phrase(text) {
                    println!("[Junior] asleep, no wake-up phrase");
                    return Step::Nothing;
                }
                println!("[Junior] woke up");
                self.asleep = false;
                return Step::Say(vec![BodyCommand::Emotion(Emotion::Happy)]);
            }
            Event::NobodyTalked { .. } if !free => {
                println!("[Junior] initiative dropped: Junior can't talk freely");
                return Step::Nothing;
            }
            Event::NobodyTalked { minutes } => {
                if self.unanswered_initiatives >= MAX_UNANSWERED_INITIATIVES {
                    println!("[Junior] initiative skipped: {} in a row unanswered", self.unanswered_initiatives);
                    return Step::Nothing;
                }
                self.unanswered_initiatives += 1;
                Ask::Initiative { idle_minutes: *minutes }
            }
            // Junior's words would be muted (or Junior sleeps), so the model isn't asked.
            Event::ReminderDue(due) if !free => {
                println!("[Junior] can't talk freely, saying {} reminder(s)", due.len());
                return Step::Say(fixed_reminders(due).body);
            }
            Event::ReminderDue(due) => Ask::Reminders { note: reminders::due_note(due, now.local) },
            Event::PhotoTaken => Ask::Photo,
            // Said like when it started, in the system voice.
            Event::CameraTimedOut => {
                self.camera.stop();
                println!("[Camera] turned off: time is up");
                return Step::Say(vec![BodyCommand::Notice(camera::CAMERA_OFF.into())]);
            }
        };
        self.turn = Some(event);
        Step::AskModel(Prompt {
            ask,
            history: self.session.recent(now.instant),
            context: self.context(now),
        })
    }

    /// Decision 2: what the model's `reply` really becomes.
    pub fn finish_turn(&mut self, reply: Reply, now: Now) -> Plan {
        let Some(event) = self.turn.take() else {
            eprintln!("[Junior] a reply without a turn, dropped");
            return Plan::default();
        };
        // The reminder is already off the list, so if the model says nothing (e.g. only an
        // emotion), the fixed sentence makes sure it is heard.
        if let Event::ReminderDue(due) = &event
            && !reply.intents.iter().any(|i| matches!(i, Intent::Say(_)))
        {
            return self.remember_junior(fixed_reminders(due), now);
        }

        let mut changes_quiet = false;
        for intent in &reply.intents {
            if let Intent::BeQuiet { minutes } = intent {
                changes_quiet = true;
                let duration = self.quiet.start(*minutes, now.instant);
                println!("[Junior] quiet for {}s", duration.as_secs());
            }
        }
        // A turn that changes the quiet is always said: "ya puedes hablar" isn't muted by the
        // quiet it ends, and "cállate" gets its answer before the quiet starts.
        let speech = if changes_quiet { Speech::Free } else { self.availability().speech(now.instant) };

        let from_user = event.from_user();
        let mut plan = Plan::default();
        let mut look = false;
        let mut sleep = false;

        for intent in reply.intents {
            match intent {
                Intent::Say(text) if speech == Speech::Free => plan.body.push(BodyCommand::Say(text)),
                Intent::Say(text) => println!("[Junior] quiet, not saying: {text:?}"),
                Intent::Emotion(emotion) => plan.body.push(BodyCommand::Emotion(emotion)),
                Intent::Move(movement) => plan.body.push(BodyCommand::Move(movement)),
                Intent::Play(sound) => plan.body.push(BodyCommand::Play(sound)),
                Intent::BeQuiet { .. } => {}

                Intent::Remind { what, at } if from_user => match reminders::parse_at(&at, now.local) {
                    Ok(at) => plan.reminders.add.push(NewReminder { what, at }),
                    Err(e) => {
                        eprintln!("[Reminder] not saved ({what:?}): {e}");
                        plan.body.push(BodyCommand::Notice(reminders::NOT_SAVED.into()));
                    }
                },
                Intent::CancelReminder(id) if from_user => plan.reminders.cancel.push(id),
                Intent::Remind { .. } | Intent::CancelReminder(_) => {
                    println!("[Reminder] ignored: nobody asked for it ({intent:?})");
                }

                Intent::AllowCamera { minutes } if from_user => {
                    let was_allowed = self.camera.is_allowed(now.instant);
                    let duration = self.camera.allow(minutes, now.instant);
                    if !duration.is_zero() {
                        println!("[Camera] allowed for {}s", duration.as_secs());
                        plan.body.push(BodyCommand::Notice(camera::camera_on(duration)));
                    } else if was_allowed {
                        println!("[Camera] turned off");
                        plan.body.push(BodyCommand::Notice(camera::CAMERA_OFF.into()));
                    }
                }
                Intent::AllowCamera { .. } => {
                    println!("[Camera] allow_camera ignored: nobody asked for it");
                }

                Intent::Look if !event.may_look_and_sleep() => println!("[Camera] look ignored: {event:?}"),
                Intent::Look if self.camera.is_allowed(now.instant) => look = true,
                Intent::Look if from_user => {
                    println!("[Camera] look refused: camera not allowed");
                    plan.body.push(BodyCommand::Notice(camera::NO_PERMISSION.into()));
                }
                Intent::Look => println!("[Camera] look ignored: camera not allowed"),

                Intent::Sleep if !event.may_look_and_sleep() => println!("[Junior] sleep ignored: {event:?}"),
                Intent::Sleep => {
                    sleep = true;
                    if self.camera.is_allowed(now.instant) {
                        self.camera.stop();
                        println!("[Camera] turned off: going to sleep");
                        plan.body.push(BodyCommand::Notice(camera::CAMERA_OFF.into()));
                    }
                }
            }
        }

        // Going to sleep (later in the same turn) also cancels the look.
        plan.then = if sleep {
            Then::Sleep
        } else if look && self.camera.is_allowed(now.instant) {
            Then::Look
        } else {
            Then::Nothing
        };
        if sleep {
            // This turn still runs (e.g. "buenas noches"); from the next event on, Junior sleeps.
            println!("[Junior] going to sleep");
            self.asleep = true;
        }

        if from_user {
            // Reminders live in their own list; in mem0 they would never expire and look
            // like open reminders long after they were said or cancelled.
            plan.remember =
                if plan.reminders.is_empty() { Remember::LongTerm } else { Remember::SessionOnly };
            // The transcript completes the turn (see `add_transcript`).
            self.said = plan.said();
            plan
        } else {
            // The other turns have nothing from the user: the session only.
            self.remember_junior(plan, now)
        }
    }

    /// The model failed. A due reminder is still said, as a fixed sentence; anything else is
    /// dropped.
    pub fn model_failed(&mut self, now: Now) -> Plan {
        match self.turn.take() {
            Some(Event::ReminderDue(due)) => self.remember_junior(fixed_reminders(&due), now),
            _ => Plan::default(),
        }
    }

    /// The transcript of the user's audio, which arrives after the plan so it never delays
    /// the reply. Completes the turn in the session and returns it, for long-term memory.
    pub fn add_transcript(&mut self, user: Option<String>, now: Now) -> Option<Turn> {
        let turn = Turn { user, junior: self.said.take() };
        if turn.user.is_none() && turn.junior.is_none() {
            return None;
        }
        self.session.push(now.instant, turn.clone());
        Some(turn)
    }

    /// What the model needs to know about right now. Each part comes from its module.
    fn context(&self, now: Now) -> String {
        let mut parts = vec![time::context(now.local), reminders::context(&self.reminders)];
        if let Some(agenda) = &self.agenda {
            parts.push(calendar::context(agenda, now.local));
        }
        parts.join("\n")
    }

    /// Keeps what Junior said in a turn without the user in the session.
    fn remember_junior(&mut self, mut plan: Plan, now: Now) -> Plan {
        plan.remember = Remember::SessionOnly;
        if let Some(junior) = plan.said() {
            self.session.push(now.instant, Turn { user: None, junior: Some(junior) });
        }
        plan
    }
}

/// The due reminders as fixed sentences in the system voice, for when Junior can't say them.
fn fixed_reminders(due: &[Reminder]) -> Plan {
    Plan {
        body: due.iter().map(|r| BodyCommand::Notice(reminders::fixed_sentence(r))).collect(),
        ..Plan::default()
    }
}
