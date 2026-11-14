/// Camera permission: Junior may only look while you allowed it, for a limited time.
///
/// The model asks for `allow_camera` and `look`, but the rules in [crate::junior] decide:
/// - `allow_camera` counts only in a turn where someone spoke, so Junior can't allow itself
///   (in an initiative or a look).
/// - `look` works only while the camera is allowed.
/// - Every change is announced with a fixed [BodyCommand::Notice], not with the model's
///   words, so you always hear when the camera turns on or off.
///
/// [BodyCommand::Notice]: crate::plan::BodyCommand::Notice
use std::time::{Duration, Instant};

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
