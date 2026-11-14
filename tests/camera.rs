use std::time::{Duration, Instant};

use junior_veecle::camera::{CAMERA_OFF, CameraPermission, MAX_CAMERA, NO_PERMISSION, gate};
use junior_veecle::types::RobotCommand;

const MINUTE: Duration = Duration::from_secs(60);

fn notices(commands: &[RobotCommand]) -> Vec<&str> {
    commands
        .iter()
        .filter_map(|c| match c {
            RobotCommand::Notice { body } => Some(body.as_str()),
            _ => None,
        })
        .collect()
}

#[test]
fn the_camera_is_allowed_for_the_requested_minutes_at_most_an_hour() {
    let now = Instant::now();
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
fn only_someone_talking_can_allow_the_camera() {
    let now = Instant::now();
    let mut permission = CameraPermission::default();

    // From an initiative or a look: ignored, silently.
    let (commands, look) =
        gate(vec![RobotCommand::AllowCamera { minutes: 10.0 }, RobotCommand::Look], false, &mut permission, now);
    assert!(commands.is_empty(), "{commands:?}");
    assert!(!look);
    assert!(!permission.is_allowed(now));

    // From someone talking: allowed and announced.
    let (commands, look) =
        gate(vec![RobotCommand::AllowCamera { minutes: 10.0 }], true, &mut permission, now);
    assert_eq!(notices(&commands), ["Cámara encendida, 10 minutos."]);
    assert!(!look);
    assert!(permission.is_allowed(now));
}

#[test]
fn look_works_only_while_allowed() {
    let now = Instant::now();
    let mut permission = CameraPermission::default();

    let (commands, look) = gate(vec![RobotCommand::Look], true, &mut permission, now);
    assert_eq!(notices(&commands), [NO_PERMISSION]);
    assert!(!look);

    permission.allow(10.0, now);
    let (commands, look) = gate(vec![RobotCommand::Look], false, &mut permission, now + MINUTE);
    assert!(commands.is_empty(), "{commands:?}");
    assert!(look);

    let (_, look) = gate(vec![RobotCommand::Look], false, &mut permission, now + 10 * MINUTE);
    assert!(!look);
}

#[test]
fn turning_off_or_sleeping_is_announced_and_cancels_the_look() {
    let now = Instant::now();
    let mut permission = CameraPermission::default();

    permission.allow(10.0, now);
    let (commands, _) = gate(vec![RobotCommand::AllowCamera { minutes: 0.0 }], true, &mut permission, now);
    assert_eq!(notices(&commands), [CAMERA_OFF]);
    assert!(!permission.is_allowed(now));

    // Turning off a camera that is already off says nothing.
    let (commands, _) = gate(vec![RobotCommand::AllowCamera { minutes: 0.0 }], true, &mut permission, now);
    assert!(commands.is_empty(), "{commands:?}");

    permission.allow(10.0, now);
    let (commands, look) = gate(vec![RobotCommand::Look, RobotCommand::Sleep], true, &mut permission, now);
    assert!(matches!(commands.as_slice(), [RobotCommand::Notice { body }, RobotCommand::Sleep] if body == CAMERA_OFF));
    assert!(!look);
    assert!(!permission.is_allowed(now));
}
