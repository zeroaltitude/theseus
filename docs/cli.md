# The `theseus` command line

`theseus` is a thin client of the `theseusd` daemon. It speaks the protocol over the daemon's Unix socket (or, with
`--spawn`, over a `theseusd --stdio` it starts for one command), prints the reply on stdout and diagnostics on stderr,
and gives `--json` to machines. This page lists every command, grouped by the job it does; `theseus help` shows the everyday ones and `theseus help all` every one. The crate guide,
[`crates/theseus/AGENTS.md`](../crates/theseus/AGENTS.md), has the rules they are built by; [glossary.md](glossary.md) says what
the words mean.

## Getting help

- `theseus help` is the everyday screen: ask chat tui history watch status tasks answer stop agenda digest remind routine wake project thread places profile health init, then the global options and a quick start. `theseus help all` lists every command, hidden ones included, one line each; `theseus help COMMAND` is a command's page. Every other command still parses and runs, and has its `--help`.
- The pattern: everyday actions are top-level verbs (`ask`, `chat`, `answer`, `stop`, `cancel`, `remind`); everything else is a noun group with its verbs under it (`wake pause`, `model replay`, `persona voice`, `memory index`).
- `theseus <command> --help` gives that command's full help; `theseus <command> <subcommand> --help` goes one level down.
- Global options, before or after the command: `--socket PATH` (or `THESEUS_SOCKET`), `--spawn [BINARY]`, `--json`,
  `--no-stream`, `--plain`.
- Exit codes: 0 ok, 1 a server or provider error, 2 usage, 3 cannot connect. `ask` adds 5 spend limit, 6 waits for
  approval, 7 refused, 8 cut by a limit, 9 stopped. `wait` exits 4 when it times out.
- Ids: a session, task, wake, job or node is named by its whole id or by a unique end of it (four characters at least;
  six for a wake or a node).
- Writes that change what Theseus does for the owner (answers, undo of a tightening, clearing a content label, publish, your own
  instruction file, routines, projects) are refused inside a job, whose shell carries `THESEUS_SESSION`; the operator
  runs them from their own shell.

On a terminal, bare `theseus` (no argument) opens a conversation in this directory, the same as `theseus chat`.

## Talk to Theseus

- **`ask`**: send one prompt as one turn and print the reply; reads stdin when PROMPT is omitted or `-`.
  `theseus ask -s SESSION "and then?"`; `-P PROFILE`, `--attach FILE`, `--json`. Stdout has the reply alone: what the turn
  wrote before it called its tools (its planning) stays off it, and `--planning` puts it on stderr
  ([design/planning.md](design/planning.md)). The legacy `--thread`
  argument warns and is ignored: it does not route the message. Its status line says the total time, the first
  token and, from 8 output tokens on a stream that shows its writing, the output rate
  (`1190 ms (first token 190 ms) · 1,900 tok/s`; [design/output-speed.md](design/output-speed.md)).
- **`prompt`**: run an MCP server's prompt as a turn's input and print the reply, as `ask` does.
  `theseus prompt SERVER/PROMPT --arg name=Ada`; `theseus mcp` lists the prompts.
- **`chat`**: an inline conversation in this directory, new or SESSION's; runs `theseus-tui chat`.
  `theseus chat -c` continues this directory's last conversation, `-r` picks one.
- **`tui`**: the terminal UI: every session in one sidebar, what needs you answered inline. Runs `theseus-tui`: `x`/`X` clear done tasks and quiet sessions from its list (nothing is deleted), `C` shows them.
  `theseus tui`.
- **`init`**: a guided first setup on Discord: the bot's token as a reference, your name, a one-time code you send
  the bot in a direct message to bind you as the owner, then a config and a bindings file, checked. Runs `theseusd
  init` (`docs/setup.md`). On the everyday screen, last.
- **`watch`**: follow a session live (text, tool calls, confirmations, context decisions) whoever started the turn.
  `theseus watch SESSION`, `watch --all`, `watch --interactive`.

## What needs me, and what is running

- **`status`**: what needs you, what works and what failed, in one screen. `theseus status`; `--short` is one line for
  a prompt, `--watch` keeps it current.
- **`tasks`**: tasks, one line each under its conversation, with the command that answers one that asks and a footer of
  counts. `theseus tasks`; `--watch`, `--graph`, `--json`; `theseus tasks forecast` is how often tasks finished inside
  their forecast. To find a task later: `theseus tasks --ended [--since 7d|2026-10-15] [WORDS]` lists the ended ones,
  newest first, one line each with how it ended, when, what it spent and its report's first line; `theseus tasks WORDS`
  searches every task (title, brief and report line, all the words, any case). With nothing open, `theseus tasks` says
  how many ended today. `--show agents` (or `done`, `failed`, `dismissed`,
  `wont-do`) lists a drawer in place of what is shown now.
- **`task`**: start a task from your word with no model turn. `theseus task start "write the changelog" --in-time 2h`.
  `theseus task show ID` prints one task whole (its brief, plan, children, spend, times, its whole report, and the
  commands that act on it now); `theseus task pause ID` holds a running task at its next loop and `theseus task resume ID`
  lets it go on (yours alone, refused inside a job). `theseus task rehome ID HOME` sends its report to another
  conversation; `theseus task reschedule ID --at WHEN | --in-time SPAN` moves a deferred start;
  `theseus sessions model SESSION PROFILE|--off` holds a session's turns to a profile or lets the hold go (held, every turn runs on that profile at its own effort, and Jev moves none of them). `task` acts on one; `tasks` lists them.
- **`panel`**: one panel in one read-only view: its rounds, its roles in the order they run, what each waits for. `theseus panel ID`
  follows the role at work, in Rex or any terminal (`n` and `p` show another role, `l` follows again, `h` prints every review in
  full, `q` leaves); `--once`, or a pipe, prints it as it stands. ID stands at the end of the panel's heading in `theseus tasks`.
  `theseus dismiss ID` with it dismisses every failure in the panel as one.
- **`agenda`**: the future in one view: Now, Today, This week, Later, Recurring, Waiting on the world, Projects.
  `theseus agenda --watch`.
- **`digest`**: what finished, failed, was answered or woke since you last looked (an agent's answer is told as the agent's, not
  as yours). `theseus digest --since 2h`. A task that
  reported is named with its report's first line (up to five under one conversation, then the rest by title); a window
  too long to read whole says where it stopped.
- **`peek`**: a running job's last lines, once. `theseus peek JOB`.
- **`attach`**: follow a running job's output live until it ends; Ctrl-C detaches and the job goes on.
  `theseus attach JOB`.
- **`wait`**: block until a session needs you, settles or ends, then print its state and questions; the daemon owns the
  wait. `theseus wait SESSION --until blocked`; `wait --any`.
- **`budgets`**: where the money is: each open session's limit and its source, spent, reserved, held and available, each
  task's carve, and the totals. `theseus budgets`. `budgets reopen EXECUTION --limit DOLLARS` reopens work that ended at
  its limit; from your own private conversation, ask: a card shows both limits, and your press of Approve reopens it.
  `budgets settle CALL --usd DOLLARS` and `budgets forgive CALL` count a call whose spend is unknown; asked for there, a
  card shows what is held and what it will count as.
  `theseus budgets --by day|place|session|model|person|topic|part [--since T] [--until T] [--session S] [-n N]` reports what the
  sessions' turns cost in a window, grouped, from the daemon's one aggregation (`ledger.spend`), which the agent's
  `look.theseus spend` reads too: live spend only (an imported session has no cost recorded, never zero), and its total is
  the lifetime figure `budgets` lists. `--since`/`--until` alone group by day.
- **`sessions`**: list sessions with token totals, or open one to continue. `theseus sessions` lists what is shown now;
  `--show agents,quiet,done` lists drawers in its place, and `--all` every one ([now and the drawers](design/now-and-drawers.md)). `sessions --state` lists
  each session's execution instead (state, turns, outstanding actions, budget); `sessions explain ID` is one in full;
  `sessions open`, `retire`, `reopen`, `nudge`. (There is no `recompile`: every turn's request is built afresh.) The agent
  reads a page of the list with `look.theseus` `sessions` (twenty, `before` for the older).

## Answering what waits

- **`answer`**: answer any question waiting for you with one of its own options: a call, a spend limit (approve
  resets its spend to $0), a task change, an extension, a reminder; the turn it resumes is followed (`--no-wait`
  returns once the answer is recorded). With no id, it lists everything waiting. `theseus answer 7f3a approve --note "ok"`;
  `theseus answer 7f3a decline`; `theseus answer` alone lists. The daemon reads who runs it: from your own terminal it is
  your answer; from a process with no terminal, or under an agent (`[policy] agent_processes`), it is recorded and shown as
  that agent's (`answered by an agent (claude)`), and a question that spends money or changes AWS (a spend limit, an
  `aws.*` change) is refused: those wait for your terminal or the DM's card. So is a typed GitHub act's card (issue 92).
  Its `approve_grant` (`theseus answer ID approve_grant`) approves the call and allows that conversation's GitHub acts
  on the same repository's pull requests by the same author for 8 hours; only your own press counts, never an agent's
  process (`docs/design/github-acts.md`).
- **`dismiss`**: dismiss a failed task: it stops needing you on every surface and its record stays.
  `theseus dismiss ID`.
- **`retry`**: try a failed task again: a new task from the same brief under the same parent, with no more budget than
  the failed one had; the failed one is dismissed. `theseus retry ID`.

## Stopping something

- **`stop`**: halt what a session is doing (its running turn, its jobs, what waits on you), as Discord's `/stop` does.
  The conversation goes on. `theseus stop SESSION`; `--all` also cancels the tasks under it.
- **`cancel`**: cancel a pending wake so nothing fires, or stop a task and its jobs, by what the id names (`wake cancel ID` is the same for a wake).
  `theseus cancel ID`.
- **`shutdown`**: ask the daemon to stop cleanly (removes its socket). `theseus shutdown`.

## Wakes and reminders

A wake is a turn scheduled for a time; a reminder is a wake that posts a note.

- **`wake`**: pending wakes, soonest first, and the verbs on one. `theseus wake` (or `wake list [--session S]`); `wake pause ID [--until WHEN]`, `wake resume ID`, `wake snooze ID [WHEN]`, `wake cancel ID`.
- **`remind`**: a reminder with no model turn: WHEN and what to say. `theseus remind "fri 9:00" "send the invoice"`;
  `--every`, `--days`, `--until`, `--session`.
- A reminder that fired is answered with `theseus answer ID done` or `theseus answer ID snooze [WHEN]` (10 minutes by default); `wake snooze ID [WHEN]` moves a pending wake.
- **`watch-for`**: wait on the world with no model: a command, URL or file checked on a timer until a condition holds,
  then you are told. `theseus watch-for add "PR merged" --run 'gh pr view 123 --json state -q .state' --until 'equals MERGED'`;
  `watch-for rm ID`.
- **`routine`**: recurring work, each run a fresh task with its own budget. `theseus routine add "mon 08:00" "weekly review"`;
  `routine runs|pause|resume|run|update|rm`.

## Inspecting a turn

- **`history`**: a session's transcript: messages, tool calls with their gate decisions, results, anything waiting.
  `theseus history [SESSION]`; a cited handle (`m:a1b2c3`) shows that message whole. With `--when`, `--from`, `--to`,
  `--label`, `--words` or `--place` it searches instead, one line an exchange from every place unless `--place` names
  one, the lines the model's history tool reads: `theseus history --when "last week" --label personal`. A page that
  has more prints the command that reads on (`--before`). `--label` with a category's id or name
  (`--label person:ada`, `--label topic:reefs`; `theseus ontology categories` lists them) prints what is filed
  under it, newest first: the sessions that hold it, imported ones too, and for a person the exchanges they
  opened; an unknown id names the nearest. `--notes AGENT` (`"*"` for every one) lists the agents' own notes, newest
  first, alone or with a span or `--words`. `--raw TEXT` searches the stored past word for word, with no summary and
  no ranking (issue 110): any case, every match newest first, over messages, replies, whole call inputs and results
  (`--thinking` adds the readable reasoning), the same search as the model's `context.history` `raw`; each match's
  `raw:<turn>` opens that exchange whole with `--open raw:<turn>`. The design: [design/history-raw.md](design/history-raw.md).
- **`why`**: what a turn's model was shown and why each piece was there: the model and why routing chose it, each
  block of the compiled context, each recalled note, what was left out, the gate's posture per tool.
  `theseus why [TURN]`.
- **`why --short`**: how full the context is: the last compiled request against the model's window, a line per kind of
  part. It is the short form of `why`. `theseus why --short [SESSION]`.
- **`census`**: what the next request holds, counted part by part down to each tool. `theseus census --place cli`;
  `--exact` asks the provider's token counter.
- **`open`**: open a turn in the cockpit's inspector (flame graph, each loop's request and thinking, each tool call).
  `theseus open turn [TURN]`.
- **`inspect`**: which vault secrets a turn's requests carried, by name, per loop, with the model, and whether each was
  substituted before the request left (`[privacy] redact_outbound`). `theseus inspect [SESSION] [TURN]`.
- **`view`**: what a turn was shown and why, from its view record: the point of view, each slot's pieces by id with
  their kinds, forms, tokens and reasons, what was left out and why, and the totals. `--text` adds each piece's
  text, `--tally` the counts by slot and reason. Sources must still be readable; old seals do not hide them.
  The current view read does not require an owner-in-person check. `theseus view show TURN [--text] [--tally]`.
- **`reach`**: where a node went: the compilations that held it and its copies in other sessions. `theseus reach NODE`.
- **`fork`**: a new session from any moment of another, by reference; the original is never written to.
  `theseus fork NODE`.
- **`rewind`**: put the files Theseus's own edit tools changed, and the conversation, back to before one of your
  messages. `theseus rewind --to NODE`.
- **`undo`**: the calls `undo.v1` held for losing something that nothing holds a copy of, and your word that the
  original was right. `theseus undo list`; `theseus undo allow ID` lets that call run as it was first proposed
  (yours alone, refused inside a job). Saying "run the original" in the conversation does the same thing.
- **`config`**: the changes made to Theseus's own settings on your word: who asked, who approved, and each setting
  before and after. `theseus config history`. A change, and the undo of one, are asked of Theseus in a conversation and
  answered on a card; this only reads (yours alone, refused inside a job). `theseus config show [ID]` prints the whole
  text, before and after, of a change waiting for your yes: a prompt file's, or a setting too long for its card.
- **`identity`**: who this Theseus is to another server: its two public keys and their fingerprint, in groups to read out.
  `--prove NONCE` has it sign your own random word with both ([identity.md](design/identity.md)).
- **`partner`**: other Theseus servers, paired with this one ([partners.md](design/partners.md)). `theseus partner connect HOST:PORT` asks one,
  `theseus partner wait` shows one that asks here (`[server] listen` says where); both owners see one code and say yes, the one that was asked
  first. `theseus partner` lists them, `ask NAME "..."` asks one something, `address NAME HOST:PORT` changes where it is tried, `end NAME` ends it.
- **`own-file`**: your own instruction file, the state directory's `AGENTS.md`. Theseus carries the version you last
  accepted; a different file on disk is named, not read. `theseus own-file` shows what is accepted, what is on disk, and
  the change; `theseus own-file accept` shows the same and asks you, at your terminal, to accept what is on disk (yours
  alone, refused inside a job; with no terminal it accepts nothing). The first start with no accepted version accepts
  what is on disk, once, and says so; `theseusd check` says it beforehand. The context files your settings name
  (`[context] files`) are held the same way: `theseus own-file --file PATH` and `theseus own-file accept --file PATH`
  show and accept one of them, the first start that names a file accepts it once, and a change you asked Theseus to
  make and said yes to is accepted by that yes. Away from the terminal, tell Theseus in your DM that the file is
  accepted: he puts the text on disk on a card there, and your Approve, or your reply "yes" to that card, accepts it.
- **`ledger`**: recent ledger rows (every turn, loop, provider call, state change, error). `theseus ledger -n 20 -k provider.call`;
  `--since T` and `--until T` (an age like `2h`, a time of day, or an RFC 3339 time) read a window, with `-n` the newest N of it;
  `ledger verify`, `ledger head`; `ledger exchanges` sums the exchange ledger's rows of private turns (counts only),
  `ledger rebuild-exchanges [--dry-run]` writes the exchanges of older turns from their nodes; `ledger ladder <place> [--dry-run]
  [--cap-usd N]` builds a place's one-line summaries and fold nodes from its history (a dry run counts and prices);
  `ledger gists [PLACE] [--lines 50] [--nodes 10] [--seed N]` prints those summaries and first-level fold nodes beside
  their writer's material rebuilt today (not a copy of what it was given; an item from an older writer, or with
  sources gone, says so), a sheet for you to mark (yours alone; it stores nothing and calls no model; at most 500
  summaries and 100 nodes). A sample is drawn from the summaries and nodes that exist, from every place when none is
  named: it can include exchanges opened by a guest or by an agent's process, and lines from before a `/new`.
- **`postmortem`**: an incident's timeline from the ledger, as markdown. `theseus postmortem --since 6h`.
- **`mode`**: a conversation's mode, as Shift+Tab sets it: `ask`, `edits`, `plan` or `auto`; with no MODE, say the
  current one. `theseus mode plan`.

## Tools and policy

- **`tools`**: the toollets: class, backend, what policy does with each, calls so far. `theseus tools`.
- **`policy`**: "should have asked": make a tool ask first, undo it, or list every tool's posture and what set it.
  `theseus policy tighten proc.run`; `policy explain`.
- **`content`**: what the content check found in the items of a conversation: `injection` (the item seems to steer the
  assistant), `secret`, `confidential` and `personal` (what it shows). Nothing is held or refused for a label. `theseus
  content SESSION` lists the labelled items, each with its source; `theseus content clear NODE FLAG` clears one label
  when the check was wrong, and is yours alone to run.
- **`mcp`**: the MCP servers the config attaches: state, tools, postures. `theseus mcp`; `mcp restart NAME` (the same
  restart is the `mcp.restart` tool in your own private conversation, for a server parked `failed`, so a fixed cause needs
  no terminal: `docs/design/mcp-restart.md`; a `failed` server is also tried again on its own every 10 to 30 minutes,
  one start at a time: `docs/design/mcp-retry.md`);
  `mcp login NAME [--manual]` signs in to a server that signs in in a browser (its table has `oauth`; its address is
  `https`): it prints the host you sign in at, and every place of its endpoints not its issuer's own (then you type
  `yes` at the terminal), then the address to open, waits for the redirect on 127.0.0.1 (or takes the whole address
  the browser was sent to, pasted), and ends with the tools found. The daemon keeps the sign-in in a private file
  inside its store and renews it; `mcp logout NAME` forgets it, revoked at the server when it offers that, and says
  so when the file could not be removed. A server whose sign-in is refused for good shows `needs sign-in` and is not
  retried until you sign in again. `login` and `logout` are admitted from the CLI's surface and from your own press
  of a Sign in or Sign out button in a private place on Discord (issue 59; `docs/discord.md`), and from nowhere else;
  the CLI refuses them inside a Theseus job, and L1 hides the socket from a sandboxed job, but a process at L0 that
  reaches the socket is not stopped.
- **`extend`**: extensions: proposals with their state and frozen digest, and the loaded ones. `theseus extend list`;
  `extend revoke NAME`.
- **`aws`**: Theseus's AWS account: `bootstrap` plans its first stacks read-only and applies them on your yes. `confirm-alerts` confirms the alerts subscription with the token from SNS's email, never printed or kept; it is also admitted from your own press of Confirm alerts in a private place on Discord (issue 59; `docs/discord.md`), and `bootstrap` from the CLI alone.
- **`google`**: Google Workspace: `auth` is the one-time consent (run it from your own shell), `status` shows the account, the scopes granted and the tools on, `revoke` ends the grant. `auth` and `revoke` are also admitted from your own press of Connect Google or Revoke Google in a private place on Discord (issue 59; `docs/discord.md`); `status` is the CLI's alone.
  `theseus aws bootstrap`. The copy of Theseus in that account: [back-up-and-restore.md](back-up-and-restore.md).

## Models

- **`profile`**: model profiles: list, switch the live one, release the switch, or see every pin and let go of yours. `theseus profile use glm`, `theseus profile release`, `theseus profile pins`, `theseus profile unpin [--all]`. When routing acts, a `use` is also your pin (Jev is not asked the model); `release` ends it and Jev chooses again. `pins` counts every task and session Jev is not asked about: sessions and tasks held to a profile, tasks you started with `--profile` (on any turn, running or asleep), and tasks Theseus made on a fixed model of its own choosing (a child task, a check, a reviewer, a routine's run, a retry), each named by who made it. `unpin` is `release` and more (it also reads the count before and after); `--all` lets go of every held session and task and of every task you started on a profile (it writes the brief's mark, so a running task is not cancelled), and names the tasks Theseus made without touching them. Routing's own moves are not pins.
- **`model`**: models and what they cost, one group:
  - `model catalog`: the model catalog: context windows, output limits, prices per million tokens.
    `theseus model catalog`.
  - `model replay`: a past turn: rebuild its first request byte for byte and send it to another profile.
    `theseus model replay SESSION TURN -P sonnet`.
- **`judge`**: Jev's judgments: the recent ones with pack, session, answers and cost. `theseus judge log`;
  `judge show ID`.
- **`packs`**: the ladder: each Jev pack's rung, share and why, its rollback rules and last rows.
  `theseus packs`; `packs promote|rollback`.

## Persona, owner and your rules

- **`persona`**: the persona as data: every persona, its voice, files and places. `theseus persona`;
  `persona add|soul|set|retire|default|edit|import|history`.
- **`persona voice`**: the voice a call speaks in; `persona voice audition` makes the greeting in several voices. `theseus persona voice`.
- **`persona rate`**: rate the latest message Theseus sent unprompted. `theseus persona rate up`.
- **`standing`**: the history of your standing records, each with how it ended. They are retired: a rule for every conversation is a
  line of your own instruction file (`theseus own-file`), which you ask Theseus for in words. `theseus standing`.
- **`grants`**: the groups of similar calls and the GitHub act grants you allowed, standing now, each with its id,
  its conversation, what it allows and the time left. `theseus grants`; `theseus grants end ID` ends one at once
  (refused inside a job). A restart ends them all (issue 98, `docs/design/call-groups.md`). From your own private
  conversation, ask: a card names the grant, and your press of Approve ends it.
- **`told`**: undo an act Theseus did without asking, from its note. `theseus told undo POST` (the note's
  full post id) is what the note's "Undo:" line names when the act has no command of its own; it goes
  through the same door as the note's Undo button. Yours alone, refused inside a job.
- **`owner`**: your own second proof, a code from an authenticator app, asked for by the changes that matter most.
  `theseus owner proof enroll` pairs the app (once, in your own terminal); `owner proof status` says whether one is
  paired and which places a good code still covers; `owner proof reset` takes a code and removes the pairing;
  `owner proof lock` ends every open window; and `theseus answer ID approve --code 123456` answers a change that needs it.
  Yours alone: refused inside a job. See `docs/design/owner-proof.md`.
- **`vault`**: keep a new secret in the vault, typed where only you see it (issue 26). `theseus vault keep` answers the card Theseus put to you
  (the only one waiting, or `<id>`): the value is typed at a hidden prompt of your own terminal, with a code from your authenticator app when one
  is needed, and goes to the daemon alone, which writes it with its own account, reads it back and says where it is by name. With `--vault`,
  `--item` and `--field` it keeps one with no card: the way to replace an item Theseus's own settings read (always a fresh code). It asks the
  daemon first which cards wait and says, when none does, why (none asked, expired, declined, answered); it says before any prompt when no
  authenticator app is enrolled or the vault account may not write in the vault; it ends with one line, kept or not kept, and its exit status
  agrees. Refused inside a Theseus job, with a pipe or a redirected standard error, and by the daemon from every surface but your own terminal;
  every run leaves a `vault.keep` row (`theseus ledger -k vault.keep`). Never paste a secret into chat.
- **`card`**: the owner card, proposed from imported history; each proposal is a question to keep, edit or decline.
  `theseus card`; `card propose|keep|edit|decline|done`. A kept one is a line of your own instruction file, which your answer
  accepts; `card keep ID --scope surface:terminal` has the line say where it holds.

## Memory

- **`memory index`**: how far the index tender has read the store, and a search over what was said, run and read.
  `theseus memory index search "port 7433"`; `memory index status`, `memory index rebuild`.
- **`memory`**: recall: `memory search QUERY` runs recall's pipeline writing nothing; `memory recalled SESSION` shows what
  each turn would have recalled; `memory label`. `theseus memory recalled SESSION`.
- **`ontology`**: the kinds of context, the categories with their guidance, and sessions' memberships; people.
  `theseus ontology categories`. The agent reads one person's whole record (role facts, guidance, handles, the sessions
  that hold them, Jev's proposals with the evidence lines) through `look.theseus` `person`, by name or id, in the owner's
  private place; `theseus history --label person:ID` reads what is filed under them.
- **`import`**: bring past history in as imported sessions (closed and private): OpenClaw, Claude Code, Codex.
  `theseus import claude-code`; `import list`, `import erase --tag TAG`.
  `theseus import notes DIR` lists an agent's notes directory and writes nothing; `--write` writes the notes, from your
  own terminal only. The folders `[import.notes.folders]` names come in by themselves with the nightly `theseus import
  sync`, and the files of a persona carried over from one of them are brought up to date with it. The night after, the judge says which notes are worth keeping at hand.
- **`retract`**: mark one node wrong: recall never serves it again. `theseus retract NODE`.

## Threads, places and projects

- **`thread`**: retired on 2026-11-22. No command reads the stored thread records, which are kept; creation,
  routing, sealing and moving are gone too. Messages run in their place's conversation. The old
  `thread import --vestige PATH` alias now points to `theseus import vestige PATH`.
- **`places`**: each place Theseus speaks in, and its class (private or shared). `theseus places`.
- **`publish`**: put one item (a node, a file, or `--text`) into a place's conversation as your message.
  `theseus publish --to '#general' --text "hello"`.
- **`project`**: long-term work with a goal and dated milestones (also `projects`). `theseus project new "Launch"
  --milestone "ship@fri"`; `project show`; `project attached [SESSION]` says which project each private
  conversation files its work under, and `project attach SESSION PROJECT` and `project detach SESSION` change it, from your
  own terminal alone (future work only: tasks already started and weekly reviews stay as they are); `project trust|untrust [PATH]` and
  `project trusted` grant, take back and list a repository's own AGENTS.md and CLAUDE.md (yours to give, not from a job).
  The same three are Discord slash commands, `/project trust|untrust|trusted`: see [discord.md](discord.md).
  What is on: `project today [--days 7]` puts your calendar beside your tasks, with what Theseus does about each. The drawers of
  finished work that `theseus tasks` shows under what is now are those you keep open: `theseus tasks --keep done,failed`, or
  `none`; it holds on the web and on Discord too.
  Your own tasks: `project inbox` lists those in no project; `project task add "Buy salt"` writes one down there (`--to
  PROJECT`, `--due fri`); `project task done|wont-do|reopen|edit|move ID` and `project edit ID` change them. Each says what it
  did and prints `project undo ID`, which takes it back. `project changed` lists what Theseus changed since you looked.
  Whose move it is: `project task do ID` has Theseus do it (`--budget 5`, `--say "the key is under the mat"`; it shows
  first what the run is told), `project task mine ID` keeps it for you, and `pause` and `resume` hold it and let it go.
  What Theseus does about one of yours: `project task remind ID [--at "sat 9:00"]` (without a time, at its date), `project
  task look ID` (it looks into it: it only reads, for $0.50 at most, and what it found is on the task) and `project task
  keep ID` (just kept: nothing is said of it). What you mention in a conversation as something to do is written down for you
  by itself, and you are asked once what to do about it; `project changed` shows that too. After three equal answers for a
  kind of thing it is done without asking: `project assumes` lists what is assumed, and `project assumes KIND
  ask|keep|look`, or `KIND remind --time weekend`, changes it.
  `project task add` takes `--mine` or `--theseus`; with neither you are asked whose it is. A date starts Theseus's and
  reminds you of yours. `theseus tasks` says of each how it stands.
  `project task edit ID` also takes `--priority first|normal|later|none`, `--start` (not before), `--after-task ID` (what it
  waits for), `--notes` and `--link "NAME=ADDRESS"`; `project task order ID --before|--after ID` puts it in your own order,
  and `project task links ID` says how its links stand where they live (a GitHub issue or pull request is asked then).
  What comes next: `project next`, `project open` and `project late` (`--in PROJECT|inbox`, `--all`), in one order: yours,
  then priority, then dates. `project week PROJECT [--days N]` says what the last days of a project came to: what moved, what
  did not, what it cost, what comes next.
  `project take PROJECT --budget 20 [--at-once 2]` has Theseus take a project's next task by itself, one after another, for
  so much in all; it shows the tasks first and asks. `project take PROJECT --off` ends it.
  `project new --review "mon 08:00"` posts the project's week to you by itself, every week. It is written from the records
  and costs nothing.
  `project item add PROJECT TITLE`, `project item close ITEM` and `project item list PROJECT [--all]` keep a project's
  own list of items (yours, not from a job; `/project item` in Discord).
  `project close PROJECT [--wont-do] [--open inbox|wont-do] [--reason TEXT] [--yes]` ends a project as done (or given up):
  it shows what ends, asks where the open tasks go (the Inbox, or they won't be done; the project's end is not theirs) and
  then once, and stops its weekly review and its reminders. It is yours (not from a job), and never while a task carries
  part of the project; a conversation that filed its work there files it nowhere from then on; an undo opens it again without its review. `project show` lists the tasks involved in a
  project (started from a conversation attached to it, under it, holding a step of it, or a run of its review), those
  still going first, then the newest, the newest 50 with a count of the rest.
- **`herdr`**: the herdr terminal workspace manager: `herdr sync` gives each session that needs you or is working a
  pane; `herdr up`, `answer`, `main`, `setup`. See [herdr.md](herdr.md).
- **`lsp`**: language servers, for questions about your code: `lsp setup` finds the ones on this machine, shows what it would set up,
  sized to its memory, and does it on your yes; `--remove` takes it away; `lsp update` brings their program up to this Theseus's.
  Runs `theseus-lspd`. See [lsp-service.md](lsp-service.md).
- **`rex`**: Rex, the terminal multiplexer: `rex setup` prints Theseus's `[rex]` settings and Rex's init.lua keys to
  paste; `--config INIT_LUA` lists what it lacks. It reads only. The watch and the `rex_*` tools are the daemon's.
  See [rex.md](rex.md).

## Daemon and admin

- **`defcon`**: DEFCON, the Theseus-wide alert (4 normal, 3 Watch, 2 Guarded, 1 Locked; lower is worse; a notice
  only, which closes nothing). `theseus defcon` prints the level, who read it, its meaning and risks, the open signals
  and the newest steps; `defcon history` the steps alone; `defcon ack [SIGNAL]` acknowledges one open hard signal, or
  every one with no id (it clears the display, and that is all; soft signals stay open, and it says how many);
  `defcon ack --reset` closes the soft ones too, back to 4 (normal): all that DEFCON has read, so a signal it has not read yet
  stays open; `defcon lock` is your Lock (DEFCON 1 until you
  acknowledge it). `ack` and `lock` are yours alone, refused inside a job. See [defcon.md](defcon.md).
- **`health`**: server health: version, live profile, providers, sessions, turns, errors, token totals. `theseus health`.
  Its `secrets` line also says the daemon's own vault reads today (`vault today: 9 runs of op, 14 entries read (automatic
  reads stay within 2000 a day)`), when the next try of a failing entry is, and, when the retries stopped at the day's
  ceiling, why and when they start again (after midnight, or when Theseus is next started).
- **`hosts`**: the work hosts the config lists (issue 87; `docs/design/work-hosts.md`). `theseus hosts` lists them,
  with each one's pinned key and last probe; `theseus hosts probe [NAME]` probes one or all (the runner's `probe`
  alone: its reach, headroom and caps); `theseus hosts install NAME`, run in your own terminal with your own access
  to the host, copies the runner there, places Theseus's public key in the login's `authorized_keys` with the forced
  command, prints the host key's fingerprint for `host_key`, and probes. No job is sent to a host yet.
- **`learned`**: what Theseus changed about itself by learning (judging packs, extensions, corrected routings), each with its undo.
- **`rpc`**: send a raw JSON-RPC request. `theseus rpc health`.
- **`help`**: print the command list or a command's help. `theseus help ask`.
