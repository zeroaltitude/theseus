# A turn's planning, under "Show planning" (issue 153)

The owner, 2026-12-22: "I want the planning in the replies but with "show planning" the same way we do "show steps" as a
collapsible message part under a button".

A model writes a line or two before it calls its tools: "Let me look at the config first." That is the turn's **planning**.
It is worth following while the turn runs, and in the way of the answer once the answer is there. This note says how it is
told apart from the reply, and what each surface does with it.

## The rule

`theseus_protocol::planning`, one function over the turn's typed parts. It never reads the words.

**A loop's text is planning when the loop called a tool and a later loop of the turn has text.** So:

- a turn that called nothing has no planning;
- a turn's last words are always its reply, whatever came after them: an answer given before a late tool call is never
  hidden (a test runs the rule over every turn of up to four loops);
- a loop that called nothing is an answer, though the owner's next message made the turn go on after it.

Two kinds of words stay in sight though their loop called a tool: the first words after a person's message that joined the
turn while it worked (they answer that person), and the words beside `owner_ask` (they introduce the question). Words that
answer a harness nudge go to no place at all (theseus-emqbm), so they are no planning either.

The core decides once, at the turn's end (`TurnRunner::planned`), and says it in three places: the turn's result (`planned`:
the loops, and `reply`, the output without them), the reply's post (`planning`: the loops) and the `turn.ended` row (the same).
A turn that was stopped or failed has no reply to fold under, so nothing of it folds. `model.answered` says at once whether a
loop's words are planning if the turn goes on to write more (`plans`), so a client knows what they are before the tools run.

A conversation read back folds what its turns' own ends said, never a guess from the messages. Each turn that had planning
keeps its loops under `planning.<turn id>`, and `session.history` lists the page's (`planning`), wherever the page is cut and
in a fork too; the cockpit reads the turn's row first, so the time machine shows a turn as it was. So a turn that runs still,
failed, was stopped, or ended before this was built shows every word. The store's format is unchanged: a new meta key and two
optional JSON keys.

## Discord

The fold's message (issue 56, `<turn>:fold`) has a second button: **Show steps** and **Show planning**, one message for
both, one of the two open at a time, each in pages. The closed line counts the notes:
`-# 6 steps: 4 reads, 2 commands · 2 planning notes`. The code is the fold's own (`render/fold.rs`, `runtime/fold.rs`,
`render/refold.rs`); a press's id is `fold:p:<page>:<turn>`.

While the turn runs, its planning streams into messages as before. The reply's post then, in this order
(`courier/planning.rs`):

1. asks the place for the fold with its planning, and writes it;
2. writes the reply without the planning;
3. deletes the messages the planning was streamed to, and settles.

A restart between two steps sends the post again, and each step is done again over what is there, so planning is always
either in its own message or behind a button (a message that became the fold has a row of its own that says so). When the fold cannot be made or Discord refuses it, the reply is written with
its planning, as before. With no steps to show, the planning's first message becomes the fold where it stands, since a new
message would come out under the reply.

The words behind the button must stay reachable, so a press no longer depends on the turns a place holds in memory (8) or on
the lane's map: an older turn's fold is found by the message's own row in the ledger, and its turn is read back alone from its
session's nodes, a conversation before a `/new` included (its `turn.ended` row, looked for from when the turn's id says it
began). It is then held as the newest turns are, until the place's next turn starts.

A place that says `steps = "open"` keeps its planning where it was written. A task's own post or channel has no reply's post
(its words are live progress, and its report goes to the place that started it), so its planning stays in sight there.

## The web UI

A finished turn's planning messages show **Show planning** in place of their words; one press opens or closes the turn's. The
message's model, cost and calls stay in sight.

## The terminal

- **`theseus ask`** puts the reply alone on stdout; `--planning` puts the planning on stderr as it is written. A loop's words
  can only be known for planning once it calls a tool. On a pipe they wait for that, so a reply is printed a loop at a time. On
  a terminal they are drawn as they come, and planning is taken off the screen again when its tools are called, with one line on
  stderr in its place. `--no-stream` prints `planned.reply`, and `--json` has both.
- **`theseus chat`** prints into the terminal's own scrollback, where a printed line can be neither opened nor closed. So
  planning is one dim row where it was written: whole when it fits, else its beginning and `/planning`, which prints the last
  turn's planning whole. If the turn ends without writing anything after it, the words are printed as the reply they were. There
  is no fold to close and no new screen: what was printed stays printed.
- **`theseus tui`** draws its own pane, so it folds: a finished turn's planning is `▸ planning: 2 lines · v shows it`, and `v`
  shows or folds every turn's.
- `theseus watch` and `theseus history` show every word: they are the live stream and the record.
