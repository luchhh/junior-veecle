use super::{ClientError, LocalListener, encode_wav};

/// HTTP client for the local sidecar (`scripts/wake-server.py`, faster-whisper and its Silero VAD).
pub struct LocalListenerClient {
    client: reqwest::Client,
    base_url: String,
}

impl LocalListenerClient {
    pub fn from_env() -> Self {
        Self {
            client: reqwest::Client::new(),
            base_url: std::env::var("LOCAL_LISTENER_URL")
                .unwrap_or_else(|_| "http://localhost:8001".to_string()),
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
}
