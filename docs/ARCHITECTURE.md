# Architecture

How the Rust code is organised: where the rules go, where the I/O goes, and where a new feature goes.

---

## Core and shell

**The core decides. The shell does.**

- **The core** (`junior-core`, a crate in the workspace) gets facts: what happened, what the model asked for, the time. It returns decisions. It has no veecle-os, no tokio, no network, no files, and it never reads the clock: `now` is a parameter.
- **The shell** (`junior-veecle`) has the actors, the Store slots and the clients (OpenAI, mem0, the local listener, the camera). It reads slots, calls the core, and carries out what the core returns. It has no product rules.

The core is a separate crate, so the compiler checks the rule: the core can't use a veecle-os type because it doesn't depend on veecle-os.

```
                 ┌───────────────────────────── SHELL (junior-veecle) ─────────────────────────────┐
  mic ──▶ AudioChunk ──▶ ┌────────────────┐ ──▶ BodyCommands ──▶ executor ──▶ speaker, motors, face
  reminder actor ──────▶ │  junior actor  │ ──▶ ReminderChange ──▶ reminder actor
  initiative actor ────▶ │                │ ──▶ Availability ──▶ initiative actor
                         │                │ ──▶ Sleeping, Thinking ──▶ display actor
                         └───────┬────────┘
                                 │ plain Rust calls and types
                 ────────────────┼───────────────────────────────────────────────────────────────
                                 ▼
                 ┌───────────────────────────── CORE (junior-core) ────────────────────────────────┐
                 │  Junior        the state, and the two decisions of a turn                       │
                 │  Event         something that happened                                          │
                 │  Availability  may Junior talk now?                                             │
                 │  Plan          what really happens after the model answers                      │
                 └─────────────────────────────────────────────────────────────────────────────────┘
```

---

## A turn

Every turn has the same shape: something happens, Rust decides, maybe the model is asked, Rust decides again, the body acts.

```
 event ──▶ junior.start_turn() ──▶ Step
                                     │
           ├─ Say / Nothing ─────────┤  (a fixed sentence, or nothing)
                                     │ AskModel
                                     ▼
                         shell calls the model (I/O)
                                     │ Reply
                                     ▼
                          junior.finish_turn() ──▶ Plan ──▶ shell carries it out (I/O)
```

```rust
let step = junior.start_turn(event, now);
if let Step::AskModel(prompt) = step {
    let reply = model.prompt(prompt, memories).await;   // I/O, in the shell
    let plan = junior.finish_turn(reply, now);
    // the shell carries out the plan
}
```

### `start_turn`: should we ask the model?

```rust
enum Step {
    AskModel(Prompt),
    Say(Vec<BodyCommand>),      // a fixed sentence; the model is not asked
    CheckWakePhrase,            // transcribe on the robot only
    Nothing,                    // dropped
}
```

| Event | Junior | Step |
|---|---|---|
| `UserSpoke` | awake | `AskModel`: the audio, the session, the time and the open reminders |
| `UserSpoke`, less than 250 ms of speech | awake | `Nothing`: it is noise |
| `UserSpoke` | asleep | `CheckWakePhrase` |
| `NobodyTalked` | 2 initiatives in a row unanswered | `Nothing` |
| `ReminderDue` | free | `AskModel`, so it says the reminder in its own words |
| `ReminderDue` | quiet or asleep | `Say` "Recordatorio: llamar a mamá." |

The shell adds the long-term memories to the prompt, because fetching them is I/O.

### `finish_turn`: what does the model get?

The model only asks. `finish_turn` applies the rules to its `Reply` and returns the `Plan`:

| Event | The model asked for | Plan |
|---|---|---|
| `UserSpoke` | emotion happy, say "vale", remind "llamar a mamá" at 15:00 | body: emotion, say "vale" · reminders: add one · remember: session only (reminders stay out of mem0) |
| `UserSpoke` | allow camera 10 min, say "te veo" | body: notice "Cámara encendida, 10 minutos.", say "te veo" |
| `UserSpoke`, quiet | be quiet 0, say "¡Gracias!" | the quiet ends first, so "¡Gracias!" is said |
| `UserSpoke`, camera on | say "buenas noches", sleep | body: say, notice "Cámara apagada." · then: sleep |
| `NobodyTalked` | allow camera 10 min, say "hola" | body: say "hola" (Junior can't allow its own camera) |
| `PhotoTaken` | look | nothing (a look can't start another look) |

---

## `Junior`: the state

The decisions depend on things Junior keeps between turns, so `Junior` is a struct with methods, not free functions. It is still pure: no slots, no network, no clock.

- awake or asleep
- until when Junior is quiet
- the initiatives in a row nobody answered
- the session (the last hour, word for word)
- until when the camera is allowed
- the event of the current turn, so `finish_turn` knows the rules for it

```
                 then: Sleep
     ┌──────────┐ ───────────▶ ┌──────────┐
     │  Awake   │              │  Asleep  │   audio: only the wake-up phrase is checked,
     │          │ ◀─────────── │          │   on the robot; nothing goes to the cloud
     └──────────┘  wake phrase └──────────┘
```

After each turn, the shell publishes what others need to see: `Sleeping` for the face, and `Availability` for the initiative actor.

Anything that must survive a restart is saved by the actor that owns it, not only kept in `Junior`. For example, the reminders live in the reminder actor's file; `Junior` only sees the open list.

---

## `Event`: something that happened

Each event is a fact, named in the past tense:

```rust
enum Event {
    UserSpoke { speech_ms: Option<u64> },   // None: the speech check failed
    NobodyTalked { minutes: u64 },
    ReminderDue(Vec<Reminder>),
    CameraTimedOut,
    PhotoTaken,
    HeardWhileAsleep(String),
    MeetingStarted,                         // from the calendar: Junior sleeps through it
    MeetingEnded,
}
```

What the core doesn't need, the audio and the photo, stays in the shell with the event.

The meeting events come from time passing: `Junior` knows the agenda and says when the next one is (`next_meeting_event`); the junior actor waits for it.

Some events are a result of an earlier step. `Plan.then = Look` makes the shell take a photo, which comes back as `PhotoTaken`. `CheckWakePhrase` makes the shell transcribe on the robot, which comes back as `HeardWhileAsleep`.

### Who may do what

The event decides which requests of the model count:

| Event | Change reminders | Allow the camera | Look | Sleep |
|---|---|---|---|---|
| `UserSpoke` | yes | yes | if allowed | yes |
| `NobodyTalked` | no | no | if allowed | yes |
| `ReminderDue`, `PhotoTaken` | no | no | no | no |

### When Junior can't talk freely

Each event says what happens when `Availability` is not `Free`:

| Event | `SystemVoice` | `Brief` (in a meeting) |
|---|---|---|
| `NobodyTalked` | drop it | drop it |
| `ReminderDue` | a fixed sentence in the system voice | "Recordatorio.", and the reminder is postponed to the end of the meeting |
| `CameraTimedOut` | a fixed sentence: "Cámara apagada." | can't happen: the camera turns off when a meeting starts |

---

## `Availability`: may Junior talk now?

One answer for everybody, from all the reasons to be silent. The strictest reason wins:

```rust
enum Speech { Free, SystemVoice, Brief }
```

| Asleep | In a meeting | Quiet | Speech | May take the initiative |
|---|---|---|---|---|
| no | no | no | `Free` | yes |
| no | no | yes | `SystemVoice` | no |
| yes | no | – | `SystemVoice` | no |
| yes | yes | – | `Brief` | no |

- `Free`: Junior talks with its own voice.
- `SystemVoice`: only fixed sentences, in the system voice ("Recordatorio: llamar a mamá.").
- `Brief`: the user is in a meeting (on the calendar, with other people, until 15 minutes after its end). Junior sleeps, so nothing it hears goes to the cloud, and says only the shortest fixed sentence ("Recordatorio."). The wake-up phrase wakes it until the meeting ends.

`Junior` combines the reasons itself (`Availability::combine`), so its decisions always use the newest values: after "cállate", the next event is already quiet. It publishes `Availability` for the other actors, which only read it. No other actor decides whether Junior may talk.

`be_quiet` is applied in `finish_turn`: it changes the quiet before the speech of the same turn is checked, so "ya puedes hablar" isn't muted by the quiet it ends. The executor has no rules: it plays what it gets.

---

## `Reply`, `Plan` and `BodyCommand`

- **`Reply`**: what the model returned, a list of `Intent`s: say, emotion, move, be quiet, sleep, remind, cancel a reminder, look, allow the camera.
- **`BodyCommand`**: what the executor runs: say, notice (the system voice), move, emotion, play a sound.
- **`Plan`**: what really happens.

```rust
struct Plan {
    body: Vec<BodyCommand>,     // to the executor, in order
    reminders: ReminderChange,  // to the reminder actor
    remember: Remember,         // LongTerm | SessionOnly | Nothing
    then: Then,                 // Nothing | Look | Sleep
}
```

The fields are grouped by who carries them out:

- The voice, the movements and the face are one list, because their order matters and one actor runs them: the emotion first, so the face reacts at once, then the speech, then the movements.
- The rest goes to other places, so it gets its own fields. The executor never sees a `Sleep` or a `Remind` it must ignore.
- `then` is one enum, not two flags: "look and sleep" can't be written.

The shell always carries out a plan in this order: the body, the reminders, the memory, then `then`.

The transcript of the user arrives after the plan, so it never delays the reply. The shell gives it to `junior.add_transcript(text)`, which completes the turn in the session; if `remember` is `LongTerm`, the shell also sends the turn to mem0.

---

## Slots

veecle-os slots have rules that shape the shell:

- **One writer per slot.** Each slot has one owner. Only the junior actor writes `BodyCommands`. Each source of events has its own slot.
- **A slot keeps only the latest value.** That is right for state slots (`Availability`, `Sleeping`, `Reminders`): the reader wants the newest value. For event slots (`BodyCommands`, `ReminderDue`, `ReminderChange`) a value that is written over before it is read is lost. So every event slot follows one rule:
  - The value has a `seq`.
  - The reader writes back the last `seq` it took (for example `BodyTaken` from the executor).
  - The writer keeps an outbox and writes the next value only after the reader took the previous one. Waiting for that is one more `select!` arm, so the writer doesn't block.
- **`Reader`, not `InitializedReader`, where an actor must start before the slot has a value.** The junior actor must start before the first audio chunk, so that reminders are said after a restart. A slot read with `Reader` has a `Default` that means something: `Availability::default()` is `Free`.
- **The Store types (`#[derive(Storable)]`) are in the shell**, as thin wrappers around the core types.
- **Configuration is read in the actors and clients** (`from_env`), not in `execute!`, whose validation blocks can't capture variables. The core gets plain config structs.

---

## Interfaces

- The clients are behind traits, so the actors are tested with mocks: the model (`AudioPrompt`), mem0 (`MemoryClient`), the local listener and the camera.
- The hardware is behind the OSAL traits: the speaker, the GPIO, the camera.

The core needs none of them, because it does no I/O.

---

## Tests

- **The core:** plain tests, no Store, no mocks, no async. A fixed `now`.

  ```rust
  #[test]
  fn an_initiative_cannot_allow_the_camera() {
      let mut junior = Junior::default();
      junior.start_turn(Event::NobodyTalked { minutes: 25 }, t0());
      let plan = junior.finish_turn(reply([AllowCamera(10.0), Say("hola")]), t0());
      assert_eq!(plan.body, [BodyCommand::Say("hola".into())]);
  }
  ```

  The rules are tested here.

- **The actors:** a few tests through the Store, with the mock clients, to check the wiring.

---

## Layout

```
core/                    junior-core: the rules. No veecle-os, no tokio
  junior.rs              Junior, start_turn, finish_turn, Step
  event.rs               Event, who may do what, what happens when Junior can't talk
  plan.rs                Reply, Intent, Plan, BodyCommand
  availability.rs        Availability, Speech
  reminders.rs, camera.rs, session.rs, quiet.rs, wake.rs, time.rs
shell/                   junior-veecle: the actors and the I/O
  src/features/          one folder per feature: its actors, its slots, its other files
    junior/              the junior actor; Availability, Sleeping, Thinking
    reminders/           the reminder actor and its file; ReminderChange, Reminders, ReminderDue
    initiative/          the initiative actor; Initiative
    body/                the executor; BodyCommands, BodyTaken, EmotionCue
    hearing/             the mic; AudioChunk, VoiceActivity, CaptureState
    face/                the LED face
    whisper/             the Whisper pipeline (junior-whisper)
  src/clients/           shared: OpenAI, mem0, the local listener, the camera trait
  src/osal/              shared: hardware
  src/outbox.rs          shared: the writer's side of an event slot
  src/bin/               junior-audio, junior-whisper
```

The folders in `shell/src/features/` are features; everything next to them is shared. A slot lives in the feature it is about, even when another feature writes it (e.g. the junior actor writes `ReminderChange`). The core is split by feature too, with one file each, plus the files of the turn that all features share (`junior.rs`, `event.rs`, `plan.rs`, `availability.rs`).

---

## Adding a feature

Most features are one of these, or both:

**Something new that wants Junior to act** (for example a doorbell):

1. A folder in `shell/src/features/` with an actor that owns the source and writes its own slot, with a `seq`.
2. A new `Event` variant, for example `DoorbellRang`, with its rules in the core: what Junior may do in that turn, and what happens when it can't talk.
3. One `select!` line in the junior actor that turns the slot into the event.

**A new reason to be silent** (for example a meeting):

1. A folder in `shell/src/features/` with an actor that owns the source and writes a state slot.
2. The junior actor keeps the latest value in `Junior`, and `Availability::combine` takes it into account. Add a `Speech` level if none of the existing ones fits.

**A new thing the model can ask for** (for example a new movement):

1. A new `Intent`, and its rule in `finish_turn`: who may ask for it, and what it becomes.
2. If the body runs it, a new `BodyCommand`. If something else carries it out, a field in `Plan`.

In every case the rules go into the core, with plain tests. The junior actor only gets the wiring.
