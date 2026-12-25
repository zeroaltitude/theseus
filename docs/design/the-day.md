# Seen, moved, and the day (issues 157 and 167)

How the owner moves his work, and how a day is told. What an act is, and what a task's stage is, are in
[project-plans.md](project-plans.md) and [task-stages.md](task-stages.md); nothing here is a second way to either.

## A task in the hand

`cockpit/src/plan/drag.ts` decides what a drop does and says it; `Drag.tsx` is the hand, on Work and on Ops. A drop **is** the
act a button sends: `move` onto a project, a milestone, the Inbox or another task, `order` between two lines.

- **A mouse takes the line, a finger its grip.** A finger that rests on a line while he reads, or scrolls the page, moves
  nothing. A long press was tried on paper and dropped for that.
- **What he was shown is what is done.** The words beside the pointer say what letting go does; the lists stand still while he
  holds a task (`useStill`); a scroll under a still pointer is looked at again, and what is under the pointer as he lets go has
  to be what he was last shown. The act carries the version of what he holds, of where it goes and of all above that, from the
  records that are drawn, so one that changed on another page refuses it and is said.
- **What the daemon counts as his can be taken** (`TaskListResult::stages` has it), and nothing else: no run, no agent's step.
  Of several chosen, all go or none. A line drawn from another reading of the task than the one a drop is decided by cannot be
  taken for that moment (`useLine`).
- Where no project is in sight (a phone, Ops), a bar of places comes while a task is held.
- **Without dragging**: Alt with the arrows and Home, *Up*, *Down* and *To the top* on the task's page, and *Move to…*.

On a line are its priority, its dates and what Theseus does about it; under the pointer or by keyboard how soon, when, *Look into
it* and *Done* are one press each (`Quick.tsx`), and on its page all of it.

The lists draw the daemon's one order (`next`). A line that an act has just ended is in that order no more, and keeps its place
while the page is open (`keepPlaces`).

## The day

`project::today` (core) puts together, for today and up to 13 days after it, his calendar's events, his tasks and milestones by
when they start and are due, and his own reminders; and for today what is late, what Theseus works on and what asks him. Each
task comes with its stage and what Theseus does about it, in a few words. It asks no model, reads no clock and stores nothing.
`project.today` is the owner's in person alone: an agent's process and a shared place are refused before anything is read.

- **Each thing once**: a dated task's reminder is the task; an event that is in two calendars is one line, two of one calendar
  are two. A task that starts and is due on one day is one line with both times, and from its start on that it is due.
- **What Theseus does is what he answered** (`PlanMore::help`, [project-plans.md](project-plans.md)): a task is also on the day he
  is reminded of it, one that is looked into is worked on, and one he only keeps is on its day and never late. A start is no
  reminder.
- **Every reminder that will come is said**, also one that a conversation set for a task: on that task's line, and as a line of
  its own where the task is paused or is late and only kept. One that he has paused is promised nowhere.
- **A calendar that could not be read** says so and gives no events, also not those it knew before; and then no day is called
  free, only "nothing is known to be on".
- Drawn by Work (*Today*, with the week), `theseus project today`, `/project today`, and the morning note.
- In chat it is two reads the model has already, the tracker's and the calendar tool's, each with its own marks on whose words
  it holds. The day as one answer is in no tool, because it would lose them.
- An event is not moved here. Theseus writes into the calendar only when it is asked for that very thing.

## The morning note

`initiative/morning_day.rs` sets the day under what the persona says. No model is told any of it, not even that a calendar
failed; on a day that has nothing else to say, none is asked.

- **It comes** for an event of today, a task or milestone whose day it is, or what is late or stuck and was not said before
  (`project/told.rs`: once each, and one a day of what has stood untouched for a month). What goes on, what asks him and what was
  late before do not bring one; they stand in one that comes anyway, what is late as a number. Of what he only keeps it says
  nothing at all.
- **It is that day's look** at what is late or stuck: the note marks it with itself, and no message of its own follows. Where no
  note can go (a persona that sends none, or a day whose note failed), that message goes when the note's hours are over.
- **Once a day**: the day's mark is in the post's own frame. From `[initiative] morning_hour` for six hours, so that a machine
  that slept still tells the day, and an evening does not.
- The lines are read after the model has spoken; what is over, has gone off or is paused is not in them.
- **It fits one message** (`fitted`): the night's own lines, each with its Undo, go first; then the day; the starts and ends of
  builds have what room is left, and what had none is in the next note. Titles are cut, and lines that are left out are counted.
- It goes to his direct messages wherever his notices go, and its text is in no ledger row and no receipt
  (`outbox::PRIVATE_KEY`).

## The drawers he keeps open

`list.kept` holds which, `list.keep` changes one at a time, so that two pages do not take back what the other did. The web, the
full screen, `theseus tasks` and `/tasks` draw them under what is now. It is told to him alone: in a place that others read, a
list is drawn without them and says nothing of keeping. On Discord several stand open at once; which are open is in each
button's own id, so a message from before still works.

## Where a card says its task belongs

`Shared::task_places` (Discord) gives the words of `plan::place` for a card in a place that is his alone, judged by the place the
card is **drawn in**: the board of his direct messages may lie in another channel. Anywhere else nothing is said, since a
project's name is his own word.
