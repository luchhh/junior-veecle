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
  memory actor ────────▶ │                │ ──▶ Remembered ──▶ memory actor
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
| `UserSpoke` | awake | `AskModel`: the audio, the session, what Junior remembers, the time and the open reminders |
| `UserSpoke`, less than 250 ms of speech | awake | `Nothing`: it is noise |
| `UserSpoke` | asleep | `CheckWakePhrase` |
| `NobodyTalked` | 2 initiatives in a row unanswered | `Nothing` |
| `ReminderDue` | free | `AskModel`, so it says the reminder in its own words |
| `ReminderDue` | quiet or asleep | `Say` "Recordatorio: llamar a mamá." |

### `finish_turn`: what does the model get?

The model only asks. `finish_turn` applies the rules to its `Reply` and returns the `Plan`:

| Event | The model asked for | Plan |
|---|---|---|
| `UserSpoke` | emotion happy, say "vale", remind "llamar a mamá" at 15:00 | body: emotion, say "vale" · reminders: add one |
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

Anything that must survive a restart is saved by the actor that owns it, not only kept in `Junior`. For example, the reminders live in the reminder actor's file; `Junior` only sees the open list. The session is the same: every turn goes to the memory actor as a rough note (`Junior::take_notes`), and after a restart the last hour comes back from the notes (`Junior::restore_session`).

The memory actor also owns what Junior remembers of the user. The core decides when to tidy the notes up (`memory::TidySchedule`) and checks the model's answer (`tidy::check`). The actor reads and writes the files, calls the model, and publishes the lists as `Memory`.

---

## `Event`: something that happened

Each event is a fact, named in the past tense (`UserSpoke`, `ReminderDue`, `MeetingStarted`). The list is in `core/src/event.rs`. What the core doesn't need, the audio and the photo, stays in the shell with the event.

Events come from three places:

- **Another actor** writes a slot: the user spoke, a reminder is due, nobody talked for a while.
- **Time passes**: `Junior` says when its next timed event is (e.g. `next_calendar_event`), and the junior actor waits for it. The core has no clock, so it can't wake itself up.
- **An earlier step**: `Plan.then = Look` makes the shell take a photo, which comes back as `PhotoTaken`. `CheckWakePhrase` makes the shell transcribe on the robot, which comes back as `HeardWhileAsleep`.

### Who may do what

The event decides which requests of the model count. Only someone talking may change reminders or allow the camera; events nobody asked for (a due reminder, a photo) can't make Junior look or sleep. The table per event is on `Event` in `core/src/event.rs`.

### When Junior can't talk freely

Each event also says what happens when `Availability` is not `Free`: dropped, a fixed sentence in the system voice instead of the model, or, in a meeting, the shortest sentence and the rest for after it. The table per event is on `Event` too.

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
    then: Then,                 // Nothing | Look | Sleep
}
```

The fields are grouped by who carries them out:

- The voice, the movements and the face are one list, because their order matters and one actor runs them: the emotion first, so the face reacts at once, then the speech, then the movements.
- The rest goes to other places, so it gets its own fields. The executor never sees a `Sleep` or a `Remind` it must ignore.
- `then` is one enum, not two flags: "look and sleep" can't be written.

The shell always carries out a plan in this order: the body, the reminders, then `then`.

The transcript of the user arrives after the plan, so it never delays the reply. The shell gives it to `junior.add_transcript(text)`, which completes the turn in the session.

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

- The clients are behind traits, so the actors are tested with mocks: the model (`AudioPrompt`), the tidy-up model (`Tidier`), mem0 (`MemoryClient`), the local listener and the camera.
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
  memory.rs, tidy.rs      what Junior remembers, and the tidy-up
  initiative.rs, reminders.rs, camera.rs, session.rs, quiet.rs, wake.rs, time.rs
shell/                   junior-veecle: the actors and the I/O
  src/features/          one folder per feature: its actors, its slots, its other files
    junior/              the junior actor; Availability, Sleeping, Thinking
    reminders/           the reminder actor and its file; ReminderChange, Reminders, ReminderDue
    initiative/          the initiative actor; Initiative
    memory/              the memory actor, the notes and the lists; Remembered, RememberedTaken, Memory
    body/                the executor; BodyCommands, BodyTaken, EmotionCue
    hearing/             the mic; AudioChunk, VoiceActivity, CaptureState
    face/                the LED face
    whisper/             the Whisper pipeline (junior-whisper)
  src/clients/           shared: OpenAI, mem0, the local listener, the camera trait
  src/osal/              shared: hardware
  src/outbox.rs          shared: the writer's side of an event slot
  src/bin/               junior-audio, junior-whisper, junior-calendar, junior-memory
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
