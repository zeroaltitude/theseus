# Panels of tasks (issue 148)

The owner, 2026-12-21: Theseus never "spawns subagents". Asked for, say, a design by a blinded, critically guided
reviewer working with a code writer and an architect, it crafts several tasks that run at the same time, on
deliberately different contexts and possibly different models, that message each other and give each other
feedback; and every worker's stream is visible by default. This note is the design of the five pieces that do it
and the reasoning behind the two that touch safety (messages and blinding).

## 1. A model for every task

`task.create { profile }` names any task's model, not only a check's. The name resolves among the configured
profiles (an unknown or renamed one is refused in words, as a check's is). The task's session starts with the
profile's target as its `last_target`, so every turn of it runs there. Tasks that `task.create` opens carry no
brief mark, so no brief verdict moves them, and no checkpoint does either. The budget rules are unchanged: the carve
is the same, and a dearer model spends the same carve faster. The model shows wherever a task's model already
shows (the task's info, its report line, each surface's task view), because those read `last_target`.

## 2. Messages into a running task: `task.message`

`task.message` and `task.panel` are named in the tools menu (deferral on, the default) and load as any deferred tool
does. As with `tools_describe`, a place with deferral off is offered neither, so its catalog is what it was. The
first-request budgets are untouched: the menu grows by the two names, 8 tokens.

`task.message { to, text }` sends a message into a running task. The receiver reads it at its next loop boundary,
the point where the owner's steer joins a running turn. A task that is between turns reads it at the first loop of
its next turn.

- **Who may message whom.** A conversation may message any task it started. A task may message its siblings (the
  tasks the same conversation started). A panel's role messages only the roles of its own panel that its role
  lists in `may_message`, and hears only those and the conversation that set the panel up. A check
  task (a blinded reviewer) takes messages only from the conversation that started it, so the task it checks can
  never reach it. A message to a task that has ended is refused in words: start a new task instead. A task may not
  message itself. There are at most `MESSAGES_PER_TURN` messages a turn, and each is at most `MESSAGE_MAX_CHARS`
  characters.
- **Durable.** Sending writes the message as a record in the receiver's inbox (META scope `task.inbox.<session>`),
  in one frame with its `task.messaged` row. A task that would end with an unread message takes one more
  turn and reads it, so a message sent during its last call is never left behind its report. The two cannot pass each
  other (issue 152): the message is written under the receiving execution's lock, in a frame that reads whether the task has
  ended, and the frame that ends a task reads its inbox under the same lock. So a message is read by one more turn, or
  its sender is told that the task has ended. A task that its budget, a failure or a cancel ends takes no further turn, so
  a message it had not read stays unread: its report says so, with who sent it, and a sibling that sent it is told in its own
  inbox (after a cancel, by the report alone). A panel's own relays (a report, a review) are written before the task they
  are for is opened, so no end can race them. The sender is answered once its frame is synced to disk (with the store's
  `fsync` on, the default), so a crash loses no message that was acknowledged. The receiver's loop writes each pending message as a node of
  its session, and in the same frame writes the delivered mark and the `task.message_read` row. A crash leaves each
  message either delivered once or not yet delivered.
- **Outside text.** The node is a relayed message with origin `agent` and author `message:<sender session>`. Its
  text is a line in the harness's own words naming the sender, then the sender's words inside the outside fence
  that `task.ask`'s answers use (`wrap_outside`).
  - Every act gate reads it as outside text: `judged::outside_admitted` counts any user-role node that is not the
    owner's as outside.
  - Jev's content judgment reads it as an item, because its author is not one of `content::HARNESS_AUTHORS`. So the
    injection label and the injection freeze apply to it as they apply to a fetched page.
- **What it cannot do.** It is text in the receiver's session and nothing else. Like another person's steer, it
  ends what the owner's message that started the turn may do in chat (`chat_acts::others_joined`, issue 76), so no
  message can approve a held call or answer a question in the owner's name. It is never the objective of work the
  receiver starts (`task_fan_out::input_node` skips it). The receiver's record, budget and
  carve, tool set (its `tool_allow` record, a helper's reader set), arrangement (objective, acceptance), place,
  model and postures are all held outside its transcript. No code path reads a message to change any of them. The
  fence and the harness line tell the model that it is a model's words, not the owner's, and not a change of
  objective. An approval card is never answered by a message: cards are answered by the owner, in a private place.

## 3. Blinding holds against recall and `context.history`

A check task reads the checked task's report as a claim and nothing else of its session (M5 28a). Before this
build, only the compile held that line: recall and the history tool could still bring that session's nodes back.
Now the check's basis names the sessions it is blind to (`excluded_sessions`: the checked task and every task
under it), and three readers leave them out:

- **The turn's recall** passes them to the index's `exclude_sessions`. `Memory::manifest_ranked` also drops any
  candidate in those sessions, and any candidate that derives, by `derived_from` edges, from one of their nodes
  other than the report. The second rule covers copies, such as a `task.ask` answer relayed into the parent. The
  claim itself is already in the check's arrangement.
- **Every other reader of recall's pipeline** (the history tool's words search, `memory_lookup.rs`'s reads, the
  owner's `memory.search` RPC from a check's session) goes through the same manifest, so the same drop applies.
- **`context.history`**: the lens's `Exclude` holds the blind sessions. Their exchanges read as no exchange, their
  sessions as no session, and a words search's hits in them are dropped. History blinds by session: a copy of the
  working in another session (a `task.ask` answer relayed into the parent) is dropped from recall by the derived-copy
  rule, but an exchange of the parent's that shows it still opens.

The blind sessions are the checked task's, every task's under it, and, for a panel's role, its earlier rounds and
theirs. A task's message derives from the sender's reply that sent it (`graph::VIA_MESSAGE`), so a check blind to the
sender is blind to the copy too. The parent conversation may still message its own check; that is the one relay of the
working into a check left, at the parent model's discretion, as its brief is. The result of `task.create { check_of }`
says how many sessions the check is blind to.

## 4. A panel in one ask: `task.panel`

`task.panel { title, roles, rounds, budget_usd? }` sets up named roles. Each role has:

- a `brief`;
- `pieces`, its own arrangement (quotes of this conversation, as `task.create` takes them), so roles start from
  different contexts;
- an optional `profile`, its model;
- `may_message`, the roles it may write to;
- `after`, the roles whose reports it starts from;
- `check_of`, for a blinded reviewer: the role it checks, by that role's report alone.

Any roles fit this shape; the list is not fixed. The panel runs in steps. Each call to `task.panel { panel }`
opens the next wave of roles and waits for them in the turn, as `task.fan_out` waits for its helpers. A wave is
the roles whose `after` roles have reported, and a check runs after the role it checks. After the last wave of a
round, each check's verdict is the form it filled in (`verdict.give`; a check that filled in none did not pass). If every check passes, or the rounds
run out, the panel ends, in the call that waited for that wave: a conversation that has every report makes no more
calls, and a panel left for one more would stand as waiting on it (seen live, issue 156).

The next round opens again only the roles that a check failed, and their checks. Each such role opens as a new
task (an ended task takes no message) on the same model. It is sent, as messages: its own previous report, the
failed review, and the latest reports of its `after` roles. The result of the last call is each role's last report
and every verdict.

Steps 1 to 3 build the panel: a role's model is `profile`, the review reaches the writer as a message, and a
reviewer is a check task with its blinding.

The parent's model calls `task.panel { panel }` until the result says the panel has ended. Each call is one wave.
The harness keeps the state in a META record, `task.panel.<id>`, so a crash or a timed-out wait resumes where it
stood: a wave whose tasks still run is waited on again, never opened twice.

## 5. Every worker visible

- **Discord.** A panel's roles and `task.fan_out`'s helpers open with `expect: long`, which is what
  `task_channels::qualifies` reads. So each gets its own private task channel from the start, under the place's task
  category, instead of only once it has worked `task_channel_after_minutes`. The channel's permissions are a task
  channel's, unchanged: the owner and the bot. A task in a shared place keeps its thread, as before.
- **The title.** Each role's task is titled `Writer · round 2 ⧉ <panel>` (round 1 says no round), so a cut row keeps the
  role; a title in the older form (`⧉ <panel> · writer · round 2`) still reads. No surface parses it: a panel task's view and
  its `task.list` row carry its place (`panel`, `theseus_protocol::work::panel::PanelPart`), and section 6 is the rule they share.
- **The terminal UI.** A role's task view (inspect, `/task`) has a second header row: the panel, its roles as tabs
  (the one shown in brackets, each with its state), and `n`/`p`, which show the next or the previous role's task in
  the same view, read-only, its live stream as any task's (`chat/task_view.rs`).
- **The web UI.** A role's task page has a row of tabs, one for each role, each a link to that role's own task page
  with its live turn (`TaskHeader`'s `PanelTabs`, `lib/taskpage.ts`'s `panelTabs`).
- **The messages.** A message shows in the sender's stream as its `task_message` call and result, and in the
  receiver's stream as the delivered node. No second renderer is written.

## 6. A panel reads as one thing (issue 156)

The owner, 2026-12-22, after watching a real panel in three surfaces at once: the tasks must be named by their role, and the
panel and its tasks need one visible unit.

**One rule** (`theseus_protocol::work::panel`; `cockpit/src/lib/panel.ts` mirrors it; both are tested on
`tests/fixtures/panel_groups.json`):

- **Names.** `named` splits a view's name into what leads and the panel's name. A role leads; under a group's heading the
  panel is not repeated. A short id is the last thing on a row, and is left out where no command needs it.
- **Groups.** `groups` gathers by the panel's id, never its title: a heading (name, round, state, cost), then the roles in the
  order they run. A role's rounds are one row, the newest on top.
- **Nothing that waits for the owner is hidden.** A group folds to its heading only when the panel ended and nothing in it, or
  under any of its tasks, waits for him or works. An earlier round that waits, works or is paused, itself or by a task under
  it, is drawn in full beside the newest; the others are behind one row that opens. Give `groups` every view a surface holds,
  never a filtered list.
- **Under every filter** a panel with one matching role shows whole. It is cleared as one.

**The board keeps it in sight** (`push/work/keep.rs`). `work.watch`'s snapshot listed a root only for what needed the owner or
worked by its rollup, which counts a failure apart. So a failure under a conversation at rest was in no snapshot: after a
reload or a restart no surface showed it, and there was nothing to dismiss (issue 155). A paused task was left out the same way
(issue 40). The snapshot now always carries, with all that is above it: what waits for him, a paused task, and the roles of a
panel that lives. `ended: N` asks for the newest N finished tasks he has not reviewed.

**A finished task is told without being opened** (`work/card.rs`, `task_card.rs`): what was asked (its record's objective), what
came of it, what is left for the owner, and what it changed.

- The outcome is read from the task's own report, which its brief asks to open with its result; a review's is its verdict.
  **No model is called, so it costs nothing.** A report with no such line says so.
- What it changed is counted from its calls and the files its own edits left different, never from what the report claims. A
  command's effects are not known, so the card says how many ran and claims nothing of them.
- The card is made the first time a view goes out, and kept in memory.

**Who started it** (`started.rs`) is written as a session or a task opens, from the process behind the connection
(`peer_proc.rs`). What was opened before that is told by what its records say, else not at all: an unknown is never called an
agent's, so it is never in the drawer Agents (`now-and-drawers.md`).

**Reviewed is cleared.** The one mark is `list.clear` (issue 139), the daemon's, the same in the terminal, the web UI and on
Discord (whose Clear done now sends it too). The daemon refuses what still asks for him.

**A round in a line** (`panel::rounds_told`). Each review's verdict with the finding it opened with, and for a later round what the
role changed. A role that runs again is asked to say so on a line of its report (`Changed: ...`); one that does not is told by
its outcome, and nothing is claimed of the review. No model is called. The task page's panel card, the web list's group, the
terminal's list and pane and Discord show the same lines.

**Ended, opened, dismissed, cleared: as one, everywhere.** An ended panel is its heading with the verdict. `execution.dismiss` takes
the panel's id and dismisses every failure in it; `list.clear` takes its tasks.

| | opens | dismiss its failures | clear |
|---|---|---|---|
| web | the heading | "Dismiss all N" on it | on it |
| terminal list | Enter on the heading | `d` on it | `x` on it |
| Discord | the board's select | its card's button | its card's button, or Clear done |
| commands | `theseus panel ID` | `theseus dismiss PANEL` | in the lists |

**One pane for the whole panel: `theseus panel ID`** (`panel.show`; `theseus-tui`'s `chat/panel_pane.rs`). The id is the panel's, its end,
or any of its tasks'. Read-only by construction: the pane's connection refuses every method that is not in its list of reads. It
follows the role at work (`l`), or stays on the one you chose (`n`, `p`), and `h` has what each review said; it stops and keeps the last screen when the panel ends; a
panel that waits for you says so apart from one that waits for its conversation. Without a terminal, or with `--once`, it prints.
The four points the design left open are settled so: one role's stream fills the pane, with the others a line each; it marks nothing
as seen; it is reachable for an ended panel too; and it names no key that would act.

**What started what** (web). A task that a conversation or another task started stands under it, on the board and in the list, with a line
that ties them (`ops/family.ts`): what started them leads, with how they stand and what they cost together. Nothing in a family is
folded away.
