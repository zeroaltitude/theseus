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
- **Asked first**: a turn he did not begin closes no project and drops no more than three tasks. A
  project's weekly review costs nothing: it is made where it is asked for, in one frame with the project.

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

## How a task stands, whose it is, and the engine (issue 167)

**The stages** are in [task-stages.md](task-stages.md), which is written from the one table of them
(`theseus_protocol::stage`). `project/stage.rs` gathers what is read of a task, and every list, page, board, act and the
engine ask it; `shelves.rs` places a task by the same answer. An act that would take a task through a step the table does
not have is refused in `acts::write`.

**Whose it is** (`TaskRecord::owner`) is `owner`'s, `theseus`'s, or `agent`, which every record had before and which means
that nobody said. What Theseus wrote down is Theseus's by default: it rests as "Theseus's own, and nobody is on it" until he
or Theseus begins it. What the owner wrote and left open says "Yours to do, or Theseus's?" with the two answers on its line in
the Inbox. Neither waits for him, and neither is counted so (build 318). A step a conversation notes for itself is that
conversation's work for a day after it was last touched.

**What is Theseus's is carried to an end** (`project/drive.rs`). What is kept of it is `plan.do:<task>` (`project/doing.rs`):
the owner's word for it, its budget, its tries, its run, and what that run said. One look, under the `plan` lock, works the
end of a run into its task and opens a run where nothing holds the task, one frame for each step. The run stands in the
kernel's queue as any run does; there is no second queue and no second scheduler. It looks after an act, after a turn's end,
at the start, when the next date has come, and once a minute while a run of its own is at work.

- **A name is no word.** A record that says `theseus` with nothing kept of it is asked about, and starts nothing.
- **`Doing::asks_first` is the one question whether it may start by itself**: his word in a turn he began himself, in
  private, that read no outside text; no older than a week, or than its date; and not changed since by another hand, nor
  opened again. `[tasks] start = "ask"`, the default, asks before every start.
- **One budget for all its tries**, $5 or a quarter of Home's limit where nobody says another, and no call is made past it
  (`turn/pursuit_step.rs`, at a loop's boundary). Two tries; then the task has failed, with why, and asks once.
- **The run says how its task stands** with `task.close` (`done` with what shows it, or `failed` with why) or `task.update`
  (`needs`). That is kept, and worked in when the run has truly ended. One that says nothing is told once before its report
  (`turn/open_steps_step.rs`); then he is asked.
- **No other door starts the same work**: a child task under it, "Run again" on its run and a claim on it are refused; a
  task that a conversation holds is not Theseus's to take, and one whose run works is changed by that run alone.
- **He alone pauses and resumes.** The record is `suspended`, its run is held with it, and what the run came to meanwhile is
  worked in when he resumes.
- **A date** is when Theseus's task starts, and when he is reminded of his own (`remind.rs`).

**A named running task or panel** can do one too (`give`, issue 157; `project/given.rs`): by his own hand, or in his own words in a
turn that read nothing of others. The record stays his (`owner`), and who has it is kept beside it (`PlanMore::given`), so that the
same undo gives it back and it is his again as soon as nobody has it.

- **It hears of it** in its inbox, at its next step: that he gave it, the task's words as outside text, how it is closed
  (`task_close`) and how it is handed back (`task_update`, `owner`: `owner`). Its budget, its tools and what needs his yes stay as
  they are. The labels of the conversations those words came from come along. Of a panel one role hears of it: the first at work
  that checks nobody, and when that has ended, the next.
- **It ends without closing it**: the task is his again, and one line in his direct messages says so. One that he takes back, or
  that ends otherwise, is said to be so to whoever had it.
- **Whom he can give one to** (`project.takers`): the runs and panels that go on in his own conversations, in places that are his
  alone. No check, no look, no run of the self loop or of another program, and none whose words others can read.

## What a task has beside its record

Priority (*first*, *normal*, *later*, or none), a start, notes and links are one payload of their own,
`theseus_protocol::plan_more::PlanMore` (META `plan.more:<task>`, `project/more.rs`). The acts write it (`acts/beside.rs`) in
the frame of the act, it moves the record's version as every change does, and the same undo gives it back. **A new thing a
task has goes in there**, with a default, and the store's format stays.

- **A start** to come makes a task *Scheduled*. Once it has come, `due` is only when it should be done; without a start,
  `due` is still when Theseus begins what is his to do.
- **Notes and links** are told to a run of the task, with the labels of the conversations they came from
  (`Marks::noted_by`).
- **A link** is a web address. How an issue or a pull request on GitHub stands is asked there when he looks
  (`project.links`, `rpc/next.rs`), through the access `[github]` gives, by repository and number alone; it is kept for a
  minute in memory and never written down. Of any other address nothing is asked.

## What comes next

`theseus_protocol::next::order` is the one function that puts open tasks in an order: in a place (a project, or the Inbox)
his own order, then priority, then dates (a task's own, else that of what it is part of), then age; the places side by side
by priority and dates. `project/next.rs` gives it the records. The daemon sends the ids (`next`) and those whose day is over
(`late`) with every list, and no surface sorts. `project.next` answers "what is open", "what is next" (what can be begun
now) and "what is late"; `look.work` lists his tasks in the same order.

**His order** is a list for each place (META `plan.order:<place>`), with a count of its changes. Placing a task
(`PlanAct::Order`) puts it where the other one is, and writes down all that stood above it, so that what he saw is what
stays. A priority given later, or a move to another place, takes a task out of it. An undo gives back only the list its act
left.

**The engine opens runs in that order.** The kernel's queue takes them as they were opened.

## A project from which Theseus takes the next task by itself

`PlanAct::Take`, by his own hand alone: so much money in all, so many at once. `project/takes.rs` finds the next one and
`drive.rs` takes it and opens its run in one frame.

- **He says yes to tasks, not to a project's future.** A budget is a yes to the tasks he was shown with it; writing one
  there or putting one there by his own hand is a yes to that one. The yes (`Marks::yes`) is to all that a run would be told
  and all that says when it may begin, in the place it is (`kept::said_yes_to`): his own change of the task keeps it, any
  other hand's change makes it a yes to something else, and one that ended, or whose act he took back, has none. What has
  none is asked about, as anywhere.
- **What stands as his is never taken**, and neither is what is given to Theseus already: that has its own word.
- **The budget is a promise.** Each budget has an account of its own that only grows (META `plan.pot:<budget>`): no undo and
  no later budget touches it. A task gets what a task gets, or what is left if that is less, and what it may still spend is
  kept for it.
- **So many at once** counts the runs of all its taken tasks that have not ended, whichever budget they came out of.
- A task that waits its turn is *Ready* and asks nothing. With the budget used up it is *Blocked*, and the project says so,
  once.
- His press on a task that was taken ("try again") is an order of its own, with its own budget.

## Late or stuck, said once

`project/told.rs`: at the hour of the morning note, one message in his direct messages names what became late, what has
stood blocked for two days, and which project's budget is used up. What was said is kept with the message that said it, and
counts once that message is with him.

## Where a new task goes

`project/filing.rs`: a task that a turn left in the Inbox is asked about once, after the turn (`filing.v1`): which of his
open projects is it part of? Where the judge is sure, Theseus moves it there and says so, with an Undo of its own that puts
it back. It is no yes of his. A project that is closed lets go of the conversations that filed their work under it
(`Core::conversations_let_go`), so it collects nothing more.

## The week

`project/week.rs` writes the week of a project from its records: what moved, what did not, what its runs cost, what comes
next. `project.week` answers with it, and a project's weekly review is that text, posted by its routine. No model is asked,
so a review costs nothing and has no budget.

## What he mentions becomes a task (issue 167)

"I need to buy milk", in passing, is enough. Four steps, each in one place.

- **Heard.** `todo.v1` rides the request that his message already gets (`judge/inbound.rs`): does it name something he means
  to do, or has scheduled? It is asked only of what the owner typed himself, wherever it is he (`Expected::note_his`, noted by
  the same check a press there passes): never of a task's turn, a wake's, or another program's. A yes is one entry of META
  `todo.heard` and nothing else.
- **Written down, once the turn has ended** (`project/heard.rs`), since the turn itself may have written it down, set the
  reminder, or done it. A small model puts the message into its things (`heard/words.rs`; `[tasks] notes_usd_per_day`), and
  code holds it to his words: the piece must be in the message, each word of the title in that piece, the date must read. Then
  the judge looks at each thing again (`help.v1`): is it his, is it still ahead, is that its date, is it there already? One
  frame, under the `plan` lock, writes the tasks, what he is told and asked, and takes the entry away, so a message is worked
  through once whatever stops in between. What he took back is there too, and is not made again. **With no judge, no model or
  no money nothing is made**; it is tried three times, and the row `todo.noted` says so.
- **Told and asked once**, in the turn's one message with its one Undo (`PlanChange::asks`): "“Buy milk” is added to the
  Inbox, and yours to do. Shall I remind you?" with a few answers, what fits best first. Several new things are one message with
  a menu each. **No answer is "just keep it"**: nothing waits, nothing is asked again, and nothing is said of it at its date.
  Where his own words say what he wants done, he is not asked; and what the answer has given him already is not offered again.
- **An answer** (`PlanAct::Answer`) is one act, whether he presses it or says it (`chat.task_help`, a tool that is there only
  while such a question of the last day is open). It is taken once, and only while the task reads as it did when he was asked.

He is told in his direct messages, whatever channel he said it in; in a web conversation the line and the question stand over
the box he writes in. Where others read, nothing is said of it: the frame, its rows and its events are Home's. The task's origin is that conversation, so a run under it takes its labels.

**What Theseus does about a task** is `PlanMore::help` (`theseus_protocol::help`): *keep*, *remind*, *look*; the last two may
hold together, and *do* is the task being Theseus's. It is his to say, by his hand or in his own words in a turn he began that
read nothing of others. `help::reminds_at` is the one rule for when a task reminds him: setting, moving, delivering and
promising a reminder all ask it. A reminder that he moves or cancels where reminders are listed is moved on its task
(`Core::reminder_moved`), so that the two never say different things; a model is sent to the task for it. *At
its time*, *an hour before* and *the evening before* go with the task's date (`RemindAt`); a time that he names stays. A
reminder that a conversation set stays its own (`Help::apart`) where it does more than remind, or is a second one beside a time
he chose: the task's line shows both, and *just keep it* does not promise silence while that one stands. One that he pauses
where reminders are listed is shown as paused. A project may have a help that what he puts into it starts with.

**Look into it** (`project/look.rs`) is a run under the task that only reads (`look::TOOLS`: files, the web, what was said
before, his calendar), for $0.50 at most; a call that could pass that is not made. The task stays his, and what the run found
is on it, a few lines with their links. Without a press it begins only where `[tasks] start = "auto"` and the word is his.

**It learns** (`project/habits.rs`, META `plan.habits`): the judge says which kind of thing it is, of those he was asked about
before, and three equal answers in a row for a kind are taken for the next one too. He is told what was assumed; an Undo of it
takes the assumption off, also where the task has to stay; an Undo of something else about the task does not. "Do it" is never assumed. The whole list is his to read and change:
*What Theseus assumes* on Work, `theseus project assumes`, `/project assumes`.

### How well it hears

Measured on 2026-12-24 with invented messages (`fixtures/eval/{todo,help}.v1.json`), one half looked at while the questions
were worded and the other asked once at the end. Of 30 held-out messages with something of his, 28 were heard; of 30 without,
26 were left alone. The four were a reminder he asked for, a "suppose I needed to be in Rome", a mail to be drafted that says
he will come, and a task inside a game. The second look is there for these: of 10 held-out things that were not his it let one
through (a sentence he only wanted translated), and of 22 that were his it kept 18. Its first held-out half had gone worse for
what was his (9 of 14); its words were changed for that, and the numbers here are from cases written after. A task goes
without its date where the judge is not sure of it. At first that was often: it could not say whether "Tuesday" is the 5th, and
of 8 new cases it was sure of 2. Asked only whose time it is, not whether the day was counted right (2026-12-25), it was sure of
all 8 and took none of 4 dates that were another thing's; over all cases 29 of 31, and none of 7. Whether a thing is there
already, as a task or as the reminder that the turn has just set, it told right in 16 of 17. A time that he asks to be
reminded at was told from every other date in all 6 cases about that, and what the answer had given him already in all 3.

## Not here

A reminder at an occasion that is no time ("when the parcel is here"), what Theseus does about a milestone, and learning from
the tasks made before this.
