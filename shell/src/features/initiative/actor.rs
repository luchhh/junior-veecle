/// Initiative actor: lets Junior start something on its own.
///
/// Every command sequence counts as activity (Junior spoke, moved or showed an emotion).
/// After a random 20–30 minutes without any, it writes an [Initiative], unless Junior may not
/// take the initiative ([Availability], from the junior actor), or is busy right now (someone
/// is talking, or a request is in flight). The junior actor then decides what happens (it
/// stops after a few initiatives nobody answered).
///
/// `INITIATIVE_MINUTES` (e.g. `1-2`) overrides the range, for trying it out on the robot.
use std::ops::RangeInclusive;
use std::time::{Duration, Instant};

use veecle_os::runtime::{Reader, Writer};

use crate::features::body::BodyCommands;
use crate::features::hearing::VoiceActivity;
use super::Initiative;
use crate::features::junior::{Availability, Thinking};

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
    let (min, max) = (minutes.start() * 60, minutes.end().max(minutes.start()) * 60);
    Duration::from_secs(min + random() % (max - min + 1))
}

/// A random number, good enough for timing and for drawing the kind of initiative.
fn random() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    std::collections::hash_map::RandomState::new().build_hasher().finish()
}

/// Parses a range like `20-30` (minutes, at least 1).
pub fn parse_minutes(text: &str) -> Option<RangeInclusive<u64>> {
    let (min, max) = text.split_once('-')?;
    let (min, max) = (min.trim().parse().ok()?, max.trim().parse().ok()?);
    (1 <= min && min <= max).then_some(min..=max)
}

#[veecle_os::runtime::actor]
pub async fn initiative_actor(
    mut commands_in: Reader<'_, BodyCommands>,
    availability_in: Reader<'_, Availability>,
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
    let mut seq = 0;

    loop {
        tokio::select! {
            _ = commands_in.wait_for_update() => {
                timer.activity(Instant::now(), random_delay(&minutes));
            }
            _ = tokio::time::sleep_until(timer.deadline().into()) => {
                let now = Instant::now();
                let busy = thinking_in.read(|t: Option<&Thinking>| t.is_some_and(|t| t.active))
                    || voice_in.read(|v: Option<&VoiceActivity>| v.is_some_and(|v| v.active));
                if busy {
                    timer.retry(now, BUSY_RETRY);
                    continue;
                }
                let available = availability_in
                    .read(|a: Option<&Availability>| a.copied().unwrap_or_default().0.may_take_initiative(now));
                if !available {
                    println!("[Initiative] idle, but Junior can't talk freely");
                } else {
                    seq += 1;
                    let idle_minutes = timer.idle_minutes(now);
                    println!("[Initiative] idle for {idle_minutes} min, taking the initiative");
                    initiative_out.write(Initiative { idle_minutes, roll: random(), seq }).await;
                }
                timer.retry(now, random_delay(&minutes));
            }
        }
    }
}
