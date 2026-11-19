#!/usr/bin/env python3
"""Local listening for Junior, so this audio never leaves the robot.

  POST /transcribe  — body: a WAV file; returns {"text": "...", "logprob": N}
  POST /speech      — body: a WAV file; returns {"speech_ms": N}, the human speech in it

/transcribe is for the wake-up phrase while Junior sleeps.

Uses faster-whisper `tiny` on the CPU, with Spanish fixed and a prompt that primes it for
"Junior, despierta". Measured on the Pi 5 with real recordings: ~1.1 s per phrase, every
wake phrase transcribed correctly (English "Junior, wake up" too), and empty text for noise.
The Rust side decides whether the text is the wake-up phrase.

/speech uses the Silero VAD that ships with faster-whisper. Junior drops chunks without speech
(a door, a clap, music), so the cloud model never answers noise. Measured on the Pi 5: ~15 ms
per chunk, 0 ms of speech for silence, white noise, a clap and a tone.
"""

import io
import logging
import os

import uvicorn
from fastapi import FastAPI, Request
from faster_whisper import WhisperModel
from faster_whisper.audio import decode_audio
from faster_whisper.vad import VadOptions, get_speech_timestamps

logging.basicConfig(level=logging.INFO, format="%(asctime)s [wake] %(message)s")
logger = logging.getLogger(__name__)

MODEL = os.environ.get("WAKE_MODEL", "tiny")
LANGUAGE = os.environ.get("WAKE_LANGUAGE", "es")
PROMPT = os.environ.get("WAKE_PROMPT", "Junior, despierta.")

SAMPLE_RATE = 16_000
# No padding around speech, so the result is the speech itself.
VAD_OPTIONS = VadOptions(speech_pad_ms=0)

model = WhisperModel(MODEL, device="cpu", compute_type="int8", cpu_threads=4)
app = FastAPI()


@app.post("/transcribe")
async def transcribe(request: Request):
    audio = io.BytesIO(await request.body())
    segments, _ = model.transcribe(
        audio, beam_size=1, vad_filter=False, language=LANGUAGE, initial_prompt=PROMPT
    )
    segments = list(segments)
    text = " ".join(s.text.strip() for s in segments).strip()
    # How sure the model was, in its least sure segment: with the prompt, on unclear audio it
    # may write "Junior, despierta." without anyone saying it, and then it is less sure.
    logprob = min((s.avg_logprob for s in segments), default=0.0)
    # Only the length and the scores are logged: what is said near a sleeping Junior stays
    # private.
    logger.info(
        "transcribed %d chars, no_speech=%.2f logprob=%.2f",
        len(text),
        max((s.no_speech_prob for s in segments), default=1.0),
        logprob,
    )
    return {"text": text, "logprob": logprob}


@app.post("/speech")
async def speech(request: Request):
    audio = decode_audio(io.BytesIO(await request.body()), sampling_rate=SAMPLE_RATE)
    spans = get_speech_timestamps(audio, VAD_OPTIONS)
    speech_ms = sum(s["end"] - s["start"] for s in spans) * 1000 // SAMPLE_RATE
    logger.info("speech %d ms of %d ms", speech_ms, len(audio) * 1000 // SAMPLE_RATE)
    return {"speech_ms": speech_ms}


if __name__ == "__main__":
    uvicorn.run(app, host="127.0.0.1", port=8001, log_level="warning")
