# Junior

**A personal exploration of embodied intelligence, in Rust.**

Junior is a small robot car that listens, talks, moves and remembers. It runs on a Raspberry Pi 5 with an LED face driven by an STM32, and uses OpenAI models for voice and language.

This is a Rust rewrite of the original [Python project](https://github.com/luchhh/junior), built on the [veecle-os](https://github.com/luchhh/veecle-os) actor runtime.

[![Watch the video](https://img.youtube.com/vi/bM361nl3FtY/0.jpg)](https://www.youtube.com/watch?v=bM361nl3FtY)

---

## Why This Project?

Junior explores what it takes for a robot to feel like a companion rather than a voice assistant on wheels. It's a learning platform, not a product: a place to experiment with:
- **Voice interaction**: talking to a robot naturally, without it hearing itself or answering noise
- **Memory**: remembering who the user is and what is going on in their life, like a person would
- **Initiative**: starting things on its own, without becoming annoying
- **Privacy**: what stays on the robot (sleep mode, meetings, the camera) and what goes to the cloud
- **Embedded Rust**: an actor runtime on the Pi, and async firmware on a microcontroller

---

## How It Works

### Hardware

- **Raspberry Pi 5** (8GB) running Junior
- **STM32F4DISCOVERY** driving an 8x8 **MAX7219** LED matrix: Junior's face
- **L298N motor controller** and a four-wheel Waveshare chassis
- **USB microphone** and **USB speaker**

The full list, with brands and models, is in [docs/COMPONENTS.md](docs/COMPONENTS.md).

### Software Architecture

Junior is a set of actors (veecle-os) that talk through typed slots. All the decisions live in a pure Rust core (`junior-core`) with no I/O, so they are tested without hardware; the actors around it only do the I/O. See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

A voice turn:
1. Captures speech with a voice activity detector, and drops sounds without human speech (a local Silero VAD)
2. Sends the audio to `gpt-audio-1.5`, which answers with what to say, an emotion and actions
3. Says it with OpenAI TTS (the mic is paused meanwhile), shows the emotion on the face, and moves

Around that:
- **Memory**: every turn is noted on the robot; after a conversation, a model tidies the notes into "who the user is" and "these days", which go into every prompt, and a diary
- **Sleep**: asleep or in a meeting on the calendar, Junior only listens locally (faster-whisper) for "Junior, despierta", and nothing goes to the cloud
- **Reminders and calendar**: Junior reminds things when asked, and tells the user before events
- **Camera**: Junior can look, only after the user allows it; every photo is kept on the robot for audit
- **Initiative**: when nobody talks to it for a while, Junior may start something on its own

---

## Installation (Raspberry Pi)

```bash
git clone https://github.com/luchhh/junior-veecle.git
cd junior-veecle
bash scripts/setup-pi.sh
```

The setup script installs Rust, builds the project, sets up the UART for the face, and registers the systemd services (Junior, the local wake-word listener and the memory server).

```bash
cp .env.example .env  # then add your OPENAI_API_KEY and, optionally, your calendars
```

The firmware for the face is in `firmware/` (Embassy, flashed to the STM32F4DISCOVERY).

### Running

```bash
sudo systemctl start junior
journalctl -u junior -f
```

Or by hand:

```bash
cargo run --bin junior-audio
```

Pushing to `main` deploys to the Pi through GitHub Actions (a self-hosted runner on the Pi).

---

## Roadmap

### Completed
- ✅ Voice conversation with movement, emotions and an LED face
- ✅ Sleep mode with a local wake-up phrase
- ✅ Reminders, calendar alerts, and sleeping through meetings
- ✅ Camera, with the user's permission
- ✅ Long-term memory: who the user is, what is going on these days, and a diary
- ✅ Initiatives
- ✅ Battery power: no cable needed

### Planned
- [ ] **Recall** - Junior searches its diary when the conversation needs a memory
- [ ] **Wake-word model** - A dedicated detector for "Junior, despierta", instead of a speech-to-text model
- [ ] **Smart home integration** - Lights, heater and so on

## License

MIT

---

## Acknowledgments

Built as an experimental platform for learning about embodied AI, voice interaction, and robotics on edge devices.
