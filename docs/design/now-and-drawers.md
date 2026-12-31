# What a list shows: now, and the drawers (issues 164, 165, 166)

The owner, 2026-12-23: "we want the list to be highly focused on what the user needs to know about right now: open, active, human conversations, tasks in flight, scheduled, and
blocked or paused [...] Other options (scan done, scan failed, scan dismissed, scan agents, etc) are user selectable, not default".

## One rule, in the daemon

`theseus_protocol::work::shelf::shelf` answers where a thing is listed. The daemon sends the answer with each view (`shelf`), and every surface draws it. No page, terminal or
board works it out again: one that did would show another number. The first line that holds decides:

| | where | |
|---|---|---|
| it asks for the owner: a question, an approval, a failure he has not dismissed | **Needs you** | whoever started it |
| it is part of something else: a run's own step, a job inside a turn, a wake that fired | nowhere | what it is part of tells it |
| it is held, or blocked | **Blocked or paused** | |
| no person takes part in it | Agents | whether it runs or has ended |
| it ended | Dismissed, Failed, Won't do, Done | |
| it runs, waits on its own calls, or is ready to start | **Working** | |
| it has a time | **Scheduled** | |
| it is a task that is his to do | **Yours** | |
| a person's conversation in which something happened in the last days, or that has a wake | **Conversations** | |
| a conversation, or a project with none of the above | Quiet | |

In bold is what is shown now; the rest are drawers. A project is where the most urgent thing under it is, a run of one of its tasks among them, else at rest. A panel is one
thing in one place (`Group::shelf`): with what needs the owner when any of its tasks does, else with Agents when one of them is, else in flight while it lives: a role that
reported stays with it until it ends.

**Nothing needs the owner that he cannot answer where it is shown** (build 318). A question with its answers, a failure he can dismiss or have done again, and a task of his with buttons for how it
stands do. A record marked `waiting_human` with no question, a change whose card is over, a project beside the thing in it that waits, and what the self loop keeps on its own list do not: that list
is Theseus's to go on with, until it asks by a card of its own. `theseus_protocol::work::waiting` says what can be answered, and `attention_of` calls nothing `needs_you` that has no answer
(`nothing_needs_him_that_he_cannot_answer` goes through every kind). The entries themselves are one list, `needs_rows.rs` (`task.list` with `needs`): the number beside Ops, the Ops page and the Work
page show it and count nothing of their own (`cockpit/src/ops/waits.ts`). Why something of the loop's stands still is sent beside it as `held`, shown where it is opened, and counted nowhere.

A planned task that failed needs the owner. One that was begun and that no run works on is
Open, and reads "Started, nobody on it", with who had it and since when (`TaskRecord::left`): whoever begins a step holds it by a claim, and when that runs out the task's history says whose
it was. A task he cancelled has ended: it is in Won't do, not among what is paused.

Of a task of his the facts are how it stands (`project/stage.rs`, issue 167; [task-stages.md](task-stages.md)): one answer for the list, the line and the page.

The facts are read in one place too, `theseus-core/src/shelves.rs`: for an execution (a conversation, a task), for a planned record, and for the work board's other views. The
days are a setting, `[sessions] quiet_after_days` (3). A conversation goes quiet by the clock alone, so the work board looks for the ones whose days are over with each frame.

**Asked first, and never only in a drawer.** On every surface what needs the owner stands above a drawer that is open. The rule asks for what waits before anything else, and its test tries every combination of the other facts. The tree a client draws
(`shelf::drawn`) keeps what stands above it.

## Who a conversation is with (issue 165)

`started::of` decides it, as `Started.others`: with Agents when an agent or Theseus started it, or it hangs under one that is, and no person has written in it and none has it open.

- **A person wrote:** the frame of his message carries `session.person.<session>`. From then on it is with Humans, whatever an agent does there later.
- **A person has it open:** `session.watch { open: true }`, which the chat, `theseus watch` and a conversation's own page send. The daemon counts it only when no agent is behind
  the connection (`peer_proc`), and only while it lasts. A board that follows many sessions, a picture of the fleet, and the pane beside Ops's list only look, and do not say it:
  a pane that did would take each agent's conversation out of the list as the owner walked down it.
- **Before the mark** (build 275): sorted once, after a start, by the mark of the first message (`OwnerMark`, since 2026-11-21), never by a word of it. One that cannot be told is
  with Humans.
- **A fork is with who made it** (`started::of_fork`), in the fork's own frame. It carries its source's authority, so a principal says who a conversation acts as and not whose it is: what is planned or started in a
  fork of Theseus's own conversation is placed by the conversation, and only what the loop filed itself (`rsi::backlog::filed_by_loop`) by its principal.
- **`web#1` was no agent.** The first builds wrote the connection's label where the principal goes, and a principal that was not the owner's was read as an agent's name. A
  connection's label says which connection opened the session and nothing of who was behind it.

Whose a conversation is can change with no turn in it. So the session's record is written again where it does (`started::placed_again`): every board reads whose it is where it takes that
record, and tells who watches at a position of its own.

Measured on the owner's store, by marks alone: every one of the 155 recent conversations with no starter was opened by a message from a process with no terminal, an agent's.

## A run's own steps end with it (issue 164)

A task lists its work as steps and closes each as it goes. One that ended with some open left them in the owner's next steps for good.

- `task_graph::steps::run_of` says which steps are a run's own: a plan item its session wrote, of its own words, under the run or under nothing. One the owner added, one in a
  project, and one anybody else has put evidence on or taken over is not.
- The frame that ends a run (its report, a failure, a stop) closes them, `abandoned`, with "left open by the run". They have no shelf: the run's card tells them, unless its report
  says what was not done.
- Before it reports, a run is told once (`turn/open_steps_step.rs`), and goes on for one more call: close them, or say `Not done:`.
- Those that stood before are closed the same way, once.

The model can name one it is asked about: a search of `look.work`'s tasks lists the planned tasks and steps that match, by a word or by the id of the run that wrote them, each with the
whole id by which it closes them.

What is done once for a store is in `once.rs`: after serving, on a thread of its own, a unit at a time, with a mark in META. Each is a phase of the start's log, which holds the
list of what was closed.

## Each surface

| | now | a drawer | kept open |
|---|---|---|---|
| Ops, web | the lists | a row of buttons with their numbers, one or several; in the address | "Keep open" |
| the terminal's list | by default | `O`, then its number; `0` goes back | |
| the chat's picker, the web's palette | with nothing typed | typing looks in all, and each find says which it is in | |
| `theseus sessions`, `theseus tasks` | by default | `--show agents,quiet`; `--all` | |
| `theseus status` | what needs him and works, less the agents' | `theseus tasks --show agents` | |
| Work, web | the lists | the Inbox's own row: Done, Won't do | |
| Discord | the board, `/tasks` | a button each under `/tasks`, or `/tasks show:`; "Back to now" | |

Each has the numbers beside the names, but for Discord's board, which has the headline alone. What a list or a drawer holds is said in the same few words everywhere (`Shelf::says`).

What finished does not vanish: Ops says "3 finished since you looked", the terminal's header and Discord's board count it, and each opens it.

As data (`--json`) a list is whole, and each row says where it is listed.
