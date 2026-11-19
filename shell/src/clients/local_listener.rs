use std::io::Write as _;
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::PathBuf;

use junior_core::wake::Heard;

use super::{ClientError, LocalListener, encode_wav};

/// HTTP client for the local sidecar (`scripts/wake-server.py`, faster-whisper and its Silero VAD).
///
/// Audio where the wake-up phrase was heard is kept in JUNIOR_WAKES (default
/// `~/.junior/wakes/`): the WAV, plus one line in `wakes.log` with the file, whether it woke
/// Junior up ("woke" or "unsure"), the model's logprob and the transcript. Nothing else heard
/// while asleep is kept. The folder is readable only by the robot's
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
    async fn transcribe_locally(&self, samples: &[f32], sample_rate: u32) -> Result<Heard, ClientError> {
        let json = self.post_wav("/transcribe", samples, sample_rate).await?;
        Ok(Heard {
            text: json["text"].as_str().unwrap_or("").trim().to_string(),
            // An older server without it: taken as sure, as before.
            logprob: json["logprob"].as_f64().unwrap_or(0.0),
        })
    }

    async fn speech_ms(&self, samples: &[f32], sample_rate: u32) -> Result<u64, ClientError> {
        let json = self.post_wav("/speech", samples, sample_rate).await?;
        Ok(json["speech_ms"].as_u64().unwrap_or(0))
    }

    async fn record_wake(
        &self,
        samples: &[f32],
        sample_rate: u32,
        heard: &Heard,
        woke_up: bool,
    ) -> Result<(), ClientError> {
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&self.wakes_dir)?;

        let name = format!("{}.wav", chrono::Local::now().format("%Y-%m-%d_%H-%M-%S"));
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(self.wakes_dir.join(&name))?
            .write_all(&encode_wav(samples, sample_rate))?;

        let text = heard.text.replace(['\t', '\n'], " ");
        let woke_up = if woke_up { "woke" } else { "unsure" };
        writeln!(
            std::fs::OpenOptions::new()
                .append(true)
                .create(true)
                .mode(0o600)
                .open(self.wakes_dir.join("wakes.log"))?,
            "{name}\t{woke_up}\t{:.2}\t{text}",
            heard.logprob
        )?;
        println!("[Junior] wake-up phrase audio kept as {name}");
        Ok(())
    }
}
