use junior_core::Turn;

use super::{ClientError, MemoryClient, turn_messages};

/// mem0 HTTP client — talks to the self-hosted mem0 sidecar on the Pi.
pub struct Mem0Client {
    client: reqwest::Client,
    base_url: String,
    user_id: String,
}

impl Mem0Client {
    pub fn from_env() -> Self {
        Self {
            client: reqwest::Client::new(),
            base_url: std::env::var("MEM0_URL")
                .unwrap_or_else(|_| "http://localhost:8000".to_string()),
            user_id: std::env::var("MEM0_USER_ID").unwrap_or_else(|_| "junior".to_string()),
        }
    }
}

impl MemoryClient for Mem0Client {
    async fn recent(&self, limit: usize) -> Result<Vec<String>, ClientError> {
        let resp = self
            .client
            .get(format!("{}/v1/memories/", self.base_url))
            .query(&[("user_id", &self.user_id)])
            .send()
            .await?
            .json::<serde_json::Value>()
            .await?;

        // created_at is ISO 8601, so sorting the strings sorts by time.
        let mut results: Vec<&serde_json::Value> =
            resp["results"].as_array().map(|a| a.iter().collect()).unwrap_or_default();
        results.sort_by_key(|r| r["created_at"].as_str().unwrap_or("").to_owned());

        let memories: Vec<String> = results
            .iter()
            .filter_map(|r| r["memory"].as_str().map(str::to_owned))
            .collect();
        let skip = memories.len().saturating_sub(limit);

        Ok(memories.into_iter().skip(skip).collect())
    }

    async fn add(&self, turn: &Turn) -> Result<(), ClientError> {
        self.client
            .post(format!("{}/v1/memories/", self.base_url))
            .json(&serde_json::json!({
                "messages": turn_messages(turn),
                "user_id": self.user_id,
            }))
            .send()
            .await?
            .error_for_status()?;
        Ok(())
    }
}
