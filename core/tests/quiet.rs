mod common;

use std::time::{Duration, Instant};

use common::{after, reply, say, spoke, t0, turn};
use junior_core::quiet::{MAX_QUIET, Quiet};
use junior_core::{BodyCommand, Event, Intent, Junior, Speech};

const MINUTE: Duration = Duration::from_secs(60);

#[test]
fn quiet_lasts_the_requested_minutes() {
    let now = Instant::now();
    let mut quiet = Quiet::default();
    assert!(!quiet.is_quiet(now));

    assert_eq!(quiet.start(5.0, now), 5 * MINUTE);
    assert!(quiet.is_quiet(now + 4 * MINUTE));
    assert!(!quiet.is_quiet(now + 5 * MINUTE));
}

#[test]
fn quiet_is_capped_at_an_hour() {
    let now = Instant::now();
    let mut quiet = Quiet::default();

    for minutes in [61.0, 1_000_000.0, f64::INFINITY] {
        assert_eq!(quiet.start(minutes, now), MAX_QUIET);
    }
    assert!(quiet.is_quiet(now + MAX_QUIET - MINUTE));
    assert!(!quiet.is_quiet(now + MAX_QUIET));
}

#[test]
fn zero_or_invalid_minutes_end_the_quiet() {
    let now = Instant::now();
    let mut quiet = Quiet::default();

    for minutes in [0.0, -3.0, f64::NAN] {
        quiet.start(10.0, now);
        assert_eq!(quiet.start(minutes, now), Duration::ZERO);
        assert!(!quiet.is_quiet(now));
    }
}

#[test]
fn be_quiet_mutes_junior_but_not_the_system_voice() {
    let mut junior = Junior::default();
    // The answer to "cállate" is still said: the quiet starts after it.
    let plan = turn(&mut junior, spoke(), reply([Intent::BeQuiet { minutes: 10.0 }, say("vale")]), t0());
    assert_eq!(plan.body, [BodyCommand::Say("vale".into())]);
    assert_eq!(junior.availability().speech(t0().instant), Speech::SystemVoice);

    // Another turn while quiet: only the system voice is heard.
    let asked = reply([say("hola"), Intent::Look]);
    let plan = turn(&mut junior, Event::UserSpoke { speech_ms: None }, asked, after(t0(), 5));
    assert_eq!(plan.body, [BodyCommand::Notice(junior_core::camera::NO_PERMISSION.into())]);

    // The quiet ends by itself.
    assert_eq!(junior.availability().speech(after(t0(), 10).instant), Speech::Free);
}

#[test]
fn ending_the_quiet_lets_the_same_turn_talk() {
    let mut junior = Junior::default();
    turn(&mut junior, spoke(), reply([Intent::BeQuiet { minutes: 10.0 }]), t0());

    // The model writes `be_quiet` anywhere in the turn; it still counts first.
    let plan = turn(&mut junior, spoke(), reply([say("¡Gracias!"), Intent::BeQuiet { minutes: 0.0 }]), t0());
    assert_eq!(plan.body, [BodyCommand::Say("¡Gracias!".into())]);
}
