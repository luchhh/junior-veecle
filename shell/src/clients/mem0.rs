use junior_core::memory::DiaryLine;

use super::{ClientError, MemoryClient};

/// mem0 HTTP client — talks to the self-hosted mem0 sidecar on the Pi.
pub struct Mem0Client {
    client: reqwest::Client,
    base_url: String,
    /// The diary's user id in mem0.
    diary_id: String,
}

impl Mem0Client {
    pub fn from_env() -> Self {
        Self {
            client: reqwest::Client::new(),
            base_url: std::env::var("MEM0_URL")
                .unwrap_or_else(|_| "http://localhost:8000".to_string()),
            diary_id: std::env::var("MEM0_DIARY_ID").unwrap_or_else(|_| "junior-diary".to_string()),
        }
    }
}

impl MemoryClient for Mem0Client {
    async fn add_diary(&self, lines: &[DiaryLine]) -> Result<(), ClientError> {
        if lines.is_empty() {
            return Ok(());
        }
        // With infer false, mem0 keeps each user message as one memory, as it is.
        let messages: Vec<serde_json::Value> =
            lines.iter().map(|l| serde_json::json!({ "role": "user", "content": l.to_string() })).collect();
        self.client
            .post(format!("{}/v1/memories/", self.base_url))
            .json(&serde_json::json!({
                "messages": messages,
                "user_id": self.diary_id,
                "infer": false,
                "metadata": { "kind": "diary" },
            }))
            .send()
            .await?
            .error_for_status()?;
        Ok(())
    }
}
