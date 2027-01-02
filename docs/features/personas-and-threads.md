# Many characters, one memory

*One page on personas. Updated 2027-01-02. Threads, which this page also described, were retired on 2026-11-22: a message runs in its
place's conversation, and every conversation draws on the one memory. How they worked is in [the design note](../design/threads.md); their
records are kept, and no command reads them.*

## What it is

**Personas** are characters of one agent, not separate agents. Give Theseus more than one: a name, an emoji, a
speaking voice, and a file that describes its character. Bind one to a channel, or start a message with `@name` or
`/as name`, and that persona answers in the same conversation, with the same record and the same memory, so what you
told one, the others know.

## How it works

- Your persona file replaces the default one whole (`crates/theseus-core/src/persona.rs`, `engage.rs`). Who speaks is decided
  first by the conversation's own choice, then the channel's, then the default. A task speaks as the persona that started it.
- The personas' context files are one layer of every compiled request, so switching personas changes no byte of the cached prompt
  ([Context compiled for each turn](compiled-context.md)).
- `theseus persona import` brings another agent's workspace over as a persona, and that agent's own past ranks a
  little higher in recall while its persona is speaking. Its files follow the agent's own with the nightly import, told with
  an Undo; what you changed here stays.

## What you see on each surface

- **Discord:** a persona answers under its own name and emoji, and speaks in its own voice in a call.
- **Terminal:** `theseus persona`, `persona voice`, `persona rate`.

## The proof

- **Tests check each persona rule** (`crates/theseus-core/src/tests_persona.rs`, `tests_engage.rs`): the file
  replaces the default whole; the order of who speaks; a task speaks as its starter; and no byte of the cached
  prompt changes on a switch.
- **Live:** five personas are set up on the owner's daemon.

## The limits today

- With `[threads] persona_engage = "act"` (off by default), Jev picks the persona of a message that names none; an
  unsure pick leaves the one that answered last.
- The personality exam (`bench/personality/`) is built and has not been run on the real model.

## What is coming

- **In the 2.x line:** the personality exam, run on the real model and published with the other benchmarks.

Related: [Jev in the core](jev-in-the-core.md) (the persona question),
[Durable tasks](durable-tasks.md) (a task speaks as the persona that started it).
