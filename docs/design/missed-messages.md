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
  channels that only carry what Theseus says (the task home, the announcements, an index card) are not read.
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

One thing is not mended: a Discord *reply* that answers a card ("yes" as a reply to it) is read as an answer only by the
process that posted the card, as before. Written while Theseus was away it is a message, and the card goes on waiting: the
buttons on it work.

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

## Buttons and commands

Discord keeps no press and no slash command for a bot that is away. After three seconds it tells the person itself, "This
interaction failed" under a button and "The application did not respond" for a command, and nothing has happened. The card
stands: its question is open in the store and its buttons name it, so the same press counts once Theseus is back.

## Tests

`crates/theseus-discord/src/tests_gateway/missed.rs`, each over a copy of the log as a kill leaves it: answered once and not after another
restart; together, in order, the live one last; a control once; a message whose turn had not begun; one a running turn took in; both
bounds; who may speak; a first start; a read that fails; RESUMED against READY; a card pressed after the restart.
