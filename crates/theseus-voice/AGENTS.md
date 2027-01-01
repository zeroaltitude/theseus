# theseus-voice

The voice engine: what a call hears, when it speaks, and when it stops. Read by theseus-discord. The engine is `src/engine.rs` and `src/engine/`;
each other module's doc comment is its record. A cold target's first build takes minutes (songbird, DAVE, libopus by cmake).

Key modules: `heard.rs` (the pure rules of a barge-in), `listen.rs` and `flux.rs` (Deepgram Flux, the default listener), `unclear.rs` (the judge of short
transcripts), `echo.rs` and `aec.rs` (its own voice taken out), `engine/mute.rs`.

- **A barge-in holds, then decides**: the sound stops the queue, and the transcript says whether it was a person, an echo or a "yes". Deciding on the
  sound alone makes it stop for a cough, or for itself.
- **A sound at the join is no turn** until it is long or clear: the echo canceller has not learned the room yet.
- **Its own voice is taken out per listener**, by the clips as they were sent. A new way to play sound goes through the same seam, or the engine
  hears itself and answers.
- **A muted call hears nothing and still speaks**: frames are dropped at the door, so nothing is transcribed or paid for.
- **The judge is asked only where the rules are unsure**, within its bound; with none, the rules decide.
- **A turn's line said ahead does not end the turn**, and one for a turn whose reply went is dropped.
- **Rules are pure and run on ticks**: a test scripts frames and events, never a clock.
- `deny.toml` allows MPL-2.0 for seven of its crates by name, and ignores six advisories, each with its reason: a new dependency here is checked
  against both.
