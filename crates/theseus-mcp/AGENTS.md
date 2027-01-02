# theseus-mcp

The Model Context Protocol, written by hand: the client the core's MCP board reads, a fake server, signing in (`oauth/`), and Theseus's own server (feature
`server`). Read by theseus-core and theseus-sim. Key modules: `client.rs`, `names.rs`, `types.rs`, `oauth/`, `server.rs`, `fake.rs`.

- **Two kinds of revision.** 2026-07-28 has no handshake and no session (`stateless.rs`, `client/era.rs`, `server/alone.rs`); the four before it have both.
  No rule of who may do what may hang on a session.
- **No core.** The board, the `Tool` contract, the gate and the store are the core's.
- **No sign-in value in words.** No error, log line or `Debug` of `oauth/` holds a token, a code, a verifier, a client secret or a response's body: a refusal is its
  status and a standard code. A server's own words may carry one, so a signed-in connection's errors are reduced (`Error::reduced`).
- **A call's outcome is unknown** after a timeout or a lost connection, never "not sent".
- **A stdio server is in its own process group**; a stop sends SIGTERM and never waits.
- **A wire name is at most 64 characters and unique on a board** (`names.rs`): two cut names would call one tool for the other.
- Tests: `tests/client.rs`, `tests/oauth.rs` (against a fake authorization server), `tests/server.rs`; of 2026-07-28: `tests/stateless.rs`, `tests/server_alone.rs`.
