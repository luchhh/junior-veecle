/// Command executor actor.
///
/// Reads BodyCommands from the Store, reports its `seq` in BodyTaken (so the writer
/// can send the next one), cancels any in-progress movement, then executes each command
/// in order:
///   speak   → pauses mic capture, plays TTS, resumes capture
///   forward / backward → drives motors for the given duration in seconds
///   left / right       → spins motors for the given angle in degrees
///   set_emotion        → publishes an EmotionCue for the LED face
///   notice             → like speak, in the system voice
///
/// It has no rules: it plays what it gets (Junior's quiet is applied in the core).
///
/// Speed constants (from physical measurements):
///   ROTATION_DEG_PER_S     = 30.0 deg/s
use std::time::Duration;

use junior_core::{BodyCommand, Move, Sound};
use veecle_os::runtime::{InitializedReader, Writer};

use crate::osal::gpio::{Gpio, GpioAbstraction as _};
use crate::osal::speaker::{Speaker, Voice};
use super::{BodyCommands, BodyTaken, EmotionCue};
use crate::features::hearing::CaptureState;

const ROTATION_DEG_PER_S: f64 = 30.0;

fn deg_to_duration(deg: f64) -> Duration {
    Duration::from_secs_f64(deg / ROTATION_DEG_PER_S)
}

#[veecle_os::runtime::actor]
pub async fn command_executor_actor(
    mut commands_in: InitializedReader<'_, BodyCommands>,
    mut taken_out: Writer<'_, BodyTaken>,
    mut capture_state_out: Writer<'_, CaptureState>,
    mut emotion_out: Writer<'_, EmotionCue>,
) -> std::convert::Infallible {
    let mut gpio = Gpio::new();
    let speaker = Speaker::from_env();
    let mut emotion_seq = 0u64;

    loop {
        let sequence = commands_in.wait_for_update().await.read_cloned();
        taken_out.write(BodyTaken { seq: sequence.seq }).await;

        // Cancel any in-progress movement before executing new commands —
        // mirrors Python's firmware.clear() call in Robot._handle_response().
        gpio.stop();

        veecle_os::telemetry::info!(
            "Executing commands",
            count = format!("{}", sequence.commands.len())
        );

        for cmd in sequence.commands {
            match cmd {
                BodyCommand::Say(body) => {
                    say(&speaker, &mut capture_state_out, &body, Voice::Junior).await;
                }
                BodyCommand::Notice(body) => {
                    say(&speaker, &mut capture_state_out, &body, Voice::System).await;
                }
                BodyCommand::Move(Move::Forward { secs }) => {
                    veecle_os::telemetry::info!("forward", secs = format!("{secs}"));
                    gpio.forward(100.0);
                    tokio::time::sleep(Duration::from_secs_f64(secs)).await;
                    gpio.stop();
                }
                BodyCommand::Move(Move::Backward { secs }) => {
                    veecle_os::telemetry::info!("backward", secs = format!("{secs}"));
                    gpio.reverse(100.0);
                    tokio::time::sleep(Duration::from_secs_f64(secs)).await;
                    gpio.stop();
                }
                BodyCommand::Move(Move::Left { deg }) => {
                    veecle_os::telemetry::info!("left", deg = format!("{deg}"));
                    gpio.left_turn(100.0);
                    tokio::time::sleep(deg_to_duration(deg)).await;
                    gpio.stop();
                }
                BodyCommand::Move(Move::Right { deg }) => {
                    veecle_os::telemetry::info!("right", deg = format!("{deg}"));
                    gpio.right_turn(100.0);
                    tokio::time::sleep(deg_to_duration(deg)).await;
                    gpio.stop();
                }
                BodyCommand::Move(Move::HappyDance) => {
                    veecle_os::telemetry::info!("happy_dance");
                    for _ in 0..2 {
                        gpio.reverse(100.0);
                        tokio::time::sleep(Duration::from_secs_f64(1.0)).await;
                        gpio.reverse(100.0);
                        tokio::time::sleep(Duration::from_secs_f64(1.0)).await;
                        gpio.forward(100.0);
                        tokio::time::sleep(Duration::from_secs_f64(2.0)).await;
                    }
                    gpio.stop();
                }
                BodyCommand::Play(Sound::HappyBirthdayGiorgio) => {
                    veecle_os::telemetry::info!("happy_birthday_giorgio");
                    capture_state_out.write(CaptureState { paused: true }).await;
                    speaker.play_wav_file("assets/happy-birthday-giorgio.wav").await;
                    capture_state_out.write(CaptureState { paused: false }).await;
                }
                BodyCommand::Emotion(emotion) => {
                    veecle_os::telemetry::info!("set_emotion", emotion = emotion.as_str());
                    emotion_seq += 1;
                    emotion_out
                        .write(EmotionCue { emotion: Some(emotion), seq: emotion_seq })
                        .await;
                }
            }
        }
    }
}

async fn say(speaker: &Speaker, capture_state_out: &mut Writer<'_, CaptureState>, body: &str, voice: Voice) {
    // Pause capture so the robot doesn't hear its own voice.
    capture_state_out.write(CaptureState { paused: true }).await;
    speaker.speak(body, voice).await;
    capture_state_out.write(CaptureState { paused: false }).await;
}
