use crate::types::RobotCommand;

pub type ClientError = Box<dyn std::error::Error + Send + Sync>;

const SYSTEM_PROMPT: &str =
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/prompts/system.md"));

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

/// One exchange of the conversation: what the user said and what Junior said back.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Turn {
    pub user: Option<String>,
    pub junior: Option<String>,
}

impl Turn {
    fn messages(&self) -> Vec<serde_json::Value> {
        let user = self.user.iter().map(|t| serde_json::json!({ "role": "user", "content": t }));
        let junior =
            self.junior.iter().map(|t| serde_json::json!({ "role": "assistant", "content": t }));
        user.chain(junior).collect()
    }
}

/// Ask an AI model something using raw audio as input, returns parsed commands.
pub trait AudioPrompt: Send + Sync {
    /// `situation` is the time now and the open reminders (see [crate::reminder::situation]).
    fn ask(
        &self,
        samples: &[f32],
        sample_rate: u32,
        history: &[Turn],
        memories: &[String],
        situation: &str,
    ) -> impl std::future::Future<Output = Result<Vec<RobotCommand>, ClientError>> + Send;

    /// Nobody has talked to Junior for `idle_minutes`: let it start something on its own,
    /// or do nothing.
    fn initiate(
        &self,
        idle_minutes: u64,
        history: &[Turn],
        memories: &[String],
        situation: &str,
    ) -> impl std::future::Future<Output = Result<Vec<RobotCommand>, ClientError>> + Send;

    /// Reminders are due: let Junior say them in its own words. `note` says which.
    fn remind(
        &self,
        note: &str,
        history: &[Turn],
        memories: &[String],
        situation: &str,
    ) -> impl std::future::Future<Output = Result<Vec<RobotCommand>, ClientError>> + Send;

    /// Junior took a photo (`jpeg`): let it react to what it sees.
    fn look(
        &self,
        jpeg: &[u8],
        history: &[Turn],
        memories: &[String],
        situation: &str,
    ) -> impl std::future::Future<Output = Result<Vec<RobotCommand>, ClientError>> + Send;
}

/// Junior's camera, and the record of every photo it takes.
pub trait Camera: Send + Sync {
    /// Takes one photo, as JPEG.
    fn capture(&self) -> impl std::future::Future<Output = Result<Vec<u8>, ClientError>> + Send;

    /// Keeps the photo and what Junior said about it, for audit.
    fn record(
        &self,
        jpeg: &[u8],
        said: Option<&str>,
    ) -> impl std::future::Future<Output = Result<(), ClientError>> + Send;
}

/// Store and retrieve long-term memories from an external memory sidecar.
pub trait MemoryClient: Send + Sync {
    /// The most recent `limit` memories, oldest first.
    fn recent(
        &self,
        limit: usize,
    ) -> impl std::future::Future<Output = Result<Vec<String>, ClientError>> + Send;

    /// Hand a conversation turn to the memory store, which extracts the facts worth keeping.
    fn add(
        &self,
        turn: &Turn,
    ) -> impl std::future::Future<Output = Result<(), ClientError>> + Send;
}

/// Listens to audio on the robot itself, so nothing leaves it.
pub trait LocalListener: Send + Sync {
    /// Transcribes the audio, used while Junior sleeps to find the wake-up phrase.
    fn transcribe_locally(
        &self,
        samples: &[f32],
        sample_rate: u32,
    ) -> impl std::future::Future<Output = Result<String, ClientError>> + Send;

    /// How many milliseconds of human speech the audio has, so noise never reaches the model.
    fn speech_ms(
        &self,
        samples: &[f32],
        sample_rate: u32,
    ) -> impl std::future::Future<Output = Result<u64, ClientError>> + Send;
}

/// Bundles the cloud client, the [MemoryClient], the local [LocalListener] and the [Camera],
/// implementing all their traits by delegating to the respective inner clients.
pub struct MemoryAwareClient<A, M, W, K> {
    pub audio: A,
    pub memory: M,
    pub local: W,
    pub camera: K,
}

impl<A: AudioPrompt, M: Send + Sync, W: Send + Sync, K: Send + Sync> AudioPrompt
    for MemoryAwareClient<A, M, W, K>
{
    fn ask(
        &self,
        samples: &[f32],
        sample_rate: u32,
        history: &[Turn],
        memories: &[String],
        situation: &str,
    ) -> impl std::future::Future<Output = Result<Vec<RobotCommand>, ClientError>> + Send {
        self.audio.ask(samples, sample_rate, history, memories, situation)
    }

    fn initiate(
        &self,
        idle_minutes: u64,
        history: &[Turn],
        memories: &[String],
        situation: &str,
    ) -> impl std::future::Future<Output = Result<Vec<RobotCommand>, ClientError>> + Send {
        self.audio.initiate(idle_minutes, history, memories, situation)
    }

    fn remind(
        &self,
        note: &str,
        history: &[Turn],
        memories: &[String],
        situation: &str,
    ) -> impl std::future::Future<Output = Result<Vec<RobotCommand>, ClientError>> + Send {
        self.audio.remind(note, history, memories, situation)
    }

    fn look(
        &self,
        jpeg: &[u8],
        history: &[Turn],
        memories: &[String],
        situation: &str,
    ) -> impl std::future::Future<Output = Result<Vec<RobotCommand>, ClientError>> + Send {
        self.audio.look(jpeg, history, memories, situation)
    }
}

impl<A: Send + Sync, M: Send + Sync, W: Send + Sync, K: Camera> Camera
    for MemoryAwareClient<A, M, W, K>
{
    fn capture(&self) -> impl std::future::Future<Output = Result<Vec<u8>, ClientError>> + Send {
        self.camera.capture()
    }

    fn record(
        &self,
        jpeg: &[u8],
        said: Option<&str>,
    ) -> impl std::future::Future<Output = Result<(), ClientError>> + Send {
        self.camera.record(jpeg, said)
    }
}

impl<A: Send + Sync, M: MemoryClient, W: Send + Sync, K: Send + Sync> MemoryClient
    for MemoryAwareClient<A, M, W, K>
{
    fn recent(
        &self,
        limit: usize,
    ) -> impl std::future::Future<Output = Result<Vec<String>, ClientError>> + Send {
        self.memory.recent(limit)
    }

    fn add(
        &self,
        turn: &Turn,
    ) -> impl std::future::Future<Output = Result<(), ClientError>> + Send {
        self.memory.add(turn)
    }
}

impl<A: AudioToText, M: Send + Sync, W: Send + Sync, K: Send + Sync> AudioToText
    for MemoryAwareClient<A, M, W, K>
{
    fn transcribe(
        &self,
        samples: &[f32],
        sample_rate: u32,
    ) -> impl std::future::Future<Output = Result<String, ClientError>> + Send {
        self.audio.transcribe(samples, sample_rate)
    }
}

impl<A: Send + Sync, M: Send + Sync, W: LocalListener, K: Send + Sync> LocalListener
    for MemoryAwareClient<A, M, W, K>
{
    fn transcribe_locally(
        &self,
        samples: &[f32],
        sample_rate: u32,
    ) -> impl std::future::Future<Output = Result<String, ClientError>> + Send {
        self.local.transcribe_locally(samples, sample_rate)
    }

    fn speech_ms(
        &self,
        samples: &[f32],
        sample_rate: u32,
    ) -> impl std::future::Future<Output = Result<u64, ClientError>> + Send {
        self.local.speech_ms(samples, sample_rate)
    }
}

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
                "messages": turn.messages(),
                "user_id": self.user_id,
            }))
            .send()
            .await?
            .error_for_status()?;
        Ok(())
    }
}

/// Ask an AI model something using text as input, returns parsed commands.
pub trait TextPrompt: Send + Sync {
    fn ask(
        &self,
        text: &str,
    ) -> impl std::future::Future<Output = Result<Vec<RobotCommand>, ClientError>> + Send;
}

/// Transcribe raw audio into text.
pub trait AudioToText: Send + Sync {
    fn transcribe(
        &self,
        samples: &[f32],
        sample_rate: u32,
    ) -> impl std::future::Future<Output = Result<String, ClientError>> + Send;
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

    /// The system prompt with the memories and the situation, then the session so far.
    fn conversation(
        &self,
        history: &[Turn],
        memories: &[String],
        situation: &str,
    ) -> Vec<serde_json::Value> {
        let mut system_content = self.system_prompt.clone();
        if !memories.is_empty() {
            system_content.push_str(&format!(
                "\n\n## What you remember (oldest first; a later fact overrides an earlier one):\n{}",
                memories.join("\n")
            ));
        }
        system_content.push_str(&format!("\n\n## Now\n{situation}"));

        let mut messages = vec![serde_json::json!({ "role": "system", "content": system_content })];
        messages.extend(history.iter().flat_map(Turn::messages));
        messages
    }

    async fn chat_completion(
        &self,
        mut body: serde_json::Value,
    ) -> Result<Vec<RobotCommand>, ClientError> {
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

        let args = json["choices"][0]["message"]["tool_calls"]
            .as_array()
            .and_then(|calls| calls.iter().find(|c| c["function"]["name"] == "respond"))
            .and_then(|call| call["function"]["arguments"].as_str())
            .ok_or_else(|| {
                eprintln!("[AudioLLM] unexpected response: {json}");
                "no respond call in response"
            })?;

        Ok(RobotCommand::from_response(args)?)
    }
}

impl AudioPrompt for OpenAiClient {
    async fn ask(
        &self,
        samples: &[f32],
        sample_rate: u32,
        history: &[Turn],
        memories: &[String],
        situation: &str,
    ) -> Result<Vec<RobotCommand>, ClientError> {
        use base64::Engine as _;

        let audio_b64 =
            base64::engine::general_purpose::STANDARD.encode(encode_wav(samples, sample_rate));


        let mut messages = self.conversation(history, memories, situation);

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
        situation: &str,
    ) -> Result<Vec<RobotCommand>, ClientError> {
        let mut messages = self.conversation(history, memories, situation);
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
        situation: &str,
    ) -> Result<Vec<RobotCommand>, ClientError> {
        use base64::Engine as _;

        let image_b64 = base64::engine::general_purpose::STANDARD.encode(jpeg);
        let mut messages = self.conversation(history, memories, situation);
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
        situation: &str,
    ) -> Result<Vec<RobotCommand>, ClientError> {
        let mut messages = self.conversation(history, memories, situation);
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
    async fn ask(&self, text: &str) -> Result<Vec<RobotCommand>, ClientError> {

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

fn encode_wav(samples: &[f32], sample_rate: u32) -> Vec<u8> {
    let mut cursor = std::io::Cursor::new(Vec::new());
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::new(&mut cursor, spec).unwrap();
    for &s in samples {
        writer
            .write_sample((s * 32_767.0).clamp(-32_768.0, 32_767.0) as i16)
            .unwrap();
    }
    writer.finalize().unwrap();
    cursor.into_inner()
}
