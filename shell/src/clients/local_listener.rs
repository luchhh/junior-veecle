use std::io::Write as _;
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::PathBuf;

use super::{ClientError, LocalListener, encode_wav};

/// HTTP client for the local sidecar (`scripts/wake-server.py`, faster-whisper and its Silero VAD).
///
/// The audio that woke Junior up is kept in JUNIOR_WAKES (default `~/.junior/wakes/`): the
/// WAV, plus one line in `wakes.log` with the file and the transcript. Only a wake-up is kept,
/// never what was heard while asleep otherwise. The folder is readable only by the robot's
/// user, and it never leaves the robot.
pub struct LocalListenerClient {
    client: reqwest::Client,
    base_url: String,
    wakes_dir: PathBuf,
}

impl LocalListenerClient {
    pub fn from_env() -> Self {
        Self {
            client: reqwest::Client::new(),
            base_url: std::env::var("LOCAL_LISTENER_URL")
                .unwrap_or_else(|_| "http://localhost:8001".to_string()),
            wakes_dir: std::env::var("JUNIOR_WAKES")
                .unwrap_or_else(|_| format!("{}/.junior/wakes", std::env::var("HOME").unwrap_or_default()))
                .into(),
        }
    }

    async fn post_wav(&self, path: &str, samples: &[f32], sample_rate: u32) -> Result<serde_json::Value, ClientError> {
        Ok(self
            .client
            .post(format!("{}{path}", self.base_url))
            .header(reqwest::header::CONTENT_TYPE, "audio/wav")
            .body(encode_wav(samples, sample_rate))
            .send()
            .await?
            .error_for_status()?
            .json::<serde_json::Value>()
            .await?)
    }
}

impl LocalListener for LocalListenerClient {
    async fn transcribe_locally(&self, samples: &[f32], sample_rate: u32) -> Result<String, ClientError> {
        let json = self.post_wav("/transcribe", samples, sample_rate).await?;
        Ok(json["text"].as_str().unwrap_or("").trim().to_string())
    }

    async fn speech_ms(&self, samples: &[f32], sample_rate: u32) -> Result<u64, ClientError> {
        let json = self.post_wav("/speech", samples, sample_rate).await?;
        Ok(json["speech_ms"].as_u64().unwrap_or(0))
    }

    async fn record_wake(&self, samples: &[f32], sample_rate: u32, text: &str) -> Result<(), ClientError> {
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&self.wakes_dir)?;

        let name = format!("{}.wav", chrono::Local::now().format("%Y-%m-%d_%H-%M-%S"));
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(self.wakes_dir.join(&name))?
            .write_all(&encode_wav(samples, sample_rate))?;

        let text = text.replace(['\t', '\n'], " ");
        writeln!(
            std::fs::OpenOptions::new()
                .append(true)
                .create(true)
                .mode(0o600)
                .open(self.wakes_dir.join("wakes.log"))?,
            "{name}\t{text}"
        )?;
        println!("[Junior] wake-up audio kept as {name}");
        Ok(())
    }
}
