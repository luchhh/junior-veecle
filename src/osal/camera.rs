/// Camera abstraction — a USB webcam (UVC) read with `v4l2-ctl`.
///
/// CAMERA_DEVICE selects the device (default /dev/video0). Every photo is kept for audit
/// in JUNIOR_LOOKS (default `~/.junior/looks/`): the JPEG, plus one line in `looks.log`
/// with the time (UTC), the file and what Junior said about it. The folder is readable
/// only by the robot's user, and it never leaves the robot.
use std::io::Write as _;
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::PathBuf;

use crate::llm_client::{Camera, ClientError};

/// Frames dropped before the photo, so the camera can set its exposure first.
const WARM_UP_FRAMES: u32 = 10;

pub struct V4l2Camera {
    device: String,
    looks_dir: PathBuf,
}

impl V4l2Camera {
    pub fn from_env() -> Self {
        let home = std::env::var("HOME").unwrap_or_default();
        Self {
            device: std::env::var("CAMERA_DEVICE").unwrap_or_else(|_| "/dev/video0".into()),
            looks_dir: std::env::var("JUNIOR_LOOKS")
                .unwrap_or_else(|_| format!("{home}/.junior/looks"))
                .into(),
        }
    }
}

impl Camera for V4l2Camera {
    async fn capture(&self) -> Result<Vec<u8>, ClientError> {
        let path = "/tmp/junior_look.jpg";
        let status = tokio::process::Command::new("v4l2-ctl")
            .args(["-d", &self.device])
            .args(["--set-fmt-video=width=1280,height=720,pixelformat=MJPG", "--stream-mmap"])
            .arg(format!("--stream-skip={WARM_UP_FRAMES}"))
            .args(["--stream-count=1", &format!("--stream-to={path}")])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .await?;
        if !status.success() {
            return Err(format!("v4l2-ctl failed ({status})").into());
        }
        let jpeg = tokio::fs::read(path).await?;
        tokio::fs::remove_file(path).await?;
        Ok(jpeg)
    }

    async fn record(&self, jpeg: &[u8], said: Option<&str>) -> Result<(), ClientError> {
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&self.looks_dir)?;

        let name = format!("{}.jpg", utc_timestamp());
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(self.looks_dir.join(&name))?
            .write_all(jpeg)?;

        let said = said.unwrap_or("").replace(['\t', '\n'], " ");
        writeln!(
            std::fs::OpenOptions::new()
                .append(true)
                .create(true)
                .mode(0o600)
                .open(self.looks_dir.join("looks.log"))?,
            "{name}\t{said}"
        )?;
        println!("[Camera] photo kept as {name}");
        Ok(())
    }
}

/// The time now in UTC as `YYYY-MM-DD_HH-MM-SS`, for file names.
fn utc_timestamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let (days, rest) = (secs / 86_400, secs % 86_400);
    // Days since 1970-01-01 to a civil date (Howard Hinnant's algorithm).
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}_{:02}-{:02}-{:02}",
        rest / 3_600,
        rest % 3_600 / 60,
        rest % 60
    )
}
