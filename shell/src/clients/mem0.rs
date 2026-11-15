use chrono::{DateTime, Local, NaiveDateTime};

use super::{ClientError, MemoryClient};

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
    async fn all(&self) -> Result<Vec<(DateTime<Local>, String)>, ClientError> {
        let resp = self
            .client
            .get(format!("{}/v1/memories/", self.base_url))
            .query(&[("user_id", &self.user_id)])
            .send()
            .await?
            .error_for_status()?
            .json::<serde_json::Value>()
            .await?;

        let mut memories: Vec<(DateTime<Local>, String)> = resp["results"]
            .as_array()
            .map(|a| a.as_slice())
            .unwrap_or_default()
            .iter()
            .filter_map(|r| Some((created_at(r["created_at"].as_str()?)?, r["memory"].as_str()?.to_owned())))
            .collect();
        memories.sort_by_key(|(at, _)| *at);
        Ok(memories)
    }
}

/// mem0's `created_at`: ISO 8601, with or without the offset.
fn created_at(text: &str) -> Option<DateTime<Local>> {
    if let Ok(at) = DateTime::parse_from_rfc3339(text) {
        return Some(at.with_timezone(&Local));
    }
    let naive = NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%M:%S%.f").ok()?;
    Some(naive.and_utc().with_timezone(&Local))
}
