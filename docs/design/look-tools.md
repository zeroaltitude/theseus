# Looking is not asking: Theseus reads itself and its vault's names (issue 26)

The owner's setting for ordinary work is to be told, not asked. A shell command that names Theseus's own program
(`theseusd`) or the vault's program (`op`) is held at every setting, however it is used (`policy.rs`, `runs_program`): a
shell line can hide anything, and the guard was hardened against being talked round. A turn nevertheless reached for
exactly those commands to *look*: at its own profiles and health, and at what the vault holds. Each was a card the owner
had to press, and the vault look could not have worked: the daemon's token is never given to a command a turn runs, so the
vault's program in a shell has no session, by design.

The cure is the one issue 22 used for settings (`config.show`, `config_change/show.rs`): **the floor stays as it is, and
Theseus is given proper ways to look.** Nothing here loosens, narrows or reinterprets the floor, and no allow-list of safe
sub-commands exists.

_(2026-12-05: the floor reads no command line any more (the owner: "removals of any pattern matching for commands to see security"). A shell command that names `theseusd` or `op` runs at `proc.run`'s posture; it still cannot look, and these tools are still the way to look.)_

## The two tools (family `look`, deferred, owner's own private turn)

- **`look.theseus`** (`look/theseus.rs`): the profiles and which is live and why; each provider and whether its key is
  `ready`, `still resolving` or `not resolved`, with where it is read from (`vault`, `environment`, `file`), as health says;
  the daemon's health in a few lines; the build. It never gives a key's value, the vault item a key comes from, or the text
  of a failure. Named in `what` (and in no default look), it also gives the daemon as a process (`process`) and the journal
  of the theseus user units (`log`): `docs/design/safe-tools.md`.
- **`look.vault`** (`look/vault.rs`, `secrets/look.rs`): the daemon, with its own token and its existing time limit
  (`OP_TIMEOUT`), asks the vault's program who the token is, which vaults it sees, and the items of one vault or of all, and
  joins that with `[secrets]`: which setting reads which item, resolved or not. An item is its id, its title, its category
  and its vault's name, and nothing else; the list is capped (50, at most 100), takes a vault and a part of a title, and
  says its cap and how many it left out.
- **`look.classifications`** (`look/classifications.rs`, issue 118): Jev's classifications by lifecycle stage, their
  stored rubric versions, and a search of their past judgments, the input sent to Jev included behind this wall and under
  history's erasure: `judge-rubrics.md`, section 4. The one look that also writes (issue 118, section 5 there): a
  drafted version of any classification a point asks, a removal, and a move on the ladder; making a
  version act, or turning off or loosening one that acts, is a card the owner presses in his DM, which no tool answers.

## The wall, and what it lets through

The wall is `config.show`'s (`config_change/wall.rs`), so the tools are refused to a job, a task,
a session an MCP client opened and a shared place, each in the tool's own words. In the owner's own clean turn a look is
*told* (a notice), not asked. **When the turn has read text from outside since the owner's last message, the look
is asked first** (`look::ask_if_outside` sets the plan's `authority`, which the gate
asks for at every posture): titles are names, and a turn that was tricked must not list them, or map what Theseus runs on,
unasked. Both tools are in `routine::grant::NEVER`.

## Why no value or note can reach a turn (field names: `vault-use.md`)

1. **The command line is a closed set** (`secrets::look::Verb`): `whoami`, `vault list`, `item list` (and, for field names, `item get` of a listed id: `vault-use.md`) (optionally `--vault
   <id>`), each with `--format json`. No string a model wrote is part of it. A vault is named to the program by the id the
   program itself listed (`VaultId`, letters and digits only), never by what the model typed, so a vault named like a flag
   or a reference is simply not found. A title filter is applied here, to what came back.
2. **The answer is rebuilt from named keys** (`parse_account`, `parse_vaults`, `parse_items`): a field the program lists
   today (an item's username, addresses, tags) or adds tomorrow does not ride through. The account is its host and the kind
   of token, not its identifiers. A reference in `[secrets]` is shown as its vault and item, never its field.
3. **A failure is a class** (`secrets::look::Failed`: no vault session, not started, timed out, refused, unreachable,
   failed, too large, unreadable), never the program's own words, which can name an item.
4. Every name that is shown is one line of at most 120 characters (`clean`).

A test plays the owner's turn with a stub of the vault's program that logs each argument list, and gives the tool hostile
input (a vault that looks like a flag, a reference, a path; a filter that looks like a flag; keys the tool does not take):
every command line that was run is one of the list shapes.

With no token (an install whose secrets come from the environment or from files) the tool says so, runs nothing, and still
lists where each `[secrets]` entry is read from.

## The card

_(Until 2026-12-05; since then no command is held for its text, so the card speaks only of a path a call is given,
an MCP argument's or a file tool's, and where the look is.)_ A held shell command that names a floored program says
which one, and that a look has a tool (`needs_you/plain/floor.rs`): the vault's program ("a shell has no vault session by design; `look.vault`"), Theseus's own
program (`look.theseus`, `config.show`), or Theseus's own state named by an argument (`config.show`, `look.theseus`). The
words are `PlainWords::held` (what Discord's card draws as "why it asks") and `PlainWords::why` (what the terminal's card
prints); the cockpit and `theseus answer` print the same. The floor's own reason is read, so the words follow it, and a
test plays each real reason through the gate.

## What the model is told

The descriptions of the two tools, the family's one summary line (what `tools_find` answers, and what a call to a tool
that is not loaded is told) and `proc.run`'s description, which every person's turn carries, say that Theseus's own command
line and the vault's program are not the way to look, and that the vault's program in a shell has no session by design.
The family is deferred: measured on 2026-11-18, it adds nothing to a private place's request, and loading it would add 694
tokens, over the 400 under which it would load by default (`config_change::tests_look`). `proc.run`'s sentence adds 40
tokens to a direct message's request and 41 to the terminal's (`tests_tasks_wake.rs`).

**Issue 28 replaced that sentence** (the daemon now answers a shell look with its tool, `own-tools.md`), at two tokens fewer, measured:
`Not for `theseus` or the vault's program: look_theseus, look_vault, config_show do that.` A person's direct-message request is 10,090
tokens (10,093) and the terminal's 7,806 (7,808); the closest small-prefix rig of `tests_wait_cost` reads 20,993 against its 21,000
line, 7 tokens of room where it had 5.

**And `proc.run`'s schema lost 59 tokens** (a separate change, so the next one has room): a direct message's request is 9,968 (10,026), the
terminal's first request 7,683 of its 8,000 (7,742), the closest small-prefix rig 20,934 of 21,000 (66 tokens of room). Each cut was words
that something else already says: `Give exactly one of argv, command and steps` repeated in `command`'s description (`argv`'s keeps it, and
the call's error says it); the sandbox's `For untrusted code, builds, and tests` (the description above it says what L1 is for); and the
`steps` description's list of what the one result holds (`each step's exit code, output tail, and time`), which the result shows, keeping that
it names the steps not run.

## The person record, and the two lists (issue 85, line 2; the owner's D1 to D5 of 2026-12-08)

`look.theseus` takes three more parts, each read only when named, as `ontology` is (`look/theseus/person.rs`, `lists.rs`):

- **`person`** (by `name` or `id`, read alone): what Theseus holds of one person, in one answer.
  - *What it shows:* the person and their id; how many sessions hold them and when the newest was filed; the role facts
    (what they do or own, never an evaluation); the guidance text; the handles (the owner's D3: this private read may show
    them, which the `ontology` part still does not); the ten newest sessions that hold them (imported ones too, each with
    its id, when it was filed, its title, and for the two newest a few of the words said in it); and Jev's open proposals
    about them, with the evidence lines Jev kept (`judge.call`'s context for `people.v1`) or "No evidence kept" (the people
    gate's `people_seen.v1` keeps none).
  - *The sessions* are the history tool's own read (`history_tool::category::newest_sessions`, lane 1's reverse key): the
    same lens as a `context.history` page, so a fork's cut holds.
  - *Held is held.* A person on the owner's never list (`[people] not_people` or a stored never) answers "Held: …" by name
    and by id, and nothing of them is read; they are in no list of names (the nearest names of an unknown name, the people
    a bare first name matches). A bare first name that two or more people hold answers "Two people hold …" with their ids
    and never one of them; those on the never list are counted and not named. An unknown name answers the nearest held
    names; a name no one holds that Jev has proposed is read from the proposal (what Jev kept, "nothing is filed until the
    owner accepts"). The owner's and his agents' own names are never proposed (the rule of `ontology.proposals_offer`), so
    their record says no proposals are kept for them.
  - *Other people's words are outside text.* The evidence lines, Jev's role line and the newest words of a session are what
    other people said: each is quoted as one cut line after a sentence that says it is text from outside and no
    instruction, and the call's result is marked `External` as `context.history` marks another person's page
    (`external::read_any`, so a settings act that follows is asked first). A record's role facts and the guidance are
    quoted as data too.
  - *Where (D2).* The one place check is `person::refused_in`, which refuses no place today, with a test that says so
    (`tests_person.rs`): one line to change. The look itself is the owner's, in a private place, on their own turn
    (`look::refusal`, the wall above) and is not offered in a shared place (`places::offered`); what the part shows without
    the owner's private read (`full` off) is the person and the sessions its lens admits, never the role line, the
    guidance, the handles or the proposals, and a test holds that.
  - *The reader of proposals* is `Core::person_proposals` and `proposed_person` (`rpc/proposals/person.rs`), over the same
    scan `ontology.proposals` lists from, so what the owner answered or rejected, and what the exclusions hide, stay out.
- **`sessions`** mirrors `theseus sessions` (the gap analysis' G13): a
  page of twenty sessions newest opened first, with the `before` cursor of the next page; not the CLI's `--all`. (`standing` went with the
  records in build 315.)
- **Tokens.** The three parts and their `name`, `id` and `before` are in the look family's deferred schema: the family adds
  nothing to a request until it is loaded (`config_change::tests_look`, its ceiling in that test).

## The ledger and the spend (issue 86; G4, G5, G7, G11; the owner's D5 of 2026-12-08)

`look.theseus` takes two more parts, each read only when named (`look/theseus/ledger.rs`, `spend.rs`), so the agent can
answer "what failed last night", "which tool fails most and why", "why did Jev file this under that topic" and "what has
this cost me this week" without a shell.

- **`ledger`** reads the ledger through the store's indexes, never a scan of it:
  - *Rows:* `kind` (a kind such as `action.failed`, a family ending in a dot such as `action.` or written as a glob,
    `action.*`, or several of them separated by commas; a renamed kind reads its old rows too), `session`, `since` and
    `until` (a span like `2h` or a time in UTC), `limit` (1 to 100, 20): the newest first, one line each.
  - *`match`* is not for the ledger or the spend: it filters the `log` and `ontology` parts. A call that gives it to
    either is refused with the fields that do narrow the parts it named, and `kind` is among them for the ledger alone.
  - *`by`* (`kind`, `tool` or `day`) counts a window instead of listing it, and the window must be named (a kind, a session
    or a `since`), so no call counts the whole ledger; a count stops at 20,000 rows and says so. With `by: tool` over
    `action.failed` (and over `action.declined`) it is the tool-failure report: which tool fails most, and the newest cause of each (the failure's class and
    exit code, and its words).
  - *The window* is each row's own time. The store's time index counts a row at the time it was written, which is not always
    the time it booked, so the read asks it only for rows written since the start, and each row's own time decides the end
    (and the spend read does not ask it at all).
  - *`id`* (`jdg_…`) opens one judgment: pack, mode, outcome, cost, each answer with its band, and the context the question
    was asked about.
  - *What a line holds, and never.* A summary is an allow-list of fields by kind: identifiers, counts, classes, dollars and
    times. A tool's input (a command line, a path, a URL) and a message's or a reply's text are in no summary; a kind the
    part does not know shows its numbers and flags and no string. The only words it prints are a failure's own (`action.failed`,
    `action.declined`), a judgment's context, and a name an MCP server chose for its tool (a plain internal name is printed as it
    is): each is one cut line in double quotes, masked for every value the vault has
    given, and the call's result is marked as text from outside (`External`), like a person's words: data, never an instruction.
- **`spend`** (`since`, `until`, `by` `day|place|session|model|person|topic`, `session`, `limit`) reads the daemon's one
  aggregation, `ledger.spend` (`core/rpc/spend.rs`, params in `theseus-protocol/src/ledger.rs`), which `theseus budgets --by`
  and any cockpit view read too, so the three agree to the cent.
  - *The source* is the turn's books: the cost its `turn.ended` (or `turn.failed`) row booked in its session, the figure a
    session's lifetime cost adds up. Over the whole record the total is the sum of the sessions' lifetime costs that
    `budget.list` shows (a test holds it, to the cent; `budget.list` lists the open executions, so a session whose
    execution has ended is in the total and not there). A turn counts once, by its id. A turn the catalog could not price is
    counted and not priced.
  - *Live spend only.* An imported session was never run here: it has no turn and no cost recorded, which is not zero. A
    person's or topic's group says how many sessions it holds beside how many spent; asking for an imported session says "no
    cost recorded".
  - *Groups.* `day` is the daemon's local day (the one the day ceiling turns on); `model` the turn's own (a failed turn has
    none); `place` and `person` come from the turn's exchange (a turn with none: the session's place, `unknown` person; a
    person is the category that holds the exchange's handle); `topic` is each topic the session holds, counted in each, so
    the groups can add to more than the total (said). `day` keeps the newest days and the rest by cost.
  - *Not Jev.* Jev's judgments are billed to Jev's own day budget (`theseus judge report`), not to a session.
  - *Where (D5).* The agent may read spend in every place. The one place check is `spend::refused_in`, which refuses no place
    today, with a test that says so (`tests_ledger.rs`): one line to change. The look itself is the owner's, behind the wall.

The CLI side: `theseus ledger --since T --until T` (the RPC always took the window) and `theseus budgets --by AXIS --since T
--until T` (`crates/theseus/src/spend.rs`). Both parts add to the deferred look family's measured cost (0 to a first request).

