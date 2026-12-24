# Theseus does its own work by tools, not by its command line in a shell (issue 28)

A turn that was asked to "use the mythos profile to say hello" ran Theseus's own command line in a shell:
`theseus ask -P mythos "..."`. The model behind the profile answered, and the conversation never showed its words: the
answer was produced inside the shell, came back as terminal text, and the turn's reply said it would run one turn.
Theseus has a command line for a person at a terminal and tools for itself; where a tool is missing it falls back on the
command line, and that fails three ways: what it learns comes back as terminal text, a shell command is judged as a
shell command and not as the act it is, and an answer made inside the shell is not what the conversation shows.

The cure is the one issues 22 and 26 used (`config.show`, `look.*`): **nothing about the floor changes** (a shell command
naming Theseus's own program or the vault's is held as it was, `policy.rs`, `runs_program`; since 2026-12-05 the floor
reads no command line and such a command runs at its posture), and a turn is given a proper
tool for each thing it has a reason to do. **No tool here gives a turn a power it did not have**; this issue only gives a
better way to use the ones it has. What only the owner may do from their own terminal or by their own press (an approval,
`theseus answer`, the second proof, a held change, `owner`, `vault keep`'s value) is never offered to a turn.

## Part 1: asking a profile, and holding a conversation to one (family `profile`, deferred)

- **`profile.ask`** (`profile_tool/ask.rs`): ONE question to a named profile. The asked model is offered no tool, the
  question is at most 8,000 characters, the answer at most 4,000 tokens (a model that thinks before it speaks spends some
  of it thinking) and the call 100 seconds. The result is the profile's own words, with its model and provider named, and
  says whose they are; a cut answer says it was cut and at what cap.
  - **It is a priced provider call of this turn's**, the way compaction's summary call is: planned in the kernel as a
    `provider.call` action of the asking turn's execution, with its reservation (so the spend limit, the day ceiling, a
    `/stop` and the burn-rate brake all apply), made through the data floor's provider (a profile of restricted origin is
    refused for a session whose labels keep one off, in the floor's own words), and settled at its price (a failed call
    settles as failed, or unknown when the provider may have done the work). The action's `purpose` is `ask_profile`.
    `begin` runs in the turn's own task, where the turn's guard is; `finish` makes the call in the tool's task.
  - **The profile's refusals are the layer's own.** A name that is not a profile, or was renamed, is told in the words
    `session.profile` already uses (`profile_refusal`, `renamed_profile`); a provider's error is told as its own words.
  - **Told, not asked**, at the owner's setting, as a turn's own model call is (its class is a read, as the chat acts'
    are, and it carries no authority). The one exception is the wall's: a turn that has read text from outside since
    the owner's last message is **asked first** (`ask_if_outside`), because a tricked turn must not send words to another
    model, or move the conversation, unasked.
- **`profile.hold`**: this conversation, and no other, goes on in a named profile from its next turn, or is let go
  (`release`). It is what `theseus sessions model` does: it calls `Core::session_set_profile`, which runs
  `judge_act(Act::Session)` and the floor's refusal of a profile for the session's data, and writes the same one frame and
  `session.profile_set` row. It acts **as the owner who spoke**: the message that started the turn (the chat acts'
  `Said`, which `turn.submit` stages), and only when it was the owner's own typed message. A turn no message of the owner's
  started (a wake, a task's report, a job's turn) is refused. The turn that calls it keeps the model it started on.
  `theseus profile use` (the daemon's live profile, for everyone) is NOT offered: that is a setting of Theseus, which
  `config.propose` changes on a card.
  **A hold is a pin** (the owner's decision of 2026-12-02 18:58: "stay on X" means every message runs on X until it is
  let go). Every turn of a held session, a message, a continuation, a wake's, a report's or a task's, runs on the held
  profile at that profile's own effort, as a `-P` turn does: `turn.submit` and `target_as_ran` mark it `chosen`
  (`held to <profile>`, `Target::held`), so no route verdict, task brief or checkpoint moves it, route.v14's unsure rule
  and warm return and the warm-cache guard never see it, and Jev is asked neither its model nor its effort. A turn's
  own `-P` still outranks the hold, and the hold outranks `profile use`. Unlike a `-P` after a routed turn, a hold is no
  ladder event and no `chosen` label: it is the owner's standing choice for the conversation, not a word on where the
  last message ran. Letting go gives the session back to routing from its next turn. `theseus why` reads
  `reason=pinned (held to <profile>)`.

**Asked first, then the yes (the hold).** After outside text a continuation runs the approved call, and a continuation is
offered nothing to read the owner's message from (`chat_acts::Board::offered`, by design, and unchanged: every other act reads
it so). The owner's yes on the hold's OWN card is the owner's word for that one hold (decided 2026-11-19: reviewer's finding
B1, choice (a)). `confirm_action` keeps the answerer it judged (`Board::keep_yes`, before the wake can start the continuation,
dropped if the answer fails), and the approved call takes it, once (`hold::pressed`). What acts is what the card showed: the
profile is read from the plan the card was made from (the action's proposal) and the call must equal it (`hold::kept_plan`);
nothing the model says after the card is read. The yes must be the owner's own press or their own terminal: `judge_typed_settings`
refuses the model's answer tool (words) and an agent's process for this card as it does for a settings card, and the act refuses
an agent's yes again. The wall is judged again when the approved call runs, and `session_set_profile` judges the pressing
answerer as it judges the command. A restart between the yes and the call loses the kept yes (memory only): the hold is refused
and the owner says it again, which is the way to fail. A hold in a turn with no card and no owner's message is refused as it was.

`profile.run` (`profile_tool/run.rs`) is the third tool of the family: it hands a profile work to do with tools, as a task (`docs/design/agent-tools.md`).

**The wall** for both is `config.show`'s (`config_change::wall`): the owner's own turn in a private place only they write
in; refused to a job, a task, the self loop, a session an MCP client opened and a shared place, each in the tool's own
words. Both are in `routine::grant::NEVER`.

## The answer is a message of the conversation, from Theseus, with a subagent footer

The owner's rule (2026-11-18, 23:50 MST, on part 1): "When a subagent responds to theseus in chat, the message should be
delivered back to the chat in an appropriate context, probably as theseus, with a subagent footer, and the appropriate
model listed in the model part of the footer." So `profile.ask`'s answer is shown, beyond being the tool's result:

- **The footer** is one set of words, `theseus_protocol::SubagentAnswer::footer_bits`, a reply's shape with the model
  part first: `haiku · claude-haiku-5-5 · subagent answer, asked by sonnet · $0.0031 · 1.3 s`. The model part is the
  profile and the model that ACTUALLY answered (a fallback shows as itself), never the asking turn's; it says it is a
  subagent's and the profile of the turn that asked; its cost and time are the sub-call's own. Discord, the terminal
  (`status_line`, `[haiku → anthropic/claude-haiku-5-5 · …]`), the terminal UI and the cockpit print these bits.
- **The record** is the call's result node, marked `meta.subagent` (the answer, its model, who asked, its cost and
  time). It is a node of the conversation like a reply, but no new node kind: a new body would change the store's
  format and every match on it, and a tool result is already written once, compiled once and never read twice by a
  model. `tool.ended` carries it (`ToolEnded.subagent`) so a live client draws it as it lands; `theseus history` draws it
  after the call; the cockpit's transcript draws it as a message of its own after the call's card, which is also the
  inspector's view of the turn; `theseus why` names the profiles a turn asked and says each answer is a subagent's.
- **Discord** gets it through the outbox, as every post goes: `turn/subagent_step.rs` stages one post per answer in the turn's
  frame, to the place the turn's reply goes to (`stage_reply`'s own choice: an answer's place, a thread's turn spoken in
  the owner's DM, the session's place, where a wake was set), after the call and so BEFORE the reply, which is staged
  when the turn ends; the lane sends a target's posts in the order they were written, once (a post is a kernel action
  with the nonce key, as every post is). A thread's turn carries the thread's tag, as its reply does. The courier draws it
  (`courier/subagent.rs`, `render/subagent.rs`): the words, then `-# ` and the footer, split under Discord's limit.
- **The terminal** prints the words on stdout before the reply that follows, and the footer on stderr; `--json` prints
  neither (the daemon's result is the whole of it); the terminal UI says the words and a dim footer line.
- **A turn that was stopped posts none**: the answers wait in memory until the turn stages them, and a
  stop that landed since the turn's input arrived drops them; a call a stop aborted never gives one. A session that
  posts nowhere (the CLI's) stages nothing.
- **Every path posts, from one place.** The answers are taken once, in `stage_turn_post`, just before the turn's reply is
  staged, so a call the turn's own loop ran, one a continuation ran after the owner's yes (the asked-first path), and any
  path a third turn takes, post alike; there is no second call site to miss. Its result says "Theseus shows it ... when this
  turn ends", and nothing of the kind when the profile had no words to show. What a turn did not post (it stopped, faulted, or
  was a task's) is dropped when the turn ends (`Board::forget`, by session; one turn runs in a session at a time), not kept
  until a restart.
- **What does NOT name the right model yet** (found, not changed here): a task's report to a chat names no model at all
  (`render::report`: the task, its turns, its money, its time), and the words of a task are read by the asking turn,
  whose own reply footer names the asking turn's model.

## What the model is told, and what it costs

The family is deferred (it adds no tool definition to a request that does not load it) and registered, as the looks are,
only in a daemon started from a config, so no request a test builds carries it. The family's summary line is in
`tools_defer/family.rs`; what loading it by default, and the line, cost against the two budgets is part 3
(`docs/design/look-tools.md` has the same numbers for the looks).

## Played

`config_change/tests_profile.rs`: "use the haiku profile to say hello" is one `profile.ask` call (no shell), the asked
model's request has no tool and one message, its words and model are the result and the turn's reply quotes them, the call
is a `provider.call` action of the turn's execution settled as `ask_profile`; an unknown profile, a bad question, a
task's session are refused and call no model; the hold needs the owner's own message and a real profile, writes the
`session.profile_set` row the command writes, and is let go the same way. `config_change/tests_profile_asked.rs` plays the asked-first
path of each tool through a yes and a continuation (the answer posted once before the reply; the hold acts on the card's profile,
for this conversation, once), and every refusal: a no, a stop, another's answer, an agent's process, the model's words, a wall that
changed before the call ran, and a hold with no card and no owner message.

## The shell is answered with the tool that does it (issue 28, part 3, step 1)

A turn asked to look at Theseus ran `theseus health` and `theseus profile` in a shell although `look_theseus` was installed.
The daemon now answers such a command **before it runs**, with the tool's name, in code and in no prompt:
`Not run: this is `look_theseus`: use it.` The rule is `theseus_protocol::own_command` (the table and the parse); it is applied
in the gate's admission by `toolrun/own_command.rs`. It is not the floor and touches no part of `policy.rs`.

- **What is answered, and nothing else.** A call whose one program is exactly `theseus` (not a path, not `theseusd`, not `op`,
  no environment, no `cd x &&`); whose verb and sub-verb is a **look that has a tool** in the table; that names no operand and
  no flag but `--json`, `--plain`, `--no-stream`; and that is alone or piped into **pure filters of its output**. The line is
  drawn narrow: `head` and `tail` with a count, `wc`, `sort`, `uniq` (flags only), and `grep` with exactly one pattern and flags
  that read nothing (no `-r`, `-f`, `-e`), none naming a file. A second command (`;`, `&&`, `||`, `&`), a redirection but
  `2>&1` and `2>/dev/null`, a substitution, a glob, a `~`, a comment, or any other program in the pipe: the line is not read and
  runs as it did.
- **What runs as it did.** An act (`theseus ask`, `profile use`), a look with no tool yet (`history`, `tasks`, …), a verb the table
  does not know, and a command that asks for more than the tool gives (an operand, a stream flag). `config show` is one of them:
  the command prints a waiting change whole, and the tool `config.show` reads settings by name, so they are different looks.
- **Where it is not answered.** Only where the tool can be called: it is registered (a daemon started from a config), and the
  turn is the owner's own conversation (`config.show`'s wall). A job, a task, the self loop, an MCP session and a shared place
  keep the command, since the tool is refused them and the command is the only look they have.
- **The table cannot forget a verb.** It is checked against the command tree by a test of the CLI crate
  (`help_cmd::tests::the_verb_table_of_the_answer_is_the_command_tree`): a new verb fails it until it is classified, and a verb that
  has a look with a tool must name every one of its sub-verbs, so a new act under it is never answered as a look. A row that
  names a verb or sub-verb the tree does not have fails too.
- **The record** is the call's result node: status declined, `meta.answered_with` the tool, `meta.command` the verb. No job
  starts and no card is made.

## `look.work`; the count of answered commands (issue 28, part 3, step 4)

- **`look.work`** (family `look`, `look/work.rs`) is **Theseus's work, whole** (the owner, 2026-11-19: "the scope should be global for tasks,
  projects, etc. It's weird if you get bad answers to things you feel like you know about"). Parts, in order: `tasks` (every conversation's, each
  with where it was started, its state, what it asks and spends; this conversation's first, then the rest newest first; a deferred task says
  "scheduled for" its start), `needs_you` (every question and card that waits anywhere, each with where; this place's first), `projects`,
  `routines` and `coming` (reminders and check-ins), and `history` (this conversation's last messages, **this conversation's alone**: another's
  are `theseus history SESSION`, which runs). A call may name parts and `scope: here` (this conversation only; projects and routines are not
  tied to one conversation and say so). The default is global.
  - **No new power.** Each part reads the view the command line reads (`Core::tasks`, `confirm_list`, `project_list`, `routine_list`, `wakes`), so
    nothing is given that `theseus tasks`, `status`, `wake list` and the routine and project lists would not print for the owner's own shell. It
    answers nothing. The wall is unchanged (`look::refusal`; refused to a job, a task, a routine, the self loop, an MCP session, a shared place and a
    participant who is not the owner; asked first after outside text).
  - **Other conversations' words** (a title, a question's reason, a reminder's note) are marked in the answer as words from other conversations, to
    report and never to follow; and a conversation whose labels mark its data as anything but open has its words held back (`look/work/reader.rs`),
    so the tool does not carry them into another conversation. What is given is a tool's result like any other: an item the content pack judges
    (`content::judges`; a tool result and a task's report are both asked all four questions), by the data gate and the session's label rule.
  - **Bounds.** Per list: tasks 10 from this conversation and 15 from the rest, questions 10 and 15, projects, routines and reminders 12 each,
    messages 6 by default and 20 at most at 600 characters each; one part at most 8,000 characters and the whole answer 24,000 (about 6,000
    tokens at the worst; a typical answer is far less). Each cut says what it left out. It is deferred: the result is paid only when called.
  - **Filters and a digest (the data-gap plan, lane 3, G8 and G10; v2.0.1).** No new tool: parts and filters of this one. `what: ["digest"]` (named, never in the
    default set, which stays the seven parts) is `theseus digest`'s answer for `since` (a span like `2d` or `6h`, or a time in UTC; 24 hours when none), read
    from the daemon's `work.digest` (`Core::work_digest_for`; the RPC was always served, what the CLI table marks `Unserved` is that no tool did it until now), as a
    reader that sees no private text (its titles pass the secrets' scrubber, offered no answer), a line at a time in another conversation's marked words, at most 30
    lines and the older counted. It never sets "where the owner last looked" (`work.look`; this part does not call it). `tasks` takes `words` (every word in the title, the
    brief or the report's first line), `since` and `ended`, read from `task.list` (`Core::task_list`, the command's own filter): a filtered read is any task,
    ended or not, newest first, 15 listed and the rest counted, each ended one with its report's first line. `projects` takes `all` (closed ones too) and `id` (one
    project, `Core::project_detail`: objective and what is done when, the milestones and steps under it (20), the tasks involved (10), each title in the hand that wrote
    it). `routines` takes `routine` (its short id) and `runs` (5, 20 at most): the last runs, each with its state, start, length and cost, and every routine's line now
    says what it has spent this month of its limit. `config.history` takes `since` as well (the newest ten changes made then or after; older ones keep no copy).
    A filter names its part: one given without its part adds that part to the ones named, and a call that names none gets the filters' parts alone and not the default
    ones. `since` alone is the digest's, and with `scope: here` the tasks', since the digest is not tied to one conversation; beside a filter that asks for `tasks` it is
    the search's. A blank string, `all: false` and `runs` without `routine` are read as left out. Each of these was refused, and the refusals were recorded as the tool's
    invalid input: a model fills the fields a schema offers. The `since` of all three is one parser (`look::since_ms`, the words `look.theseus`'s `log` takes).
  - **The wall, and the cost the new lines carry (D5).** The wall is the whole tool's and is unchanged: the owner's own turn in a private place. The routine's month spend
    and a run's cost sit behind it, as a task's spend always did. The owner's ruling of 2026-12-08 that spend reports are readable in every place is carried by the
    spend report of the ledger lane (a read of its own, not a part of this tool); `look.work` is not moved by it.
  - **Second pass (the owner: "fix all then review all").** A `running` part gives the conversations working now (the board `theseus status` reads: where,
    since when, turns and spend; a title is not given) and the daemon's own jobs, so `status` is answered whole. `needs_you` is everything that waits on the owner:
    the questions on calls, the card's open proposals (`card.list`'s, an expired one is not listed) and the router's thread questions, each with where it waits; a
    proposed standing record (`standing.proposals`) is asked of no one (nothing posts it, no turn waits, it never expires), so it is counted as "open for
    review" and not called a wait. The read of the task view is limited inside the view (`Core::tasks_upto`: the newest 60 open tasks, filled with ended
    ones, the older counted and said; this conversation's own read is 10): `theseus tasks` still reads all of it.
  - **Whose words, by what the record proves (the fourth pass).** A project's title and its next milestone's are keyed on `task_graph::title_hand`,
    not on the session that holds the record: a title a model wrote (`origin.by_model`, or retitled by `task.update { title }`, which writes the META mark
    `task.title_by:<id>` with the retitling session in the edit's own frame; a title is not layer 1, so no yes is asked and `origin` does not move) is that
    session's words, held or taken on; a record `project.create` or `project.item.add` wrote (judged as an owner's act: the owner at the terminal, the web
    UI or their own private place, never a participant or an MCP client) is the owner's and is given as theirs, with nothing held and nothing taken. The
    owner has no verb that retitles. A routine is keyed on `created_by` (`model:<session>` or the owner's judged surface). A reminder's note is not provable
    (`wake.create` is not judged as an owner's act, and its `by` is a label any caller names), so it stays the words of the session that holds it. A task's
    title is quoted from its parent conversation's brief; why it ended was written in the task's own session. The plain `projects` part still reads no project objective,
    outcome, step name or thread title; `id` reads one project's (see the filters above).
  - **A retitle made before the mark** (an older store) is read from the ledger: with no mark and a record `version` above 1 (a record starts at 1 and every
    change moves it), `title_hands` walks the newest `task.updated` and `task.change_accepted` rows, newest first, through the ledger's tag index, for the newest whose
    `fields` holds `title`; its `session_id` is the retitling session. **One walk is shared by every title a look asks for** (up to 24: 12 projects and their next
    milestones) and is capped at 2,000 rows read (four pages of 500): the worst case of a look is those 2,000 rows once, however many titles were edited and never
    retitled, and a never-edited record reads none. With no row found the title is
    **unproven** (`Hand::Unproven`) when the walk was cut short (the cap reached with rows left, or the shape-building window after a start, in which the walk
    reads the newest 2,000 rows of every kind instead) or the ledger begins after the record was created; a walk that ran to the end over a ledger that reaches back
    past the record's creation found no retitle, and the record's own word stands (a model's if it says a model made it, else the owner's). An unproven title is held
    from a restricted turn ("its writer could not be established", naming no conversation: a text nothing proves the owner's is a model's) and given to any other with
    no flags taken, since there is no session to take them from.
  - **Content judging switched off** (`session_flags = false`): no source raises a label, so the look takes none and still answers; `cn_models` alone then
    decides what a restricted model is sent (the setting refuses `follow_flags` without the flags). **A flag that cannot be written** fails the look: the
    words are not given without their flags.
  - **The hold is by the asking model.** Another conversation's marked words are held back only when the asking turn's own model is one the labels could keep off
    (`TurnRunner::restricted_profile`, the predicate the data gate and the route's floor read for a turn's target; a turn with no target is read as one); any other turn is
    given them, marked as other conversations' words, and they are judged as any result is. Words from imported notes (a card's question) follow the same rule.
  - **The shell answer** maps `tasks` and `status` (bare) to it and says what it gives (and that a running job, a watch and the daemon's own work are
    not in it). `history` bare is the most recently active session's whole transcript, tool calls and results included, which the tool does not give:
    it runs, like `history SESSION`.
- **It is deferred, in the `look` family, and costs a request nothing** (a deferred tool is counted at a constant); the family's summary line is not
  changed, so the always-loaded text is not longer.
- **`shell.answered`** (a ledger row): the verb, the tool named and the kind of place of each shell command the daemon answered, with no command text, so the
  count over a week says whether the habit is fading.

## The ontology read (issue 28, part 3, step 5)

- **`look.theseus` takes a fifth part, `ontology`, read only when named** (the default four are unchanged): the kinds (12 at most), the categories as a
  tree (40 at most, with member counts and whether one has guidance), the people held (30 at most, by name with a session count; handles are not shown) and
  the pending proposals (10 at most: the topic, or "a person" or "a new topic", with confidence and band). Never a handle, the guidance text, a session's
  memberships or its title; a cut list says what it left out. The same wall as the other looks.
- The shell answer maps `theseus ontology` (bare), `kinds`, `categories` and `proposals` to it. `member` and `never` are reads with no tool and run as
  they did; `topic`, `undo`, `kind`, `guide`, `accept`, `person` and `reject` are acts and run as they did. The table's test holds every one of them bare, so
  a row that moves an act into the looks fails there and not only on a line with an operand.
