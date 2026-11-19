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
use std::sync::OnceLock;
use std::time::Instant;

use chrono::{DateTime, Local};
use junior_protocol::Emotion;

use crate::availability::{Availability, Speech};
use crate::calendar::{self, CalendarEvent};
use crate::camera::{self, CameraPermission};
use crate::event::Event;
use crate::initiative::{self, Initiatives};
use crate::memory::{self, Lists, Note};
use crate::plan::{BodyCommand, Intent, Plan, Reply, Then};
use crate::quiet::Quiet;
use crate::reminders::{self, NewReminder, Reminder, ReminderChange};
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
    /// Ask the model.
    AskModel(Prompt),
    /// A fixed sentence (or a face), maybe with a change to the reminders; the model is not
    /// asked.
    Say(Plan),
    /// Transcribe the audio on the robot only, and come back with [Event::HeardWhileAsleep].
    CheckWakePhrase,
    /// The wake-up phrase was heard. With a plan, Junior woke up and says it; without, the
    /// transcript wasn't sure enough. Either way, the shell keeps the audio, to check them.
    HeardWakePhrase(Option<Plan>),
    /// Dropped.
    Nothing,
}

/// What the model gets: the request, the session, and the parts of the system prompt that
/// change: what Junior remembers, and "Now".
#[derive(Debug, Clone, PartialEq)]
pub struct Prompt {
    pub ask: Ask,
    pub history: Vec<Turn>,
    /// "Quién soy" and "estos días" (see [crate::memory]); empty if there is nothing.
    pub memory: String,
    /// What the model needs to know about right now: the time, the open reminders and the
    /// calendar.
    pub context: String,
}

/// The request to the model.
#[derive(Debug, Clone, PartialEq)]
pub enum Ask {
    /// Answer the audio the user said.
    Audio,
    /// Start something, or do nothing; `note` says what (see [crate::initiative]), from the
    /// kind drawn, if any.
    Initiative { idle_minutes: u64, kind: Option<String>, note: String },
    /// Say the due reminders; `note` says which.
    Reminders { note: String },
    /// Tell the user about coming events; `note` says which.
    Upcoming { note: String },
    /// React to the photo.
    Photo,
}

/// Whether Junior sleeps, and why.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Sleep {
    #[default]
    Awake,
    /// Someone sent it to sleep: only the wake-up phrase wakes it.
    Asleep,
    /// The user is in a meeting: it wakes up by itself when the meeting ends (unless it was
    /// asleep before), or with the wake-up phrase.
    InMeeting { asleep_before: bool },
}

#[derive(Debug, Default)]
pub struct Junior {
    sleep: Sleep,
    /// Woken up during meetings that last until then: they don't send it back to sleep.
    woken_until: Option<DateTime<Local>>,
    /// Until when Junior's own voice is muted.
    quiet: Quiet,
    /// Initiatives in a row nobody answered.
    unanswered_initiatives: u32,
    /// The kind of the last initiative, so the next one is another.
    last_initiative: Option<String>,
    session: Session,
    camera: CameraPermission,
    /// The open reminders, for the prompt.
    reminders: Vec<Reminder>,
    /// What Junior remembers of the user, for the prompt.
    memory: Lists,
    /// The events of the coming days, or None without calendars.
    agenda: Option<Vec<CalendarEvent>>,
    /// The alerts up to then were announced (or dropped); set with the first agenda, so
    /// alerts before a restart aren't announced again.
    alerted_until: Option<DateTime<Local>>,
    /// Events whose alert came in a meeting: announced when it ends, if they haven't started.
    held_back: Vec<CalendarEvent>,
    /// The event of the current turn, so `finish_turn` knows the rules for it.
    turn: Option<Event>,
    /// What Junior said in a voice turn, until the transcript of the user completes it.
    said: Option<String>,
    /// The turns kept in the session since the shell last took them, for the rough notes.
    notes: Vec<Note>,
}

impl Junior {
    pub fn is_asleep(&self) -> bool {
        self.sleep != Sleep::Awake
    }

    /// May Junior talk now? From all the reasons to be silent.
    pub fn availability(&self) -> Availability {
        Availability::combine(self.is_asleep(), self.in_meeting(), &self.quiet)
    }

    /// When the camera turns off by itself, if it is on.
    pub fn camera_until(&self) -> Option<Instant> {
        self.camera.until()
    }

    /// "Quién soy" and "estos días", as the memory actor published them.
    pub fn set_memory(&mut self, lists: Lists) {
        self.memory = lists;
    }

    /// The open reminders, as the reminder actor published them.
    pub fn set_open_reminders(&mut self, reminders: Vec<Reminder>) {
        self.reminders = reminders;
    }

    /// The events of the coming days, as the calendar actor published them. None: there are
    /// no calendars, so the prompt doesn't mention them. Alerts are announced from the first
    /// agenda on (`now`).
    pub fn set_agenda(&mut self, agenda: Option<Vec<CalendarEvent>>, now: DateTime<Local>) {
        if agenda.is_some() {
            self.alerted_until.get_or_insert(now);
        }
        self.agenda = agenda;
    }

    /// The next time the calendar changes something for Junior: when a meeting starts (or
    /// now, if one is going on), when the one it sleeps through ends, or when events must be
    /// announced. The shell waits for it and comes back with the event.
    pub fn next_calendar_event(&self, now: DateTime<Local>) -> Option<(DateTime<Local>, Event)> {
        let alerted_until = self.alerted_until?;
        let alert = self
            .agenda
            .as_deref()
            .and_then(|agenda| calendar::next_alert(agenda, alerted_until, now))
            .map(|(at, events)| (at, Event::Upcoming { at, events }));
        // The alerts that came in the meeting, now that it is over.
        let held_back: Vec<CalendarEvent> =
            self.held_back.iter().filter(|e| !self.in_meeting() && e.start > now).cloned().collect();
        let held_back =
            (!held_back.is_empty()).then_some((now, Event::Upcoming { at: alerted_until, events: held_back }));
        // At the same time, the meeting starts first, and the alerts wait for its end.
        [self.next_meeting_event(now), held_back, alert].into_iter().flatten().min_by_key(|(at, _)| *at)
    }

    fn next_meeting_event(&self, now: DateTime<Local>) -> Option<(DateTime<Local>, Event)> {
        let agenda = self.agenda.as_deref()?;
        match self.sleep {
            // Now, if the meeting was cancelled or moved.
            Sleep::InMeeting { .. } => {
                Some((calendar::meeting_until(agenda, now).unwrap_or(now), Event::MeetingEnded))
            }
            Sleep::Awake | Sleep::Asleep => {
                let woken_until = self.woken_until.filter(|until| now < *until);
                if woken_until.is_none() && calendar::meeting_until(agenda, now).is_some() {
                    return Some((now, Event::MeetingStarted));
                }
                // Woken up: the next meeting after the ones it was woken in (which may have
                // grown since).
                let after = woken_until.unwrap_or(now);
                let next = calendar::next_meeting(agenda, after).into_iter().chain(woken_until).min()?;
                Some((next, Event::MeetingStarted))
            }
        }
    }

    /// Decision 1: should we ask the model?
    pub fn start_turn(&mut self, event: Event, now: Now) -> Step {
        // A meeting that ended while Junior was busy with something else.
        if let Sleep::InMeeting { asleep_before } = self.sleep
            && event != Event::MeetingEnded
            && self.meeting_until(now).is_none()
        {
            self.sleep = if asleep_before { Sleep::Asleep } else { Sleep::Awake };
        }
        let speech = self.availability().speech(now.instant);
        let free = speech == Speech::Free;
        let ask = match &event {
            Event::UserSpoke { .. } if self.is_asleep() => return Step::CheckWakePhrase,
            Event::UserSpoke { speech_ms: Some(ms) } if *ms < MIN_SPEECH_MS => {
                println!("[Junior] no speech ({ms} ms), dropped");
                return Step::Nothing;
            }
            Event::UserSpoke { .. } => {
                // Someone talked: Junior may take the initiative again later.
                self.unanswered_initiatives = 0;
                Ask::Audio
            }
            Event::HeardWhileAsleep(heard) => {
                // The transcript is not logged: while asleep, what is said is private.
                if !wake::is_wake_phrase(&heard.text) {
                    println!("[Junior] asleep, no wake-up phrase");
                    return Step::Nothing;
                }
                if heard.logprob < wake::MIN_LOGPROB {
                    println!("[Junior] asleep, a wake-up phrase not sure enough (logprob {:.2})", heard.logprob);
                    return Step::HeardWakePhrase(None);
                }
                println!("[Junior] woke up (logprob {:.2})", heard.logprob);
                self.sleep = Sleep::Awake;
                // Woken up in a meeting: the user wants to talk, it stays awake until it ends.
                self.woken_until = self.meeting_until(now);
                return Step::HeardWakePhrase(Some(vec![BodyCommand::Emotion(Emotion::Happy)].into()));
            }
            Event::NobodyTalked { .. } if !free => {
                println!("[Junior] initiative dropped: Junior can't talk freely");
                return Step::Nothing;
            }
            Event::NobodyTalked { minutes, roll } => {
                if self.unanswered_initiatives >= MAX_UNANSWERED_INITIATIVES {
                    println!("[Junior] initiative skipped: {} in a row unanswered", self.unanswered_initiatives);
                    return Step::Nothing;
                }
                self.unanswered_initiatives += 1;
                self.initiative(*minutes, *roll, now)
            }
            // Only "Recordatorio." in a meeting; the reminders come back after it.
            Event::ReminderDue(due) if speech == Speech::Brief => {
                let until = self.meeting_until(now).unwrap_or(now.local);
                println!("[Junior] in a meeting, {} reminder(s) postponed to {}", due.len(), until.format("%H:%M"));
                let postpone = due.iter().map(|r| Reminder { at: until, ..r.clone() }).collect();
                return Step::Say(Plan {
                    body: vec![BodyCommand::Notice(reminders::IN_MEETING.into())],
                    reminders: ReminderChange { postpone, ..ReminderChange::default() },
                    ..Plan::default()
                });
            }
            // Junior's words would be muted (or Junior sleeps), so the model isn't asked.
            Event::ReminderDue(due) if !free => {
                println!("[Junior] can't talk freely, saying {} reminder(s)", due.len());
                return Step::Say(fixed_reminders(due));
            }
            Event::ReminderDue(due) => Ask::Reminders { note: reminders::due_note(due, now.local) },
            Event::Upcoming { at, events } => {
                self.alerted_until = self.alerted_until.max(Some(*at));
                let titles: Vec<&str> = events.iter().map(|e| e.title.as_str()).collect();
                // Held back until now, or for later; those that started are too late.
                self.held_back.retain(|e| !events.contains(e) && e.start > now.local);
                match speech {
                    // Only "Evento." in a meeting; the events are announced after it.
                    Speech::Brief => {
                        println!("[Calendar] in a meeting, announced after it: {titles:?}");
                        self.held_back.extend(events.iter().cloned());
                        return Step::Say(vec![BodyCommand::Notice(calendar::IN_MEETING.into())].into());
                    }
                    Speech::SystemVoice => {
                        println!("[Calendar] can't talk freely, announcing {titles:?}");
                        return Step::Say(fixed_upcoming(events, now.local));
                    }
                    Speech::Free => Ask::Upcoming { note: calendar::upcoming_note(events, now.local) },
                }
            }
            Event::PhotoTaken => Ask::Photo,
            // Said like when it started, in the system voice.
            Event::CameraTimedOut => {
                self.camera.stop();
                println!("[Camera] turned off: time is up");
                return Step::Say(vec![BodyCommand::Notice(camera::CAMERA_OFF.into())].into());
            }
            Event::MeetingStarted => return self.meeting_started(now),
            Event::MeetingEnded => return self.meeting_ended(now),
        };
        self.turn = Some(event);
        Step::AskModel(Prompt {
            ask,
            history: self.session.recent(now.instant),
            memory: memory::context(&self.memory, now.local.date_naive()),
            context: self.context(now),
        })
    }

    /// Decision 2: what the model's `reply` really becomes.
    pub fn finish_turn(&mut self, reply: Reply, now: Now) -> Plan {
        let Some(event) = self.turn.take() else {
            eprintln!("[Junior] a reply without a turn, dropped");
            return Plan::default();
        };
        // The reminder is already off the list (the alert won't come again), so if the model
        // says nothing (e.g. only an emotion), the fixed sentence makes sure it is heard.
        if !reply.intents.iter().any(|i| matches!(i, Intent::Say(_)))
            && let Some(plan) = fixed(&event, now)
        {
            return self.remember_junior(plan, now);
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
            self.sleep = Sleep::Asleep;
        }

        if from_user {
            // The transcript completes the turn (see `add_transcript`).
            self.said = plan.said();
            plan
        } else {
            // The other turns have nothing from the user to wait for.
            self.remember_junior(plan, now)
        }
    }

    /// The model failed. A due reminder or a coming event is still said, as a fixed sentence;
    /// anything else is dropped.
    pub fn model_failed(&mut self, now: Now) -> Plan {
        match self.turn.take().and_then(|event| fixed(&event, now)) {
            Some(plan) => self.remember_junior(plan, now),
            None => Plan::default(),
        }
    }

    /// The transcript of the user's audio, which arrives after the plan so it never delays
    /// the reply. Completes the turn in the session and returns it.
    pub fn add_transcript(&mut self, user: Option<String>, now: Now) -> Option<Turn> {
        let turn = Turn { user, junior: self.said.take() };
        if turn.user.is_none() && turn.junior.is_none() {
            return None;
        }
        self.keep(turn.clone(), now);
        Some(turn)
    }

    /// The turns kept since the last call, for the rough notes.
    pub fn take_notes(&mut self) -> Vec<Note> {
        std::mem::take(&mut self.notes)
    }

    /// Brings back the session after a restart, from the rough notes. Older turns than the
    /// session's window are left out by the session itself.
    pub fn restore_session(&mut self, notes: &[Note], now: Now) {
        for note in notes {
            let Ok(age) = (now.local - note.at).to_std() else { continue };
            if let Some(at) = now.instant.checked_sub(age) {
                self.session.push(at, note.turn());
            }
        }
    }

    /// A meeting started: Junior sleeps through it, so nothing it hears goes to the cloud.
    fn meeting_started(&mut self, now: Now) -> Step {
        let woken = self.woken_until.is_some_and(|until| now.local < until);
        if self.in_meeting() || woken || self.meeting_until(now).is_none() {
            return Step::Nothing;
        }
        println!("[Junior] in a meeting: sleeping");
        self.sleep = Sleep::InMeeting { asleep_before: self.sleep == Sleep::Asleep };
        // Like going to sleep: the camera turns off.
        if !self.camera.is_allowed(now.instant) {
            return Step::Nothing;
        }
        self.camera.stop();
        println!("[Camera] turned off: in a meeting");
        Step::Say(vec![BodyCommand::Notice(camera::CAMERA_OFF.into())].into())
    }

    /// The meeting Junior slept through ended, unless the calendar says it goes on.
    fn meeting_ended(&mut self, now: Now) -> Step {
        let Sleep::InMeeting { asleep_before } = self.sleep else { return Step::Nothing };
        if self.meeting_until(now).is_some() {
            return Step::Nothing;
        }
        if asleep_before {
            println!("[Junior] the meeting ended: still asleep");
            self.sleep = Sleep::Asleep;
            return Step::Nothing;
        }
        println!("[Junior] the meeting ended: awake");
        self.sleep = Sleep::Awake;
        Step::Say(vec![BodyCommand::Emotion(Emotion::Happy)].into())
    }

    fn in_meeting(&self) -> bool {
        matches!(self.sleep, Sleep::InMeeting { .. })
    }

    /// When the meeting going on now ends, with its grace time.
    fn meeting_until(&self, now: Now) -> Option<DateTime<Local>> {
        calendar::meeting_until(self.agenda.as_deref()?, now.local)
    }

    /// Draws the kind of initiative (see [crate::initiative]) among those Junior has something
    /// to talk about for, and not the same as last time.
    fn initiative(&mut self, idle_minutes: u64, roll: u64, now: Now) -> Ask {
        static INITIATIVES: OnceLock<Result<Initiatives, String>> = OnceLock::new();
        match INITIATIVES.get_or_init(|| Initiatives::parse(initiative::PROMPT)) {
            Ok(initiatives) => {
                let holds = |when: initiative::When| when.holds(&self.memory, self.agenda.as_deref(), now.local);
                let kind = initiatives.pick(holds, self.last_initiative.as_deref(), roll);
                self.last_initiative = kind.map(|k| k.name.clone());
                Ask::Initiative {
                    idle_minutes,
                    kind: kind.map(|k| k.name.clone()),
                    note: initiatives.note(idle_minutes, kind),
                }
            }
            // The tests read the prompt, so this is only a safety net.
            Err(e) => {
                eprintln!("[Junior] can't read the initiative prompt: {e}");
                let note = format!(
                    "Nobody has talked to you for {idle_minutes} minutes. If you feel like it, start \
                     something on your own: say something, show an emotion or move a little. You \
                     can also do nothing."
                );
                Ask::Initiative { idle_minutes, kind: None, note }
            }
        }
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
    fn remember_junior(&mut self, plan: Plan, now: Now) -> Plan {
        if let Some(junior) = plan.said() {
            self.keep(Turn { user: None, junior: Some(junior) }, now);
        }
        plan
    }

    /// Keeps a turn in the session, and for the rough notes.
    fn keep(&mut self, turn: Turn, now: Now) {
        self.notes.push(Note::new(now.local, turn.clone()));
        self.session.push(now.instant, turn);
    }
}

/// What must be heard even if the model says nothing: the fixed sentences for the event's
/// reminders or coming events.
fn fixed(event: &Event, now: Now) -> Option<Plan> {
    match event {
        Event::ReminderDue(due) => Some(fixed_reminders(due)),
        Event::Upcoming { events, .. } => Some(fixed_upcoming(events, now.local)),
        _ => None,
    }
}

/// The due reminders as fixed sentences in the system voice, for when Junior can't say them.
fn fixed_reminders(due: &[Reminder]) -> Plan {
    Plan {
        body: due.iter().map(|r| BodyCommand::Notice(reminders::fixed_sentence(r))).collect(),
        ..Plan::default()
    }
}

/// The coming events as fixed sentences in the system voice: "Dentista en 1 hora."
fn fixed_upcoming(events: &[CalendarEvent], now: DateTime<Local>) -> Plan {
    events.iter().map(|e| BodyCommand::Notice(calendar::upcoming_sentence(e, now))).collect::<Vec<_>>().into()
}
