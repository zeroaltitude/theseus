# theseus-discord

The Discord binding (spec P5, M3): text and voice channels in one or more guilds, and direct messages, in the daemon's process.
Read by theseusd. The owner's view is `docs/discord.md`; how tasks get places is `docs/design/task-places.md`.

Key modules: `runtime.rs` (the gateway loop, the places, the commands), `courier.rs` and `courier/` (durable delivery, one lane a
place), `render.rs` and `render/` (pure: events in, messages out), `bindings.rs`, `runtime/live_board.rs`, `runtime/tasks.rs`,
`runtime/inbound.rs`, `runtime/voice.rs`, `policy.rs` (who is buzzed).

## What goes through whom

- **What a person does goes through the protocol** (`turn.submit`, `work.answer`, `execution.stop`), as the presser, so the core judges
  Discord as it judges the CLI. Decide no permission here.
- **What must be seen is an outbox post**, written by the core when it happens. Streamed text, tool lines and typing are best
  effort and never replayed.
- **One lane per place is the only writer of its messages**, posts first, in order. A second writer reorders a conversation. A
  create carries a nonce from its message's key, so a retry after a crash finds the first message.
- **Every text leaves masked.** A lane's write does it; a command's reply goes through `Shared::finish_command`, a follow-up or an
  ephemeral answer through `command_reply::leaving`: the secret's value out first, then the cut at 2,000 characters, then no mentions.
- **Every path that submits a message as his holds its `Receipt` until the answer**: dropped earlier, the message is lost when the
  daemon is killed between.
- **A lane's maps are bounded**: a new kind of key is kept or let go on purpose, or a long-lived place grows for ever.

## What the owner has settled

- **The DM task flow is locked.** `src/golden/dm_flow.txt` changes only with the owner's OK.
- **Every chat message may buzz by default; silence is a category's, a place's** (`policy::TABLE`). A new create says which it is.
- **A board is edited, never posted anew**, and never buzzes. Theseus speaks in the chat; boards only show.
- **A card of what waits, a reply and a reminder are never folded**, neither in the steps' fold nor in a catch-up.
- **`show_tools` and `show_thinking` are on unless a binding says no.**
- **A tool turn's line is said in a call when its loop ends**, not with the reply.

## Places

- **A place answers only where the bindings file binds it**: an interaction elsewhere gets no answer, so two daemons on one token
  do not both speak.
- **The binding tells the core its places before it reads a message**, or a private channel is taken for a shared one.
- **What is private is drawn in private places alone** (`Shared::is_private`): boards, agenda, cites, the voice channel's status
  (counts only, since everyone in it reads that).
- **A reaction counts only from an owner in a private place**, and one this module took reaches no other reader.
- **A card in a guild mentions exactly who may answer**; nothing else mentions anyone.
- **Nothing is opened at a bind or at `/new`**: the next message opens the session, through `Core::bind_place_to`.

## Discord's own limits

- Acknowledge an interaction within three seconds, on `Shared.interact`: the main client's rate limiter delays it behind a busy lane.
- A Components V2 message holds at most 40 components and 4,000 characters, its ids unique; a plain one 2,000 characters.
- An edit loop paces itself (a board, the presence, a forum card): Discord rate-limits a fast one, and the whole lane waits.

## Tests and traps

- `src/tests_outbox.rs` and `src/tests_gateway.rs` drive the binding against `theseus_sim::fake_discord`. `theseus-sim discord proof` is the
  live check of a change here.
- A test waits for every message and row it reads: a drained outbox does not mean the live tool line has landed.
- **Never bind the operator's places from a second daemon**: a test channel alone, a fresh state dir, no copy of his bindings file.
- Registering commands is global to the bot: a scratch daemon's list replaces the installed one's until that one starts again.
- A ledger row names a Discord id as a string. Clippy's `cmp_owned` turns `row["author_id"] == ID.to_string()` into a comparison with
  a number, which never matches: bind the string first.
