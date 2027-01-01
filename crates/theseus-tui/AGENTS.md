# theseus-tui

`theseus-tui`, the terminal UI: the board of every session with what needs you answered inline, and `chat/`, the inline conversation that
bare `theseus` opens. A client like the CLI, over the same socket: it links theseus-protocol and `theseus_client`, never the core.

Key modules: `run.rs` (the loop), `app.rs` (the state; no I/O), `board.rs`, `work.rs`, `ui.rs` (drawing; changes nothing), `styled.rs`, `term.rs`.
The chat's: `chat/state.rs`, `chat/events.rs`, `chat/keys.rs` (the one key map), `chat/commands.rs` (the one command registry), `chat/dock.rs`.

## Rules

- **The protocol is the only way in.** What needs you is each view's `attention`; an answer is `work.answer`, a stop `execution.stop`.
- **`app.rs` and `chat/state.rs` do no I/O**: they return requests, so a test drives them by hand.
- **Quiet by construction**: no timer but the deadlines the app asks for, at most 30 frames a second.
- **The position rule.** A view applies only if its position is greater than the last applied for its session, and the first
  snapshot after a connect is the truth: a daemon restarted on another store may have lower positions.
- **A paste is never keys** (`App::paste`): a pasted `q` would quit, and a pasted `y` answer the card.
- **A terminal mode goes in `term.rs`'s `enter` and `leave`, both**, and is put back on every way out, a panic's hook too.
- **The chat is append-only**: a finished line is written once into the scrollback. What moves is in the dock.
- **A reply and a tool call are worded in `chat/render_seam.rs` alone.**
- **`turn.submit` carries the session's last profile with `carried: true`**: without it the live profile takes the turn, another
  model without a word.
- **What you have seen is this machine's file, shared with the CLI** (`theseus_client::seen`), merged by the greatest position and
  replaced atomically. The look ("since you last looked") is the store's.
- **`theseus tui` passes its `--socket` first**, so one typed after it wins. There is no `--spawn`.

## Tests

- `cargo nextest run --workspace -E 'package(theseus-tui)'`. `src/tests.rs` runs the TUI over a scripted daemon on a `TestBackend`,
  `chat/tests.rs` on a `vt100` screen with goldens, `tests/chat_pty.rs` the real binary.
- Push a view, `settle`, then move `NOW`: a view taken after the clock moved is due a second later than the test expects.
- A live check runs it in tmux, at 80×24 and 160×48, over a scratch daemon. Never point it at the operator's socket.
- A change to `theseus_client` changes the TUI too.
