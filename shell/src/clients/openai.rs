use junior_core::{Reply, Turn};

use super::{AudioPrompt, AudioToText, ClientError, TextPrompt, encode_wav, turn_messages};

const SYSTEM_PROMPT: &str =
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../prompts/system.md"));

/// The public prompt plus, if it exists, a file with Junior's character and the people it
/// lives with (see `prompts/README.md`). The file stays on the robot and never goes into this
/// (public) repo. Its path is `JUNIOR_ABOUT`, by default `~/.junior/about.md`.
pub fn system_prompt() -> String {
    let path = std::env::var("JUNIOR_ABOUT")
        .unwrap_or_else(|_| format!("{}/.junior/about.md", std::env::var("HOME").unwrap_or_default()));
    match std::fs::read_to_string(&path) {
        Ok(about) => {
            println!("[OpenAI] private prompt loaded from {path} ({} chars)", about.len());
            format!("{}\n\n{}", SYSTEM_PROMPT.trim_end(), about.trim())
        }
        Err(e) => {
            println!("[OpenAI] no private prompt at {path}: {e}");
            SYSTEM_PROMPT.to_string()
        }
    }
}

/// The only tool, and the model is forced to call it: with free tool calls gpt-audio often
/// stopped after the first one (e.g. an emotion without the speech). Strict mode makes every
/// field present and valid; empty values mean "nothing this turn".
const RESPOND_TOOL: &str = r#"{
  "type": "function",
  "function": {
    "name": "respond",
    "description": "Your whole response for this turn: what to say, the emotion to show, and the actions to take.",
    "parameters": {
      "type": "object",
      "properties": {
        "say": { "type": "string", "description": "What to say out loud, or empty to stay silent." },
        "emotion": {
          "type": "string",
          "enum": ["none", "happy", "sad", "surprised", "angry", "love"],
          "description": "Emotion to show on your LED face for a few seconds, or none."
        },
        "actions": {
          "type": "array",
          "description": "Actions to take in order, or empty.",
          "items": {
            "type": "object",
            "properties": {
              "type": {
                "type": "string",
                "enum": ["forward", "backward", "left", "right", "happy_dance", "happy_birthday_giorgio", "be_quiet", "sleep", "cancel_reminder", "look", "allow_camera"]
              },
              "value": {
                "type": "number",
                "description": "Seconds for forward/backward, degrees for left/right, minutes for be_quiet and allow_camera (0 to 60), the reminder number for cancel_reminder, 0 for the others."
              }
            },
            "required": ["type", "value"],
            "additionalProperties": false
          }
        },
        "reminders": {
          "type": "array",
          "description": "Reminders the user asked for in this turn, or empty.",
          "items": {
            "type": "object",
            "properties": {
              "what": { "type": "string", "description": "What to remind, in a few words, in the user's words and language." },
              "at": { "type": "string", "description": "Local date and time, as YYYY-MM-DD HH:MM." }
            },
            "required": ["what", "at"],
            "additionalProperties": false
          }
        }
      },
      "required": ["say", "emotion", "actions", "reminders"],
      "additionalProperties": false
    },
    "strict": true
  }
}"#;

/// Request fields that make the model answer with exactly one `respond` call.
fn respond_tool_fields() -> serde_json::Value {
    let tool: serde_json::Value = serde_json::from_str(RESPOND_TOOL).unwrap();
    serde_json::json!({
        "tools": [tool],
        "tool_choice": { "type": "function", "function": { "name": "respond" } },
    })
}

/// OpenAI implementation of all client traits.
pub struct OpenAiClient {
    client: reqwest::Client,
    api_key: String,
    system_prompt: String,
}

impl OpenAiClient {
    pub fn from_env() -> Self {
        Self {
            client: reqwest::Client::new(),
            api_key: std::env::var("OPENAI_API_KEY").expect("OPENAI_API_KEY not set"),
            system_prompt: system_prompt(),
        }
    }

    /// The system prompt with the memories and the context, then the session so far.
    fn conversation(
        &self,
        history: &[Turn],
        memories: &[String],
        context: &str,
    ) -> Vec<serde_json::Value> {
        let mut system_content = self.system_prompt.clone();
        if !memories.is_empty() {
            system_content.push_str(&format!(
                "\n\n## What you remember (oldest first; a later fact overrides an earlier one):\n{}",
                memories.join("\n")
            ));
        }
        let memories_len = system_content.len() - self.system_prompt.len();
        system_content.push_str(&format!("\n\n## Now\n{context}"));

        let mut messages = vec![serde_json::json!({ "role": "system", "content": system_content })];
        let session: Vec<serde_json::Value> = history.iter().flat_map(turn_messages).collect();
        // The size of each part, to see where the tokens go (a token is about 4 characters).
        println!(
            "[OpenAI] prompt chars: system {}, memories {} ({}), session {} ({} turns), now {}",
            self.system_prompt.len(),
            memories_len,
            memories.len(),
            session.iter().map(|m| m["content"].as_str().map_or(0, str::len)).sum::<usize>(),
            history.len(),
            context.len(),
        );
        messages.extend(session);
        messages
    }

    async fn chat_completion(
        &self,
        mut body: serde_json::Value,
    ) -> Result<Reply, ClientError> {
        if let (Some(body), serde_json::Value::Object(fields)) =
            (body.as_object_mut(), respond_tool_fields())
        {
            body.extend(fields);
        }

        let json = self
            .client
            .post("https://api.openai.com/v1/chat/completions")
            .bearer_auth(&self.api_key)
            .json(&body)
            .send()
            .await?
            .json::<serde_json::Value>()
            .await?;

        eprintln!("[DEBUG] full response: {}", serde_json::to_string_pretty(&json).unwrap());
        let usage = &json["usage"];
        println!(
            "[OpenAI] {}: {} tokens in ({} cached, {} audio), {} out",
            json["model"].as_str().unwrap_or("?"),
            usage["prompt_tokens"],
            usage["prompt_tokens_details"]["cached_tokens"],
            usage["prompt_tokens_details"]["audio_tokens"],
            usage["completion_tokens"],
        );

        let args = json["choices"][0]["message"]["tool_calls"]
            .as_array()
            .and_then(|calls| calls.iter().find(|c| c["function"]["name"] == "respond"))
            .and_then(|call| call["function"]["arguments"].as_str())
            .ok_or_else(|| {
                eprintln!("[AudioLLM] unexpected response: {json}");
                "no respond call in response"
            })?;

        Ok(Reply::from_response(args)?)
    }
}

impl AudioPrompt for OpenAiClient {
    async fn ask(
        &self,
        samples: &[f32],
        sample_rate: u32,
        history: &[Turn],
        memories: &[String],
        context: &str,
    ) -> Result<Reply, ClientError> {
        use base64::Engine as _;

        let audio_b64 =
            base64::engine::general_purpose::STANDARD.encode(encode_wav(samples, sample_rate));


        let mut messages = self.conversation(history, memories, context);

        messages.push(serde_json::json!({
            "role": "user",
            "content": [{
                "type": "input_audio",
                "input_audio": { "data": audio_b64, "format": "wav" },
            }],
        }));

        self.chat_completion(serde_json::json!({
            // gpt-audio-1.5 keeps to the strict `respond` schema.
            "model": "gpt-audio-1.5",
            "messages": messages,
            "temperature": 0.7,
        }))
        .await
    }

    async fn initiate(
        &self,
        idle_minutes: u64,
        history: &[Turn],
        memories: &[String],
        context: &str,
    ) -> Result<Reply, ClientError> {
        let mut messages = self.conversation(history, memories, context);
        // A system note, not a user message: nobody said this.
        messages.push(serde_json::json!({
            "role": "system",
            "content": format!(
                "Nobody has talked to you for {idle_minutes} minutes. If you feel like it, start \
                 something on your own: say something, show an emotion or move a little. You can \
                 also do nothing."
            ),
        }));

        // gpt-audio refuses requests without audio in or out; gpt-4o is its text sibling.
        self.chat_completion(serde_json::json!({
            "model": "gpt-4o",
            "messages": messages,
            "temperature": 0.7,
        }))
        .await
    }

    async fn look(
        &self,
        jpeg: &[u8],
        history: &[Turn],
        memories: &[String],
        context: &str,
    ) -> Result<Reply, ClientError> {
        use base64::Engine as _;

        let image_b64 = base64::engine::general_purpose::STANDARD.encode(jpeg);
        let mut messages = self.conversation(history, memories, context);
        messages.push(serde_json::json!({
            "role": "system",
            "content": "You just looked through your camera; the next image is what you see now. \
                        React to it like in a conversation: say what you notice, briefly. Don't \
                        describe it like a list.",
        }));
        // Images can only go in a user message.
        messages.push(serde_json::json!({
            "role": "user",
            "content": [{
                "type": "image_url",
                "image_url": { "url": format!("data:image/jpeg;base64,{image_b64}") },
            }],
        }));

        // gpt-audio doesn't take images.
        self.chat_completion(serde_json::json!({
            "model": "gpt-4o",
            "messages": messages,
            "temperature": 0.7,
        }))
        .await
    }

    async fn remind(
        &self,
        note: &str,
        history: &[Turn],
        memories: &[String],
        context: &str,
    ) -> Result<Reply, ClientError> {
        let mut messages = self.conversation(history, memories, context);
        // A system note, not a user message: nobody said this.
        messages.push(serde_json::json!({ "role": "system", "content": note }));

        // Like `initiate`: no audio in or out, so gpt-4o.
        self.chat_completion(serde_json::json!({
            "model": "gpt-4o",
            "messages": messages,
            "temperature": 0.7,
        }))
        .await
    }
}

impl TextPrompt for OpenAiClient {
    async fn ask(&self, text: &str) -> Result<Reply, ClientError> {

        self.chat_completion(serde_json::json!({
            "model": "gpt-4o-mini",
            "messages": [
                { "role": "system", "content": self.system_prompt },
                { "role": "user", "content": text },
            ],
            "temperature": 0.7,
        }))
        .await
    }
}

impl AudioToText for OpenAiClient {
    async fn transcribe(&self, samples: &[f32], sample_rate: u32) -> Result<String, ClientError> {
        let part = reqwest::multipart::Part::bytes(encode_wav(samples, sample_rate))
            .file_name("audio.wav")
            .mime_str("audio/wav")?;

        let json = self
            .client
            .post("https://api.openai.com/v1/audio/transcriptions")
            .bearer_auth(&self.api_key)
            .multipart(
                reqwest::multipart::Form::new()
                    .part("file", part)
                    // No language hint: Junior is spoken to in English and Spanish.
                    .text("model", "gpt-4o-mini-transcribe"),
            )
            .send()
            .await?
            .json::<serde_json::Value>()
            .await?;

        Ok(json["text"].as_str().unwrap_or("").trim().to_string())
    }
}
