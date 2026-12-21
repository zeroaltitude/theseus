# Language servers as an outside resource (issue 143)

A language server is slow to become useful and quick once it is: 25 to 146 seconds and several gigabytes for
rust-analyzer on this repository, then milliseconds an answer. Theseus used to start its own, so each restart, each
memory guard and each self build paid that again, and the server was rarely there when a question came. Now a server is
a service of the machine's, and Theseus connects to it.

## The three parts

**1. The broker, `theseus-lspd`** (`crates/theseus-lspd`). A language server takes one client and one opening handshake
for its whole life, so something must hold it while Theseus restarts. One broker process holds one server for one
project root:

- it starts the server, does the handshake, and only then opens its socket (0600, in a directory of 0700): a missing
  socket means "not there";
- it takes one client at a time, answers its `initialize` from the one it did, and refuses a client that names another
  root; a second client gets one error;
- request ids and document versions are its own, so two clients in turn never meet in the server; when a client goes, its
  requests are cancelled and its open documents closed;
- it answers the server's own questions from its config file, client or none, and never passes a client's settings;
- it ends when the server ends, so the service manager starts the two again together.

Every setting is in one file per service, and the hash of what the server was started with is in its status.

**2. The connection** (`crates/theseus-core/src/lsp`). `[lsp.servers.<name>]` gives `extensions`, `root`, `connect` and
`mirrors`, and nothing about how a server runs. The first code tool or edit that needs a server connects; the connection
is kept; one that drops is made again once, at the next call. A server that is not there fails the call in one line, and
that answer is kept until Theseus restarts, so a missing service costs one try and not one a call. A server still loading
its project is asked anyway, and its answers say that they may be partial.

**3. The service** (`deploy/lsp`, [`docs/lsp-service.md`](../lsp-service.md)). A systemd user template unit, a config
file per server, a memory limit per instance, and a script that keeps the served checkout at main.

## The mirror rule

A self build's tree, or a working checkout, is a second checkout of what a server already serves, nearly all of it the
same files. One warm server answers for them all, under a rule that never lets it answer about text it has not read:

1. a **read-only** question about a file under a mirror is asked only if the file is **byte for byte the same** at the
   same relative path in the served checkout; if it is not, one line says so and the server is not asked;
2. it is asked about the served path. **Nothing of the mirror reaches the server**: no path, no text, no open or save;
3. each file the answer names is shown at the mirror's path **only if it is the same there too**; the rest are counted
   and named as changed in this checkout, for a grep;
4. the session's read rule is applied to the mirror's path, as to every file a server names;
5. a path is in a checkout only as it resolves, and is carried across only when it is made of plain names and lands
   exactly where it says: a `..` or a link that leads anywhere else is refused.

What the rule cannot give: a use written only in the mirror. Every mirrored answer says it came from the served checkout,
and `lsp.references`' text search runs over the mirror itself.

What needs the server to know this very text works only under a served root: `lsp.diagnostics`, renames, and the errors
after an edit. An edit in a mirror says once a session that no error reports come there. `code.replace` asks only where a
symbol is, so it works on a file that is still the same; after it, the file is not.

## What the end of confinement means

Theseus used to start servers under its light mask, with a memory cap, in a cgroup, and for a self build in the builder's
own confinement, because a language server runs the project's build scripts and macros. That code is gone, since the
daemon starts no server. In its place:

- **What runs is reviewed code.** A server's build scripts and macros run for the served root alone, and the service
  serves a checkout that only `deploy/lsp/served-checkout.sh` moves, to main. A tree a model writes in is a mirror: its
  build scripts and macros never run in a server, because none of it reaches one. A served root that people or agents
  edit has the risk of building it; the operator's page says so.
- **The limits are the unit's**: `MemoryMax=`, no new privileges, and the keys' and Theseus's own directories
  inaccessible (`theseus-lsp@.service`).
- **The server can read more than a session may.** So every file it names goes through the session's read rule in the
  daemon before a byte is read (`lsp/readable.rs`, unchanged). A hover's and a diagnostic's words are the server's own;
  they can quote any file the service may read under its unit.
- **Its socket is hidden from jobs.** A job that reached it could ask the server what the job itself may not read. The
  mask gives every job an empty runtime directory, and hides each configured address besides.
- **No call is judged as a program's start any more**, since none starts one: a code tool takes its own posture.

## Errors that come late

A pending report rides on the session's next result, whatever its tool, past that result's own cap. An edit of the same
file no longer throws it away: the newer edit's report takes its place when it comes with the edit, and otherwise the older one is
said, as one of an earlier text. A first edit on a server that is still loading waits, in the background, for as long as
the load takes (ten minutes at most). No edit waits for a check after a save unless the service's file names one.

## Left as it was

Every code tool's name and arguments, the read rule, the pointers on grep and read (they still ask only a server already
connected to), and `code.replace`'s judging.
