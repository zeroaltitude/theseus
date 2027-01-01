# theseus (the CLI)

`theseus`: a thin client of `theseusd` for shells and pipelines, over the daemon's Unix socket or a spawned `theseusd --stdio`. Its
library, `theseus_client`, is shared with the terminal UI. `docs/cli.md` says what each command does.

Key modules: `main.rs` (the arguments; a shared file), `cmd.rs` (a function a subcommand, or a file of its own beside it), `client.rs` (the
connection, `OPERATORS`), `render.rs` and `render/` (what a terminal shows), `resolve.rs` (ids), `names.rs` (what a session is called).

## Rules

- **The protocol is the only way in.** The CLI computes nothing the daemon owns, and waits by `session.wait`, never a poll. It links
  theseus-protocol and nothing else of Theseus, and no ratatui.
- **Built for shells**: the reply on stdout, diagnostics on stderr, `--json` for machines. Exit codes: 0 ok, 1 a server or provider
  error, 2 usage, 3 cannot connect, 4 a wait that timed out. Scripts read them.
- **A pipe, `NO_COLOR`, `TERM=dumb` and `--plain` print the text as it came**, with no escape.
- **A verb of the owner's joins `client::OPERATORS`**, so a job's shell is refused before anything is sent. It is a light guard: the
  core judges too.
- **Inside a job, `ask` and its kin send `THESEUS_SESSION` as `opened_from`**, or a session an agent opened reads as his.
- **An id is resolved by `resolve.rs` alone, a session named by `names.rs` alone** (a task's title before its label): a second rule
  names another session.
- **What a command displayed is recorded after its output** (`shown.rs`), and never fails the command.
- **A move keeps the bytes**: a refactor ends with every golden and every `--help` page identical.
- **A new command is hidden unless it is everyday** (`help_cmd.rs`), and gets its row in `docs/cli.md`.
- **Raw text of an import is never in a file**: the exporter's output is a pipe.

## Tests and traps

- `tests/golden.rs`: `THESEUS_GOLDEN=write cargo nextest run --workspace -E 'package(theseus)'` rewrites them; read the diff.
- A theseusd test runs the `theseus` beside its binary, which `-p theseusd` does not rebuild: build `-p theseus` first.
- A change to `client` or `render` changes the terminal UI too.
- `main` reads exit 3 from the error's text, which the library writes: `tests/connect.rs` holds the two together.
- `ask`'s summary line can start with an escape, so `grep '^…'` never matches. Wait on the process's pid.
