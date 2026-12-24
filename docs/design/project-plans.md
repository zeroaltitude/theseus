# What the owner plans, and how it changes (issue 157, step 2)

He manages his tasks and projects from the web, his direct messages and the terminal, and Theseus changes them too, where
he asks or it helps. There is one way for all of it.

## Three kinds of task record

- **Planned**: a project, a milestone, or a task with no run of its own whose way up reaches a project or the Inbox and
  meets no run (`project/planned.rs`).
- **Loose**: a task a conversation noted for itself, in no project. It stands in the owner's Inbox and in that
  conversation's checklist, and it is his (below). When it is moved or reopened, or he edits it or puts something under it,
  it is *taken up*: planned from then on, with an entry in its history, and still at its place in the checklist, so that a
  step's number never comes to mean another step.
- **Runs**, their own steps, and the self loop's list: never planned.

## Whose it is: one question

`project/planned.rs`, `whose(record)`, answers **His**, **Runs** or **Agents** (issue 169). `shelves.rs` asks it for where a
record is listed, on every surface, and `project/asked.rs` (`is_act`) asks it for which way a tool's change of it goes. So
what stands in a list of his is never changed without his being told, whoever wrote it down. It was two questions once:
the Inbox showed a conversation's own tasks, the acts asked whether a record hangs in his plan, and two of them were closed
in one evening with no word and no Undo. `tests_shelves` holds the two answers together over every kind of record.

- **His**: what is planned; what a conversation of his noted for itself; what an agent wrote and he took over.
- **Runs**: a run, and the steps it wrote for itself. Its card tells them, and they end with it.
- **Agents**: what an agent's conversation noted for itself, and everything on the self loop's list. It is in the drawer
  Agents, and its own tools change it quietly; what the loop asks him stands under Needs you with a card of the loop's own. The moment a person has that conversation open, or writes in it, it is his.

Three things a tool does to a task of his are no act:

- **Writing one down** for the conversation's own use changes nothing that stood there. It is listed with where it came
  from.
- **What the same turn wrote down** is that turn's working list until the turn ends: a turn that lists three steps and
  ticks them off tells him nothing. What it leaves open is in the Inbox, and the next change is told.
- **Who works on it**: a claim, and that a step has begun (`Done::work`).

One from before a record said who worded it (2026-10) keeps its card for a change of its objective and for abandoning it:
his yes is asked first.

The **Inbox** is no record. A task in it has the parent `tsk_inbox`, which nothing else has, so a reader that does not
know it takes the task to be in no project, which it is.

## The one rule

`project/acts.rs`, `write(act, hand)`: **the act is done, whoever may do it at all; and what was not done by the owner's
own hand, he is told, and can take back.**

- An act (`theseus_protocol::plan::PlanAct`) is New, Add, Edit, Done, Drop (he reads "Won't do": `plan::DROP`),
  Reopen, Move, Close or Undo. It is worked out on a copy of the records, and the *result* is judged: nothing ended over an open part, no circle over "part of" and
  "waits for", eight deep at most, no run at work under what ends. No act has rules of its own about these.
- The frame holds the changed records, what gives them back, and, for another's hand, his line. There is no way to write
  the first and not the last.
- **Undo** is one record a turn (`plan.undo:und_<turn>`): for each task what it was before the turn's first change and what
  it is after its last. A press gives back exactly what these acts changed, task by task: one that somebody changed since
  stays as it is and is named, and where he changed a task between two acts of a turn, it goes back to what he made of it.
  What it would end over something still open stays and is named. A task whose old place has ended goes to the Inbox. A taken-up task stays in the Inbox.
- **Told** (`plan.changes`): what each task has become since the turn began, in one line; what a turn did and took back
  itself is not in it. In a turn his own message began in his direct messages, one message says it, with Undo, and a later
  act writes the same message again; it counts as told when that message's own receipt says it was sent, and not before.
  In a web conversation the line stands over the box he writes in. Everything else is in *Changed since you looked*, on
  Work, in `theseus project` and in `/project inbox`, until he has seen it as it is.
- **Asked first**: a turn he did not begin closes no project and drops no more than three tasks. What costs keeps the
  approval it had: a project's weekly review, which is made only where it is asked for, in one frame with the project.

## The doors

`project.act` is the surfaces' call, and `project.create`, `.item.add`, `.item.close` and `.close` are the same act
written out (`rpc/plan.rs`). A model's tools (`task.update`, `.split`, `.close`, `.create` without a brief, `plan_step`,
the chat's item tools) ask one thing first, whether what they change is his or where they put something is planned
(`project/asked.rs`); if so it is an act, and their old code does not run. One lock, `plan`, is held over the question and
the frame. `Done::row` refuses to write a record of his any other way, and `tests_plan_doors` keeps the list of the files
that write a task's record at all, each with why it is no other door.

In a place that others read a conversation goes on with its own list; he is told of it in *Changed since you looked*, and
nothing of that is said there.

Private words stay private: in a turn whose words go where others read, planned tasks are taken out of the list before any
name is looked up. The commands and the message are his direct messages' alone.

## What is stored

No record changed its shape. New META keys: `plan.undo:<id>`; `plan.changes`, the lines (all he has still to be told, all of
the last three weeks, and 300 at the least); `plan.owed`: the projects and milestones whose reminders have still to follow
an act, so that a start finishes what a stop cut off and touches no other reminder; and `plan.marks:<task>`: how many acts have changed the task, so that an undo
knows whether the plan is as it left it also where somebody changed it and changed it back, and whose words its goal and
what done means are, apart.

## Not here

Order by hand, pausing, starting a task's run from the plan, reminders for a plain task's date, and a posture on a task
(issue 167): the free place at the right of its line is for that.
