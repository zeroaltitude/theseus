# Theseus and Rex: the operator's guide

[Rex](https://www.superlogical.com/rex) is a terminal multiplexer: a server that keeps sessions running, with
clients on a Mac, a phone and Windows, and a command line that opens panes, types into them and reads their
screens. Theseus works with it both ways:

- **Theseus reports to Rex** (since build 232): the CLI and the TUI send the Program Status Protocol (OSC 7501), so
  a Theseus conversation shows as working, blocked or done on a Rex tab. See [program-status.md](program-status.md).
- **Theseus uses Rex** (issue 83): it watches your Rex servers for a pane whose program is stuck and tells you,
  and it has typed tools to list, read, open and answer panes, every act on your own press unless your own
  `notify` line tells it instead. This guide is that half.

Nothing here is on until you name a server. With no `[rex.servers]`, nothing is watched, the `rex_*` tools are
not offered, and the daemon never runs the `rex` program.

## Set it up

```sh
theseus rex setup                                   # the lines to paste: Theseus's [rex] settings and Rex's init.lua keys
theseus rex setup --server /path/to/server.sock     # the same, naming another server
theseus rex setup --config ~/.config/rex/init.lua   # what your init.lua lacks, read only
```

`setup` reads and prints. It never writes a file and never reaches a Rex server. Its first part goes in
Theseus's settings (`/etc/theseus/theseus.toml`, or `~/.theseus/theseus.toml`):

```toml
[rex]
program = "~/.local/bin/rex"          # optional; default: `rex` on the daemon's PATH (a user service's PATH may not hold ~/.local/bin)

[rex.servers.local]                   # the name is yours: lower case letters, digits, `-` and `_`
server = "/run/user/1000/rex/server.sock"   # what `rex --server` takes: a socket, a host's label, an address
watch = true                          # tell me of a stuck pane (the default); false keeps the tools alone
```

`[rex]` is a sensitive table: a change Theseus proposes to it takes a card, as `[sandbox]` does. A daemon reads it
at its start.

Its second part goes in Rex's `init.lua`: three keys that open a tab running Theseus. Rex has no prefix key, so
herdr's `prefix+` is `ctrl+alt+` here.

| key | does |
|---|---|
| `ctrl+alt+a` | the answer card for the question that has waited longest (`theseus herdr answer --oldest`) |
| `ctrl+alt+t` | the terminal UI (`theseus tui`) |
| `ctrl+alt+m` | the main conversation (`theseus chat`) |

The other herdr keys (next, stop, new, inspect, pause) work on the focused pane's own tokens, which only herdr's
plugin has, so Rex does not bind them. `rex config check` validates the result.

## The watch: a stuck pane, told once

For each server with `watch`, the daemon follows `rex events --all --json` once it serves. When a program in a
pane reports `blocked` (a permission, a question, a sign-in: the agents that speak OSC 7501 do), you get one
notice in your DM, where your approvals go:

> Rex (local): the pane "agent" in session "tide" (block:…) is blocked (question); fakeagent says: "Proceed?".
> rex_read shows its screen; rex_type or rex_key answers it, on your press.

and one more when it clears: its program reports another state, clears its report or ends, the pane closes, or
the session ends.

- **Once.** What was told is kept in the store (`rex.told.<server>` in META), in the same frame as the notice, so a
  restart tells nothing twice. A report seen again, or a new message while the pane is still blocked, is not told
  again. A pane blocked again after it cleared is told again.
- **What is blocked now.** At every connect the daemon lists the server with one Lua script (`rex do -e`): what is
  blocked now is told, and what cleared while the daemon was away is told cleared. The listing gives each pane's
  label and its session's, which the notice names beside the pane's id. It reads no screen.
- **A server that is not there** (stopped, restarted, not started yet) ends the stream; the daemon tries again
  after 2 s, doubling to a minute. The daemon never starts a Rex server: every call carries `--autostart=false`.
- **The program's message is its own words**: one line, every secret Theseus knows scrubbed out, cut at 200
  characters, in quotes.

## The tools

All five are yours alone, in your own private place (your DM, the terminal, the web UI, a channel you made private;
your own turn there, never a guest's or a bot's), and never a job's, a task's, a routine's, the self loop's or a
connected client's; a message that came through an agent's process is refused too. A shared place is not offered
them. They are deferred: ask for them in your own words, and `tools_find` loads the `rex` family.

| tool | does | asks |
|---|---|---|
| `rex_list` | each session of a server, its panes with their labels and ids, and what each pane's program reports | as any read |
| `rex_read` | a pane's screen: its last lines (60 by default, at most 400), cut to its newest 32,768 characters, scrubbed, and marked outside text | as any read |
| `rex_open` | a new pane running a command, `argv` (no shell) or `command` (a line in `sh`), placed by `placement`: `new_session` (a new session named `label`), `window` (a new window in `session`), or `split` (beside the pane `pane`, by its block id, on the side `direction`: `right`, `left`, `above`, `below`) | every call, unless your line says `notify` |
| `rex_type` | text typed into a pane, and Enter after it with `enter` | every call, unless your line says `notify` |
| `rex_key` | keys pressed in a pane, in Rex's syntax: `enter`, `escape`, `ctrl+c`, `up`, `y` | every call, unless your line says `notify` |

- **Every act asks, on your own press, by default.** `rex_open`, `rex_type` and `rex_key` take `approve` after
  every layer of the gate: no posture, grant, mode, routine, standing record, allow list or judgment lowers it.
  One press runs one call. Only your own press answers the card (your DM, your terminal or the web UI; never an
  agent's process, never a channel, never a yes in words). The one thing that changes it is your own line for
  the act in `[policy.tools]`, below.
- **The card shows exactly what is sent**: the text with every character a surface would not show written out
  (`\n` for a line break, `\u{1b}` for an escape), the pane by its id and the names a listing last saw for it, and
  the server by its name and address.
- **A pane is named by its id** (`block:…`, from `rex_list`), never by a label, so the pane on the card is the pane
  that is typed into.
- **Where `rex_open` puts its pane** (issue 138). With no `placement`, a call that names a `session` opens a new
  window there (`rex run --session`), and one that names none opens a new session (`rex new`), as before. A
  `split` opens beside a pane named by its block id (`rex run --split <side> --block <pane>`), in that pane's
  session, and takes no `session`. The card says where in words: "a new session “work”", "a new window in session
  “tide”", "a new pane split to the right of the pane “agent” in session “tide” (block:…)". A window with no
  session, a split with no pane, a pane that is not a block id, and a side other than the four are refused
  before any card. A server is one `[rex.servers]` names, by its name; with one named, it is the default.
- **Reads** follow the place rule and your policy as any read does: no card at the default posture.

## Told instead of asked: your own `notify` line (issue 138)

A Rex pane runs as you, outside the sandbox, and a model steered by something it read could type anything there.
So the default is the card on every call. If you want an act to run without the card, say so per tool:

```toml
[policy.tools]
"rex.open" = "notify"
"rex.type" = "notify"
"rex.key" = "notify"
```

- **What a line may say.** `approve` (the same as no line: every call asks) or `notify`. `open` would run with
  no notice and is refused when the settings load; so is any other value. `[policy] enforcement` never applies
  to these three: with no line they ask at any enforcement.
- **Only your line is read.** The gate reads the line from the settings the daemon started with, after every
  other layer, and ignores what those layers decided: a grant, a routine, a mode, a standing record, an allow
  list or a judgment cannot make an act told, and a "should have asked" tightening of the tool (`theseus policy
  tighten rex.type`) makes it ask again. `[policy]` is a sensitive table: a change Theseus proposes to it takes
  your card.
- **Told at once, in the same place.** A told act runs without a card, and you are told before `rex` runs, in
  the place its card would have gone (your DM, or the private channel): a notice that starts "Done without
  asking, as your `[policy.tools] "rex.type" = "notify"` says" and then gives the card's own words: the exact
  text with every unseen character written out, the command shell-quoted, the pane by its id with the names a
  listing saw, the server by its name and address, and where a new pane goes. Each line is quoted, with every
  mark Discord would act on broken (no mention, no code block, no spoiler, no masked link). The gate's own
  `notify` notice goes out too, as for any tool at `notify`: the tool line's "notified" mark on Discord, the
  CLI's `! notified:` line, and a `tool.notified` ledger row naming your line.
- **In your terminal and the web UI** (a conversation with no place of its own), the same card words, resolved
  (the pane's listed names, the server's name and address), are told before `rex` runs as a notice of their own:
  a `policy.notified` with `by: rex` whose summary is the card's words, and its `tool.notified` row, written in
  the store before `rex` is called. The chat (`theseus`) prints it as "! rex.type runs without asking, as your
  `[policy.tools] "rex.type" = "notify"` says:", then every line of the words whole (spaces kept, a long line
  wrapped with `↪`, never cut), then "should have asked: theseus policy tighten rex.type --call ...". `theseus
  ask` / `watch` and the board's pane print it as a second `! notified:` line, its words on the lines under it.
  The web UI shows the row (the activity river and the session deck give it one line; the ledger explorer and
  the call's inspector give it whole). The gate's shorter notice comes first, as for any tool.
- **If the notice cannot be written, or where it goes cannot be read** (an unreadable outbox is never taken for
  "no place"), the act is refused and nothing is sent.
- **The floor: it asks anyway, whatever your line says,** while
  1. the conversation carries the **injection label** (something in it was judged an attempt to steer
     Theseus) and you have not removed it;
  2. the conversation holds **outside text with no content verdict**: a tool's result, a page, a search,
     another person's message or a report (never your own words, never Theseus's replies) whose content check
     failed, was refused (the day's judge budget), could not be built, read the text only in part (too long),
     or ran in shadow; or that has **no verdict at all**, whatever newer items say: still queued or being
     judged, a check a restart lost, text that arrived while content judgment was off (or with no judge), or
     text from before items kept their verdicts (issue 44). A newer verdict never speaks for an older item.
     So an act right after `rex_read` or `rex_list` usually asks until Jev's verdict on that screen lands. A
     conversation that holds outside text from before verdicts were recorded, or any item whose check was lost,
     asks for **every** act, for good: nothing asks Jev again about an item it never answered (its queue is
     in memory, a restart drops it, and no sweep re-offers unjudged items), so such a conversation never clears
     itself. Start a new conversation for told acts: a new one is clean. The same holds for a conversation where
     a check ever failed;
  3. the notice would not fit one message (1,900 characters as Discord counts them): the card shows long
     words whole, in parts.

  The card then says why it asks ("the owner's ... line tells instead of asking, but not now: ..."). The floor
  is asked again where the act runs; if it holds by then, nothing is sent and the next call asks.
- **Who may call them does not change.** The refusals run before the posture: your own turn, in a private
  place, never a job, a task, a routine's run, the self loop, a connected client or a message through an
  agent's process. Grants and routines still cannot hold these acts, and the miner never proposes them.
- **The record.** A told act leaves what an approved one leaves (its call, its result, the gate's decision,
  now `notify` with your line as its setting), a `tool.notified` row, and the notice's post. It leaves no
  card and no press.

## The only way in

A multiplexer's control socket lets whoever holds it type into your panes. The light mask every shell command runs
under hides Rex's runtime directory (`$XDG_RUNTIME_DIR/rex`), herdr's directory and socket, tmux's and screen's
(`sandbox::multiplexers`), and the directory of every socket `[rex.servers]` names, covered whole: a job sees no
socket there, not even one a server makes after the job started, and cannot type into your panes around these
tools. The tools run `rex` from the daemon itself, outside the mask.

- The mask covers what exists when a job starts, so the daemon makes a named socket's directory (yours alone, 0700)
  when it starts, if it is not there yet. If it cannot (it logs `rex: a socket's directory could not be made`), a
  Rex server running as you could not make it either, so no socket can appear there.
- A socket directly in a directory others share (`/tmp`, `/run`, your runtime or home directory itself) is refused
  by the settings: its directory cannot be covered whole. Give it a directory of its own, as Rex's own
  `rex/server.sock` is.

## How it is built

- `crates/theseus-core/src/rex.rs`: the module's map, the `rex` call (its options, its time limit and its cap), the
  Lua listing, and the board of pane names. `rex/events.rs` reads the event lines; `rex/watch.rs` is the watch;
  `rex/tools.rs` the tools; `rex/told.rs` an act told on your `notify` line, and its floor (applied in
  `toolrun/reversible.rs` after `asks`, and again where the act runs, `toolrun/owner_runs.rs`). The settings:
  `config/rex.rs`.
- `crates/theseus/src/multiplexer.rs`: what herdr's adapter and Rex's share, the key table and the setup helper's
  shape. `rex_setup.rs` is Rex's helper; herdr's is `herdr_setup.rs`.
- Tests: `rex/tests.rs` (the events, the watch's once-and-cleared rule, the notice, the listing, the call's
  options, the settings, the cards, the placements), `tests_rex.rs` (the tools through the whole core with a
  stand-in `rex`: the cards, the placements' commands, a told act and its notice, the floor, the refusals under
  a `notify` line),
  `term/tests_mask.rs` (a named socket is out of a terminal's reach), and the CLI's `rex_setup.rs` and
  `multiplexer.rs`.
