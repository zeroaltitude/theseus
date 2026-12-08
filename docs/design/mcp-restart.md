# A failed MCP server, started again from the owner's chat (issue 70)

A server that crashes three times in ten minutes is parked `failed`, and (before issue 81, which added the slow retry in
`mcp-retry.md`) nothing woke it: the board waits on one signal, a restart (`McpBoard`'s `crashed`). `theseus mcp restart <name>` sent it, so the owner had to leave the chat,
open a terminal and type a command even when the cause was already fixed (the case that opened the issue: an HTTP 403
right after a good sign-in, the provider fixed its side, and the parked server never heard). An agent cannot run its own
command line, so there was no other way. The `mcp.restart` tool is that command's second door, and not a second road.
Code: `crates/theseus-core/src/mcp/restart.rs`; its tests are `mcp/tests/restart.rs`.

## What the owner says, and sees

- "The docs server is fixed, start it again." Theseus calls `mcp.restart` with `name`, the server as `theseus mcp`
  lists it. It asks nothing: it starts one connection and changes no setting. It has no posture of its own (no tool
  does): it takes its `[policy.tools]` line, else `[policy] enforcement`, which the shipped template sets to `notify`, so
  each restart is a notice (`tool.notified`) and nothing waits for a yes; the template names it
  (`# "mcp.restart" = "notify"`) and a stricter line makes it ask like any tool.
- The result says what the server was and what it is now, in the daemon's own words:
  - **ready**: "MCP server docs was failed; it was started again and is ready now, with 12 tools (up in 1.4 s)."
  - **ended again**: how, as the HTTP status and a standard code ("it refused the connection with HTTP 403
    (insufficient_scope)") or only that the connection did not come up, and that the board keeps trying by itself and
    parks the server again at a third crash in ten minutes. A restart will not help until the cause is fixed.
  - **needs a sign-in**: a restart is no help to a server that signs in and has no sign-in; the result says so and
    names what helps (the Sign in button, `mcp.sign_in_offer`, or `theseus mcp login`).
  - **still starting**: the wait ran out (see below); the server is going, and `theseus mcp` shows where it is.
- A server that is not configured, or is `enabled = false`, is refused in the words `theseus mcp restart` says them in.
- The failure notices say the retry is available from chat: the narration of a parked server, the note the conversation
  that attached it reads, and the error a call to it gets.

## One road, two doors

`McpBoard::restart_named` is the road: the `mcp.restart` method (`rpc/mcp.rs`, the CLI's and the cockpit's) and the
tool both call it, so a refusal is one text (`Refused::words`) and a restart is one act (`McpBoard::restart`: the
server's crashes forgotten, its connection started at once). A restart asked while a start is in flight takes effect
when that attempt ends, as it always did; the board does not cut a start short.

## Who may call it

The owner's own turn in a private place (a guild channel he bound private included), and nobody else's:

- **The settings' wall** (`config_change::wall`, as `look.*`, `mcp.attach` and `proc.sudo` keep it): a shared place,
  another participant's turn in a trusted channel, a task's session (a routine's run is one), the self loop, a job and a connected MCP client
  are refused, each in words that name the tool.
- **A message that came through an agent's process** (`peer_proc`), and a turn that continues it after an approval or a
  wait, is not his own word (as `mcp.attach` reads it); **another participant's turn** (a guest's, a bot's; issue 76) is
  not his either.
- A shared place is not offered the tool at all (`places`: a shared place gets the public tools and no other); a call
  made there anyway is declined by the place rule.
- No routine's grant names it (`routine::grant::NEVER`): a routine's run is a task's session, which the wall refuses.
- The tool is registered where an MCP server can exist: one is configured, or the settings are a file (which an attach
  by asking writes to). A daemon with neither carries no restart tool.

## What it says, and how it knows

`restarting` is no answer to "is it back?", so the call waits for what the start came to
(`McpBoard::restart_and_settle`), on the server's own change signal and tokio's clock:

- Each server counts, and never resets, how many times it came up (`ups`) and how many starts or connections ended
  without staying up (`downs`: a crash, or a wait for a sign-in). The call reads both before it asks and judges after:
  **up** is a new ready since; **ended** is a new end since. The counter says it and not the state that follows, for two
  reasons: a ready server still reads `ready` for a moment after the ask, until its old connection is gone, and a restart
  asked while a start was in flight leaves a permit the board takes the moment that attempt ends, so a server can pass
  `restarting` before anyone looks.
- **The bound** is the server's own `start_timeout_secs` and five seconds, never past 60: a start is cut at its own
  timeout, so the answer is normally the attempt's end. Only a server with a long timeout reaches the bound, and then
  the result says it is still starting rather than that it failed.
- **A stop ends it at once.** The wait is a task the owner's `/stop` reaches (`stops.track`, as `mcp.attach`'s trial is);
  the restart it asked for stands. A call a daemon restart cut short is run again as `unknown` and never twice
  (`restart::again`, as a request that was out is).
- **A server's own words are never repeated.** What it wrote when it refused is outside text and the model reads this
  result; the same rule the note to the conversation that attached a server keeps (`attached::failed_note`): the HTTP
  status and a standard code, or a JSON-RPC number, and nothing else. The owner reads the rest in `theseus mcp`.

## What is not here

- **A slow automatic retry** of a `failed` server (issue 70, line 2: every 10 to 30 minutes, so a fix on the provider's
  side needs nobody) and the classification of a 403 after a good sign-in (neither a crash nor a needs-sign-in case) are
  open; the board's backoff (1 s, 5 s, 30 s, failed at the third crash in ten minutes) is unchanged.
- A ledger row of its own: the call is a tool call with its gate notice (`tool.notified`, at `notify`), and the board's
  own rows (`mcp.started`, `mcp.ready`, `mcp.exited`, `mcp.failed`) say what the restart did.
- The tool is deferred, in a family of its own (`mcp-restart`), so it adds nothing to a first request's budget (every
  deferred tool shares one constant); the settings' family is held to a token bound and this is not a setting.
