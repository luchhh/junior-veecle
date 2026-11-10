/// Initiative actor: lets Junior start something on its own.
///
/// Every command sequence counts as activity (Junior spoke, moved or showed an emotion).
/// After a random 20–30 minutes without any, it writes an [Initiative], unless Junior is
/// asleep or quiet, or busy right now (someone is talking, or a request is in flight). The audio actor then asks the model what to do, and decides whether to
/// (it stops after a few initiatives nobody answered).
///
/// `INITIATIVE_MINUTES` (e.g. `1-2`) overrides the range, for trying it out on the robot.
use std::ops::RangeInclusive;
use std::time::{Duration, Instant};

use veecle_os::runtime::{Reader, Writer};

use crate::actors::command_executor::Quiet;
use crate::types::{CommandSequence, Initiative, RobotCommand, Sleeping, Thinking, VoiceActivity};

/// How long Junior waits without activity before taking the initiative, in minutes.
pub const IDLE_MINUTES: RangeInclusive<u64> = 20..=30;
/// When Junior is busy at the deadline, it tries again after this.
const BUSY_RETRY: Duration = Duration::from_secs(60);

/// When Junior last did something, and when it may take the initiative next.
#[derive(Debug)]
pub struct IdleTimer {
    last_activity: Instant,
    deadline: Instant,
}

impl IdleTimer {
    pub fn new(now: Instant, delay: Duration) -> Self {
        Self { last_activity: now, deadline: now + delay }
    }

    /// Junior did something: start waiting again from `now`.
    pub fn activity(&mut self, now: Instant, delay: Duration) {
        *self = Self::new(now, delay);
    }

    /// The deadline passed (whether or not Junior took the initiative): wait `delay` more,
    /// without counting it as activity.
    pub fn retry(&mut self, now: Instant, delay: Duration) {
        self.deadline = now + delay;
    }

    pub fn deadline(&self) -> Instant {
        self.deadline
    }

    pub fn idle_minutes(&self, now: Instant) -> u64 {
        now.duration_since(self.last_activity).as_secs() / 60
    }
}

/// A random delay within `minutes`, to the second, so Junior doesn't feel like a clock.
pub fn random_delay(minutes: &RangeInclusive<u64>) -> Duration {
    use std::hash::{BuildHasher, Hasher};
    let random = std::collections::hash_map::RandomState::new().build_hasher().finish();
    let (min, max) = (minutes.start() * 60, minutes.end().max(minutes.start()) * 60);
    Duration::from_secs(min + random % (max - min + 1))
}

/// Parses a range like `20-30` (minutes, at least 1).
pub fn parse_minutes(text: &str) -> Option<RangeInclusive<u64>> {
    let (min, max) = text.split_once('-')?;
    let (min, max) = (min.trim().parse().ok()?, max.trim().parse().ok()?);
    (1 <= min && min <= max).then_some(min..=max)
}

#[veecle_os::runtime::actor]
pub async fn initiative_actor(
    mut commands_in: Reader<'_, CommandSequence>,
    sleeping_in: Reader<'_, Sleeping>,
    thinking_in: Reader<'_, Thinking>,
    voice_in: Reader<'_, VoiceActivity>,
    mut initiative_out: Writer<'_, Initiative>,
) -> std::convert::Infallible {
    let minutes = match std::env::var("INITIATIVE_MINUTES") {
        Ok(text) => parse_minutes(&text).unwrap_or_else(|| {
            eprintln!("[Initiative] invalid INITIATIVE_MINUTES {text:?}, using {IDLE_MINUTES:?}");
            IDLE_MINUTES
        }),
        Err(_) => IDLE_MINUTES,
    };
    println!("[Initiative] after {minutes:?} minutes without activity");

    let mut timer = IdleTimer::new(Instant::now(), random_delay(&minutes));
    let mut quiet = Quiet::default();
    let mut seq = 0;

    loop {
        tokio::select! {
            sequence = commands_in.wait_for_update() => {
                let now = Instant::now();
                let commands = sequence.read_cloned().map(|s| s.commands).unwrap_or_default();
                for command in &commands {
                    if let RobotCommand::BeQuiet { minutes } = command {
                        quiet.start(*minutes, now);
                    }
                }
                timer.activity(now, random_delay(&minutes));
            }
            _ = tokio::time::sleep_until(timer.deadline().into()) => {
                let now = Instant::now();
                let asleep = sleeping_in.read(|s: Option<&Sleeping>| s.is_some_and(|s| s.active));
                let busy = thinking_in.read(|t: Option<&Thinking>| t.is_some_and(|t| t.active))
                    || voice_in.read(|v: Option<&VoiceActivity>| v.is_some_and(|v| v.active));
                if busy {
                    timer.retry(now, BUSY_RETRY);
                    continue;
                }
                if asleep || quiet.is_quiet(now) {
                    println!("[Initiative] idle, but Junior is asleep or quiet");
                } else {
                    seq += 1;
                    let idle_minutes = timer.idle_minutes(now);
                    println!("[Initiative] idle for {idle_minutes} min, taking the initiative");
                    initiative_out.write(Initiative { idle_minutes, seq }).await;
                }
                timer.retry(now, random_delay(&minutes));
            }
        }
    }
}
