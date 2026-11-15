mod common;

use std::time::Duration;

use common::{MINUTE, after, notices, reply, say, spoke, t0, turn, with_camera};
use junior_core::camera::{CAMERA_OFF, CameraPermission, MAX_CAMERA, NO_PERMISSION};
use junior_core::{BodyCommand, Event, Intent, Junior, Step, Then};

#[test]
fn the_camera_is_allowed_for_the_requested_minutes_at_most_an_hour() {
    let now = t0().instant;
    let mut permission = CameraPermission::default();
    assert!(!permission.is_allowed(now));

    assert_eq!(permission.allow(10.0, now), 10 * MINUTE);
    assert!(permission.is_allowed(now + 9 * MINUTE));
    assert!(!permission.is_allowed(now + 10 * MINUTE));

    for minutes in [61.0, f64::INFINITY] {
        assert_eq!(permission.allow(minutes, now), MAX_CAMERA);
    }
    for minutes in [0.0, -1.0, f64::NAN] {
        permission.allow(10.0, now);
        assert_eq!(permission.allow(minutes, now), Duration::ZERO);
        assert!(!permission.is_allowed(now));
    }
}

#[test]
fn an_initiative_cannot_allow_the_camera() {
    let mut junior = Junior::default();
    let plan = turn(&mut junior, Event::NobodyTalked { minutes: 25, roll: 0 }, reply([Intent::AllowCamera { minutes: 10.0 }, say("hola")]), t0());
    assert_eq!(plan.body, [BodyCommand::Say("hola".into())]);
    assert_eq!(junior.camera_until(), None);
}

#[test]
fn only_someone_talking_can_allow_the_camera() {
    let mut junior = Junior::default();

    // From an initiative or a look: ignored, silently.
    for event in [Event::NobodyTalked { minutes: 25, roll: 0 }, Event::PhotoTaken] {
        let asked = reply([Intent::AllowCamera { minutes: 10.0 }, Intent::Look, say("hola")]);
        let plan = turn(&mut junior, event, asked, t0());
        assert_eq!(plan.body, [BodyCommand::Say("hola".into())]);
        assert_eq!(plan.then, Then::Nothing);
        assert_eq!(junior.camera_until(), None);
    }

    // From someone talking: allowed and announced.
    let plan = turn(&mut junior, spoke(), reply([Intent::AllowCamera { minutes: 10.0 }]), t0());
    assert_eq!(notices(&plan.body), ["Cámara encendida, 10 minutos."]);
    assert_eq!(plan.then, Then::Nothing);
    assert_eq!(junior.camera_until(), Some(after(t0(), 10).instant));
}

#[test]
fn look_works_only_while_allowed() {
    let now = t0();
    let mut junior = Junior::default();
    let plan = turn(&mut junior, spoke(), reply([Intent::Look]), now);
    assert_eq!(notices(&plan.body), [NO_PERMISSION]);
    assert_eq!(plan.then, Then::Nothing);

    let mut junior = with_camera(now);
    let plan = turn(&mut junior, Event::NobodyTalked { minutes: 25, roll: 0 }, reply([Intent::Look]), after(now, 1));
    assert!(plan.body.is_empty(), "{:?}", plan.body);
    assert_eq!(plan.then, Then::Look);

    // A look can't start another look, and a reminder doesn't look.
    for event in [Event::PhotoTaken, Event::ReminderDue(vec![])] {
        let plan = turn(&mut junior, event, reply([say("mira"), Intent::Look]), after(now, 1));
        assert_eq!(plan.then, Then::Nothing);
    }

    let plan = turn(&mut junior, spoke(), reply([Intent::Look]), after(now, 10));
    assert_eq!(plan.then, Then::Nothing);
}

#[test]
fn turning_off_or_sleeping_is_announced_and_cancels_the_look() {
    let now = t0();
    let mut junior = with_camera(now);
    let plan = turn(&mut junior, spoke(), reply([Intent::AllowCamera { minutes: 0.0 }]), now);
    assert_eq!(notices(&plan.body), [CAMERA_OFF]);
    assert_eq!(junior.camera_until(), None);

    // Turning off a camera that is already off says nothing.
    let plan = turn(&mut junior, spoke(), reply([Intent::AllowCamera { minutes: 0.0 }]), now);
    assert!(plan.body.is_empty(), "{:?}", plan.body);

    let mut junior = with_camera(now);
    let plan = turn(&mut junior, spoke(), reply([say("buenas noches"), Intent::Look, Intent::Sleep]), now);
    assert_eq!(plan.body, [BodyCommand::Say("buenas noches".into()), BodyCommand::Notice(CAMERA_OFF.into())]);
    assert_eq!(plan.then, Then::Sleep);
    assert_eq!(junior.camera_until(), None);
}

#[test]
fn the_end_of_the_camera_window_is_announced() {
    let mut junior = with_camera(t0());
    let step = junior.start_turn(Event::CameraTimedOut, after(t0(), 10));
    assert_eq!(step, Step::Say(vec![BodyCommand::Notice(CAMERA_OFF.into())].into()));
    assert_eq!(junior.camera_until(), None);
}
