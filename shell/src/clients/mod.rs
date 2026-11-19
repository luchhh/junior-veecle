//! The clients Junior talks to, behind traits so the actors can be tested with mocks: the
//! model (OpenAI), the tidy-up model, the diary (mem0), the local listener and the camera.
use junior_core::memory::DiaryLine;
use junior_core::wake::Heard;
use junior_core::{Reply, Turn};

pub type ClientError = Box<dyn std::error::Error + Send + Sync>;

mod local_listener;
mod mem0;
mod openai;

pub use local_listener::LocalListenerClient;
pub use mem0::Mem0Client;
pub use openai::{OpenAiClient, OpenAiTidier, about, system_prompt};

/// A turn of the session as chat messages: what the user said and what Junior said back.
fn turn_messages(turn: &Turn) -> Vec<serde_json::Value> {
    let user = turn.user.iter().map(|t| serde_json::json!({ "role": "user", "content": t }));
    let junior = turn.junior.iter().map(|t| serde_json::json!({ "role": "assistant", "content": t }));
    user.chain(junior).collect()
}

/// Ask an AI model something using raw audio as input, returns its [Reply].
pub trait AudioPrompt: Send + Sync {
    /// `memory` is what Junior remembers of the user ("quién soy" and "estos días"), and
    /// `context` what the model needs to know about right now (the time, the open reminders
    /// and the calendar).
    fn ask(
        &self,
        samples: &[f32],
        sample_rate: u32,
        history: &[Turn],
        memory: &str,
        context: &str,
    ) -> impl std::future::Future<Output = Result<Reply, ClientError>> + Send;

    /// Nobody has talked to Junior for a while: let it start something on its own, or do
    /// nothing. `note` says what (see `junior_core::initiative`).
    fn initiate(
        &self,
        note: &str,
        history: &[Turn],
        memory: &str,
        context: &str,
    ) -> impl std::future::Future<Output = Result<Reply, ClientError>> + Send;

    /// Reminders are due, or events are coming: let Junior say so in its own words. `note`
    /// says which.
    fn remind(
        &self,
        note: &str,
        history: &[Turn],
        memory: &str,
        context: &str,
    ) -> impl std::future::Future<Output = Result<Reply, ClientError>> + Send;

    /// Junior took a photo (`jpeg`): let it react to what it sees.
    fn look(
        &self,
        jpeg: &[u8],
        history: &[Turn],
        memory: &str,
        context: &str,
    ) -> impl std::future::Future<Output = Result<Reply, ClientError>> + Send;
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

/// The memory sidecar (mem0) on the robot: it keeps Junior's diary, searchable by meaning.
pub trait MemoryClient: Send + Sync {
    /// Adds the lines to the diary as they are, without mem0's model rewriting them.
    fn add_diary(&self, lines: &[DiaryLine]) -> impl std::future::Future<Output = Result<(), ClientError>> + Send;
}

/// The model that tidies up Junior's memory (see [junior_core::tidy]).
pub trait Tidier: Send + Sync {
    /// Sends `input` (from [junior_core::tidy::input]) with the tidy-up instructions, and
    /// returns the model's answer: JSON, as [junior_core::tidy::SCHEMA] says.
    fn tidy(&self, input: &str) -> impl std::future::Future<Output = Result<String, ClientError>> + Send;
}

/// Listens to audio on the robot itself, so nothing leaves it.
pub trait LocalListener: Send + Sync {
    /// Transcribes the audio, used while Junior sleeps to find the wake-up phrase.
    fn transcribe_locally(
        &self,
        samples: &[f32],
        sample_rate: u32,
    ) -> impl std::future::Future<Output = Result<Heard, ClientError>> + Send;

    /// How many milliseconds of human speech the audio has, so noise never reaches the model.
    fn speech_ms(
        &self,
        samples: &[f32],
        sample_rate: u32,
    ) -> impl std::future::Future<Output = Result<u64, ClientError>> + Send;

    /// Keeps audio where the wake-up phrase was heard, with its transcript and whether it woke
    /// Junior up, to check the wake-ups.
    fn record_wake(
        &self,
        samples: &[f32],
        sample_rate: u32,
        heard: &Heard,
        woke_up: bool,
    ) -> impl std::future::Future<Output = Result<(), ClientError>> + Send;
}

/// Bundles the cloud client, the local [LocalListener] and the [Camera], implementing all
/// their traits by delegating to the respective inner clients.
pub struct JuniorClient<A, W, K> {
    pub audio: A,
    pub local: W,
    pub camera: K,
}

impl<A: AudioPrompt, W: Send + Sync, K: Send + Sync> AudioPrompt
    for JuniorClient<A, W, K>
{
    fn ask(
        &self,
        samples: &[f32],
        sample_rate: u32,
        history: &[Turn],
        memory: &str,
        context: &str,
    ) -> impl std::future::Future<Output = Result<Reply, ClientError>> + Send {
        self.audio.ask(samples, sample_rate, history, memory, context)
    }

    fn initiate(
        &self,
        note: &str,
        history: &[Turn],
        memory: &str,
        context: &str,
    ) -> impl std::future::Future<Output = Result<Reply, ClientError>> + Send {
        self.audio.initiate(note, history, memory, context)
    }

    fn remind(
        &self,
        note: &str,
        history: &[Turn],
        memory: &str,
        context: &str,
    ) -> impl std::future::Future<Output = Result<Reply, ClientError>> + Send {
        self.audio.remind(note, history, memory, context)
    }

    fn look(
        &self,
        jpeg: &[u8],
        history: &[Turn],
        memory: &str,
        context: &str,
    ) -> impl std::future::Future<Output = Result<Reply, ClientError>> + Send {
        self.audio.look(jpeg, history, memory, context)
    }
}

impl<A: Send + Sync, W: Send + Sync, K: Camera> Camera
    for JuniorClient<A, W, K>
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

impl<A: AudioToText, W: Send + Sync, K: Send + Sync> AudioToText
    for JuniorClient<A, W, K>
{
    fn transcribe(
        &self,
        samples: &[f32],
        sample_rate: u32,
    ) -> impl std::future::Future<Output = Result<String, ClientError>> + Send {
        self.audio.transcribe(samples, sample_rate)
    }
}

impl<A: Send + Sync, W: LocalListener, K: Send + Sync> LocalListener
    for JuniorClient<A, W, K>
{
    fn transcribe_locally(
        &self,
        samples: &[f32],
        sample_rate: u32,
    ) -> impl std::future::Future<Output = Result<Heard, ClientError>> + Send {
        self.local.transcribe_locally(samples, sample_rate)
    }

    fn speech_ms(
        &self,
        samples: &[f32],
        sample_rate: u32,
    ) -> impl std::future::Future<Output = Result<u64, ClientError>> + Send {
        self.local.speech_ms(samples, sample_rate)
    }

    fn record_wake(
        &self,
        samples: &[f32],
        sample_rate: u32,
        heard: &Heard,
        woke_up: bool,
    ) -> impl std::future::Future<Output = Result<(), ClientError>> + Send {
        self.local.record_wake(samples, sample_rate, heard, woke_up)
    }
}

/// Ask an AI model something using text as input, returns its [Reply].
pub trait TextPrompt: Send + Sync {
    fn ask(
        &self,
        text: &str,
    ) -> impl std::future::Future<Output = Result<Reply, ClientError>> + Send;
}

/// Transcribe raw audio into text.
pub trait AudioToText: Send + Sync {
    fn transcribe(
        &self,
        samples: &[f32],
        sample_rate: u32,
    ) -> impl std::future::Future<Output = Result<String, ClientError>> + Send;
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
