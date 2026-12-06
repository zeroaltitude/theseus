# Theseus in a terminal that reads the Program Status Protocol

The Program Status Protocol is an open terminal escape sequence, OSC 7501, by which a program tells its terminal
whether it is idle, working, waiting on the user, finished or failed, and why. A terminal that reads it shows that on
the program's tab, in a session picker, or on a phone, so you can see at a glance which Theseus conversation needs
you. Theseus's command line and its terminal UI send it. Nothing here needs setup: a terminal that does not read the
sequence ignores it, and Theseus sends it only where a terminal could show it.

## What Theseus sends, and when

Every report carries `app=theseus`. A report replaces its record whole, and Theseus sends one only when a record
changes, never the same one twice in a row.

### The conversation (the root record)

| state | sent when | the message |
| --- | --- | --- |
| `idle` | a screen you sit at starts and nothing runs; and when you interrupt (Esc in the chat, which stops the turn; a turn that ends `stopped`, which the daemon tells as a result or as a failure of class `stopped`); and when a spend limit you declined leaves nothing to run | none |
| `working` | a turn runs | the call in flight, in words (`Read README.md`, `Edit tides.py`), else `thinking` |
| `blocked`, kind `permission` | an approval waits: a call, a spend limit, a change to Theseus's own settings | the card's one line (`Theseus wants to run cargo test`) |
| `blocked`, kind `question` | the model's own question to you waits | the question |
| `done` | a turn ends | the reply's first line that says anything |
| `error` | a turn fails; or ends refused, or cut short by a limit | why, in the daemon's own words, or the words `theseus ask` exits with |
| `clear` | a screen leaves (the chat, an interactive watch) | none |

A screen that opens a conversation already under way, or reads it again after lost events (`theseus chat -c`, an
interactive watch at its start and when its daemon comes back), is told how it stands: `working` if a turn runs,
`blocked` on the cards that wait, and a card answered elsewhere meanwhile is gone from the read.

With two cards waiting, the one asked first shows, and the turn goes on only when none waits. A turn that parked on a
card, or on a spend limit, ends `blocked` on it. `theseus ask` leaves its last state in place when it exits: its
`done` is the point of it. It never clears.

### Running work (the child records)

One record for each running task and each running job under the conversation, from the same work board the chat and
the interactive watch already hold:

- `id=tasks/<id>` and `id=jobs/<id>`: the daemon's id without its `exe_` or `act_` prefix, at most 32 characters;
- `working`, with the task's title or the job's command as the title, and a `progress` (0 to 100) when the task's
  plan has steps: steps done of steps in all;
- a task that asks you is `blocked` on its own record (kind `question` for the model's own question, `permission`
  for the rest), with the question as its message, and the conversation's root is `blocked` with it: the root says
  who asks and what (`Paint log: write regatta/paint-log.md (37 B)`);
- `clear` when the work ends, is cancelled, fails or is paused.

Queued and waiting work counts as running. A one-shot `theseus ask` has no work board, so it reports its root alone.

## Where it is sent, and where it is not

Nothing is sent where a terminal cannot show it, by the rule the command line already uses for any escape: the
stream must be a terminal (never a pipe or a file), `NO_COLOR` unset or empty, `TERM` not `dumb`, and no `--plain`.
`--json` sends none where its stdout carries the JSON (`ask`, `answer`, the interactive watch); `theseus chat` is a screen and ignores it. The chat reports only where its stdout is a terminal. Inside tmux each report is wrapped in tmux's passthrough, as
`theseus status --tab` writes its own sequence; tmux drops it unless you turned passthrough on.

| it reports | it does not |
| --- | --- |
| `theseus ask`, `theseus prompt`, `theseus answer` (and the turn it follows), on stdout, in order with the reply | `theseus watch SESSION`, which only follows a session |
| `theseus chat` (the terminal UI's chat, bare `theseus`), wherever it draws colour | the board, `theseus tui`: it is many conversations, not one |
| `theseus chat --plain` and `theseus watch --interactive`, the line-mode conversation | `theseus status --watch`, which has its own tab progress (`--tab`) |

## The protocol's rules, and how Theseus keeps them

- `title` and `msg` are standard base64 of one line of UTF-8 with no control character. Theseus turns whitespace and
  control characters, a newline among them, into one space, drops the characters that reorder what is drawn around
  them (bidirectional marks and overrides), and cuts a message at 2,048 bytes decoded and a title at 192, marking the
  cut with `…` (which counts in the limit). A text with nothing left sets no key.
- `kind` goes on `blocked` alone, `progress` on `working` and `blocked` alone, and a `clear` carries no title or message:
  the encoder leaves out a key its state does not take.
- A whole sequence is under 4,096 bytes; the longest Theseus can build is about 3,100.
- A terminal holds at most 256 records for a program. The root takes one, so Theseus sends at most 255 children; the
  rest wait unreported, and one that ends frees its place for the next.
- A sequence ends with BEL, as the repository's other terminal sequences do. Feature detection (`OSC 7501 ; ? ST`) is
  optional in the protocol, and Theseus does not ask.
- Leaving clears the root, and a `clear` takes every record under it. A client that is killed leaves its last report.

## Seeing it

A pipe prints none, so use a terminal: `script -qc 'theseus ask "hello"' /tmp/ask.out; cat -v /tmp/ask.out | grep 7501`
shows each report, `^[]7501;state=working:app=theseus:msg=dGhpbmtpbmc=^G` and the rest. `title` and `msg` are base64.

## Where it lives

`crates/theseus/src/program_status/` (the library `theseus_client`, which the terminal UI shares): `wire.rs` is a
report as bytes and the rules above, `records.rs` what each record last said and the cap, `status.rs` the
conversation's state from the daemon's events and the work board's views, and `mod.rs` the sink (where reports go)
and the reporter a client holds. The command line feeds it from `print.rs` (the printer) and `interactive.rs`, the
terminal UI from `chat/run.rs`. The tests pin every report's exact bytes: `program_status/tests_*.rs`, the printer's
own, `crates/theseus/tests/program_status_cli.rs` (the real binary on a pseudo-terminal, on a pipe, under `NO_COLOR`,
`TERM=dumb`, `--plain` and `--json`, and inside tmux) and `chat/tests_program_status.rs`.
