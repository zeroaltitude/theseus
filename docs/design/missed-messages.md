# Messages written while Theseus was away (build 313)

A message typed to Theseus while his daemon was down used to be lost: Discord hands a message to whoever is connected
when it is written, and nobody asked for it afterwards. Now he asks. Every place he listens in is read after he
connects, from the last message he had dealt with, and what he finds runs as if it had just come.

Code: `crates/theseus-discord/src/runtime/missed.rs` (the reading and the record), `runtime/inbound.rs` (`Shared::hear`, the
one way in for a message, live or missed), `crates/theseus-core/src/taken.rs` (the mark a turn leaves).

## When something is read

- **RESUMED: nothing.** When the connection drops for a moment, Discord keeps the session and, on the resume, sends
  everything that was missed itself, in order. That is its own rule, and it is left to it.
- **READY: every place.** A new session (each start of the daemon, or a resume Discord refused) is told nothing of
  before. Each DM and bound channel, and each thread or channel a task works in, is read once (`GET
  /channels/<id>/messages`). A place that begins later (a task's thread, once its task is known again) is read then. The
  channels that only carry what Theseus says (the task home, an index card) are not read. The announcement channel is
  read for one thing, once it stands: his replies, for one may be to what a task said of itself there (`notify-channel.md`).
- A daemon that starts again does not try to resume the session of the one before it: much of a start hangs on READY
  (the emojis, the forum, the guild's voice states), and the reading finds the same messages.

## What has been dealt with

Per channel there is a **floor**: the message up to which everything is dealt with. It stands in META
`discord.heard.<channel>`, and moves only past messages that are. A message can be dealt with in two ways:

- **A turn took it in.** Then the frame that writes it into the session also writes `msg.taken.discord.<message>`: both or neither.
  A steered message, one that joined a running turn, has its mark in that turn's frame. `turn.submit`'s `messages` carries the ids.
- **It ran no turn**: a typed `/stop`, a reply that answered a card. Those few stand by id beside the floor, written right after the
  act and before the place hears anything else. A kill in that instant has it act a second time on what it already did (a stop
  of what is stopped, an answer to what is answered); the other order would lose it.

So a kill at any moment leaves each message on one side: in a session and marked, or neither, and then it is read again. A
message whose file was still being fetched, or that waited for a turn to end, was only in memory and is read again too. While
the daemon stops, nothing counts as dealt with. The marks a floor has passed end in the frame that writes that floor, so there are
only ever a few, and never a floor without what it stands on. The floor may lag: it is written a second after it moves, and the
marks speak for what lies after it.

Whoever hears a message first, the gateway or the reading, claims it (`Shared::claim`), and nobody else runs it.

With no floor (the first start of this build, a channel bound for the first time), what stands in the channel is from before
Theseus listened there, and is left alone.

A `/new` stands by itself until the next message has opened the conversation it asked for (META `discord.fresh.<place>`), so a restart
between the two does not take the old one up again.

A Discord *reply* that answers a card ("yes" as a reply to it) answers it whenever it was written: what each of the last 256 such
messages asks stands in META `discord.asked.<message>`, written before the card's post settles. The answers are made in the order they
were written. Where one person answered a question in two ways while Theseus was away ("yes", then "no"), neither
counts, nothing runs, and each is told so in a reply: the card is answered once more. A card with no such record (a kill just after Discord
took it, an older card) is known by its own buttons, when it asks for one approval.

## How it runs

- **In order.** While a channel is read, what comes live there waits behind it, for at most four seconds: a Discord that does not
  answer holds up nobody. The read is then tried again behind, until it succeeds. One that Discord refuses (no permission to read a
  channel's history) is said in health and tried at the next connection.
- **What belongs together is one turn.** What one person wrote one after another is one input, and the answer replies to the last
  message. A control, a reply, a bot's message and a message to a task go alone, as they do live. When a turn already runs, each joins it.
- **Who may speak** is asked where a live message is asked: the place's `users`, an @mention where one is wanted, the bots it
  lists and their limit.
- **A message run five minutes or more after it was written says so to the model**, in a line of its own under the words:
  `[Written at 2026-12-29 10:20, while Theseus was away; read at 2026-12-29 14:05.]`. "In ten minutes" meant another time.
- A watch for a reply is told of a missed message too, unless the message is older than the watch.

## The bound

Nothing older than a day is run, and at most the last 50 messages of a place, found in at most its last 500, others' talk
included. What is left out is said there, before the answer, once:

> I was away. I read the last 50 messages written here meanwhile, and not the 13 before them. Say again what still matters.

`discord.missed` in the ledger has the counts of each place that had any; each message's `discord.message.in` says `missed`.

## A cold start: hearing comes before the board

The work board (`push.rs`) is filled from the store with a few reads for each conversation. With nothing in memory that took 17 s on
the live server, and Discord was only connected after it, because the binding watches each place's session first and
`session.watch` waited for the board. It does not for the binding now
(`Push::ensure_behind`): what is committed from then on is on the board when it stands. A turn, its stream and its answer need no board.

What does need it waits for itself, and **what is not known yet is said to be not known yet, never to be empty or gone**:

- a command about the tasks, the routines, the watches or the agenda, and a press on the board, wait a good second for them and
  then say `I have just started and am still reading my tasks. Ask me again in a few seconds.`; a list of choices offers `Still
  reading my tasks: type again in a moment`; a routine's own buttons name it and wait for nothing;
- a reaction on a task's message waits, for two minutes at most;
- the pinned board stands as it was until the tasks, the routines and the reminders have been read;
- in a call the model is told that the board is not read yet;
- the answer to a question and a Stop are the daemon's to judge, and need no board.

A task's own thread runs again once the board stands; what its owner writes there before is read by it then. When the thread does
not come back though the task goes on (the conversation that started it is bound no more), he is told that his message is kept,
and where he is heard now.

## Buttons and commands

Discord keeps no press and no slash command for a bot that is away. After three seconds it tells the person itself, "This
interaction failed" under a button and "The application did not respond" for a command, and nothing has happened. The card
stands: its question is open in the store and its buttons name it, so the same press counts once Theseus is back.

## Tests

`crates/theseus-discord/src/tests_gateway/missed.rs`, each over a copy of the log as a kill leaves it: answered once and not after another
restart; together, in order, the live one last; a control once; a message whose turn had not begun; one a running turn took in; both
bounds; who may speak; a first start; a read that fails; RESUMED against READY; a card pressed after the restart.
