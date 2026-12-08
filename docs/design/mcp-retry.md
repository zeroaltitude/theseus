# A failed MCP server, retried slowly on its own (issue 81)

A server that crashes three times in ten minutes is parked `failed`. Until now it then waited for one signal, a restart
from a person (`theseus mcp restart <name>`, or the `mcp.restart` tool of issue 70). So a fix on the provider's side (an
HTTP 403 right after a good sign-in, once the provider corrected it) waited for someone to notice and type. The board now
also tries a parked server again on its own, slowly. Code: `crates/theseus-core/src/mcp/retry.rs` and the supervisor in
`mcp/mod.rs` (`tend`, `crashed`); tests `mcp/tests/retry.rs` and one through the core in `mcp/tests/restart.rs`.

## What happens

- **When.** After about 10 minutes in `failed`, then about 18, then about 27, which repeats. Each wait adds up to a tenth
  of itself, taken from the server's name and the try's number (no random source, so a test knows it), so servers parked
  together do not wake together. No wait is over 30 minutes. The intervals are constants: **no config key**, so no live
  config can fail to load over this (the retired `[mcp]` keys still fail it, and none is reused).
- **One attempt.** A retry is one start, not a new round of three. If it ends again the server is `failed` again at
  once, and the next wait is the longer one. The server's `last_error` is the retry's own reason.
- **Probation.** A retry that comes up is on probation until it has stayed up for the crash window (10 minutes): a crash
  before then parks it again at once (no 1 s and 5 s round) and the waits keep growing, so a server that comes up and
  falls over does not cost a connection every ten minutes. One that stayed up starts the waits again, and its crashes are
  forgotten; a crash after that is an ordinary one.
- **One at a time.** A start made for a retry holds the board's one retry permit until it ends, so two parked servers
  never open connections together, whatever their waits were.
- **A person wins.** A restart (`theseus mcp restart`, the tool) starts the server at once, forgets its crashes and begins
  the waits again, at any moment. A stopping daemon ends every wait.

## What it never does

- **A server that needs a sign-in** is not retried: that state is not a crash and nothing helps until a sign-in, which
  makes a restart. A server whose sign-in is lost during a retry goes the same way.
- **A disabled server** (`enabled = false`) is never tended, so never retried; the check is repeated at the retry.
- **A server the owner stopped on purpose** stays stopped: the only stop an owner has is `enabled = false` (a daemon stop
  ends the tending), and a retry only wakes a server that is `failed`.

## What the owner is told

- The **failure** is told once, as before: the narration (`mcp.failed`, whose text now says Theseus tries again by itself
  every 10 to 30 minutes), the note the attaching conversation reads, and the error a call to it gets.
- A **retry that fails again** says nothing but a log line: the failure notice stands.
- A **retry that comes up** is told once: a narrative line (`McpRetried`: "MCP server docs is back: it came up on its own,
  at its first retry, with 5 tools"; no row of its own, the start's `mcp.started` and `mcp.ready` are the record) and the
  conversation that attached it reads the "connected again" note a restart's coming up writes (`attached::tell_ready`).
- A server that came up and **fails again later** is told as a new failure, since the owner was told it was back; the
  waits having kept growing, that is at most once per wait.
- "A retry is available from chat" stays true: the notices, the `mcp.restart` tool's description and its result words
  still name the tool and `theseus mcp restart <name>`, and now add that the server is tried again on its own.

## Choices

The first wait is 10 minutes (the issue's floor), the cap 30 (its ceiling); 10, 18, 27 reach the cap's neighbourhood in
two steps and leave room for the spread. A retry does not forget the crashes until it has stayed up, so `theseus mcp`
keeps showing how many crashes the server has had.
