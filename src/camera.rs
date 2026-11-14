/// Camera permission: Junior may only look while you allowed it, for a limited time.
///
/// The model asks for `allow_camera` and `look`, but Rust decides:
/// - `allow_camera` counts only in a turn where someone spoke, so Junior can't allow itself
///   (in an initiative or a look).
/// - `look` works only while the camera is allowed.
/// - Every change is announced with a fixed [RobotCommand::Notice], not with the model's
///   words, so you always hear when the camera turns on or off.
use std::time::{Duration, Instant};

use crate::types::RobotCommand;

/// Longest `allow_camera` accepted; longer requests are cut to this.
pub const MAX_CAMERA: Duration = Duration::from_secs(60 * 60);

pub const CAMERA_OFF: &str = "Cámara apagada.";
pub const NO_PERMISSION: &str = "Primero dame permiso para mirar.";

/// Until when the camera is allowed.
#[derive(Debug, Default)]
pub struct CameraPermission {
    until: Option<Instant>,
}

impl CameraPermission {
    /// Allows the camera from `now` (or with 0, turns it off) and returns the length after capping.
    pub fn allow(&mut self, minutes: f64, now: Instant) -> Duration {
        // Also maps NaN and negative values to 0 and infinity to the cap.
        let duration = if minutes > 0.0 {
            Duration::from_secs_f64(minutes.min(60.0) * 60.0).min(MAX_CAMERA)
        } else {
            Duration::ZERO
        };
        self.until = (!duration.is_zero()).then(|| now + duration);
        duration
    }

    pub fn is_allowed(&self, now: Instant) -> bool {
        self.until.is_some_and(|until| now < until)
    }

    /// When the camera turns off by itself, if it is on.
    pub fn until(&self) -> Option<Instant> {
        self.until
    }

    pub fn stop(&mut self) {
        self.until = None;
    }
}

pub fn camera_on(duration: Duration) -> String {
    let minutes = duration.as_secs().div_ceil(60);
    format!("Cámara encendida, {minutes} {}.", if minutes == 1 { "minuto" } else { "minutos" })
}

/// Applies the camera rules to a turn's commands. `from_user` is true only for a turn where
/// someone spoke. Returns the commands to run, with `look` and `allow_camera` replaced by
/// notices or removed, and whether Junior may look now.
pub fn gate(
    commands: Vec<RobotCommand>,
    from_user: bool,
    permission: &mut CameraPermission,
    now: Instant,
) -> (Vec<RobotCommand>, bool) {
    let mut out = Vec::with_capacity(commands.len());
    let mut look = false;
    for command in commands {
        match command {
            RobotCommand::AllowCamera { minutes } if from_user => {
                let was_allowed = permission.is_allowed(now);
                let duration = permission.allow(minutes, now);
                if !duration.is_zero() {
                    println!("[Camera] allowed for {}s", duration.as_secs());
                    out.push(RobotCommand::Notice { body: camera_on(duration) });
                } else if was_allowed {
                    println!("[Camera] turned off");
                    out.push(RobotCommand::Notice { body: CAMERA_OFF.into() });
                }
            }
            RobotCommand::AllowCamera { .. } => {
                println!("[Camera] allow_camera ignored: nobody asked for it");
            }
            RobotCommand::Look if permission.is_allowed(now) => look = true,
            RobotCommand::Look if from_user => {
                println!("[Camera] look refused: camera not allowed");
                out.push(RobotCommand::Notice { body: NO_PERMISSION.into() });
            }
            RobotCommand::Look => println!("[Camera] look ignored: camera not allowed"),
            RobotCommand::Sleep if permission.is_allowed(now) => {
                permission.stop();
                println!("[Camera] turned off: going to sleep");
                out.push(RobotCommand::Notice { body: CAMERA_OFF.into() });
                out.push(RobotCommand::Sleep);
            }
            other => out.push(other),
        }
    }
    // Going to sleep (later in the same turn) also cancels the look.
    look &= permission.is_allowed(now);
    (out, look)
}
