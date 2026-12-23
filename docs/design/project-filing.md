# Which project a conversation files its work under (issue 157, the first slice of step 2)

A conversation can be attached to a project. From then on what it starts is marked as that project's, and each of its
requests ends with the project's slice (`project::slice`). The owner found his own conversation attached to a project of
an old release, with everything he started filed there, and no way to see it or to change it but one command. This is
how it is seen, who changes it, and why it stays where he put it.

## The rules

- **He changes it, in person.** `project.attach` is judged by `places::owner_in_person_of`
  (`rpc/project_attach.rs`, `judge_attach`): his own terminal, the web UI, or his direct messages. An agent's process, a
  job, another program and a page no process can be found behind are refused on every surface, and so is a channel, one
  bound private too. His 📌 on a task's own thread, which hangs in a private channel, is not this call: the binding has
  matched the press to him and to that task, and `Core::project_pin`, on no wire, files that task while it is in none.
- **Nothing else changes it.** The matcher that attached a conversation when Jev was sure is gone: the question is not
  asked, so no project's title goes to Jev for it, and an answer to one asked before, landing late, comes to nothing
  (`judge/onto/decide.rs`). The model's `project.attach` writes nothing: it checks the project it names and gives the
  model the words and the control the owner presses (`project_tool.rs`).
- **A change names what it replaces.** `was` is the project shown when he decided, or `none`. It is compared under the
  session's lock, in the frame that writes the change. Of two changes from one look one is refused, in words, and so is
  a page's drawn before. A change that does not say is refused. What he types is a new intent: the terminal and Discord
  read what is there and name that.
- **Onto an open project, for a conversation only he reads.** The project is read again under its own lock (a session's
  lock, then a task's), so a close and an attach cannot both win. Detaching needs neither: a conversation under a closed
  project, or one whose record is gone, or one that others can read by now, can always be taken out. The other way
  round, a task that has been shown a project (it is in one, was in one, or hangs under one's plan) does not have its
  report moved to where others read, and a conversation that others can read
  by now carries nothing of its project in its requests.
- **Future work only.** Tasks already started keep their mark, a weekly review goes on, and what was said stays said.
  Every surface says so beside the result (`projects::FUTURE_ONLY`).

## Seeing it

`project.attachments` is a read: one conversation's project (by its id, the end of it, or a private one's title), or the
private conversations, the one used last first. Never look with the change: with no project named it detaches. A shared
conversation is listed only while it is attached, so that it can be taken out. The answer to a change is one sentence,
written once (`projects::attach_said`), which the three surfaces show as it is.

- **Web:** one control, `components/Filing.tsx`: on a session's page, in Ops's details, and on Work under
  Conversations, where no run is needed. A drop and a bulk attach on the Ship's page use the same call.
- **Discord:** `/project show`, `attach` and `detach`, in his direct messages, answered to him alone
  (`runtime/project_file.rs`). Anywhere else they say so and ask nothing, and their options complete to nothing.
- **Terminal:** `theseus project attached [SESSION]`, `attach`, `detach`; bare `theseus project` lists the attached
  ones under the projects.

Each change is one frame: the session's record and a `session.project` row, which hold ids and no title, and a
notification of the same name, on which an open page reads again.

## After a detach

The old project is in no later request of that conversation:

- its slice, and its part of the task view: a plan is shown to a conversation only while it is attached there, wherever
  its records were made (`task_graph::filed`). The projects he makes have Home as their origin, so his own conversation
  was shown them all. A task that runs, and its own checklist, are still shown;
- in a turn that was running: the next call is made without both (`turn/now_step.rs`, `now_stale`), and without the
  project's item tools, whose words name it (`unfiled`). A late call of one is refused.

What the conversation said about the project before is its history, and stays.

## Who is on the other side of the web page

The page is judged by the process that holds its connection (`peer_proc`). Measured on 2026-12-23 on the owner's machine
with a scratch daemon: Windows does not reach a loopback port of WSL there, so no page is opened that way; the two ways
that work, a browser on the machine and a forwarded port, are both known as his. An unknown one may read, as before, and
changes nothing.

## Not here

New, Add, Edit, Done, close, move, pause and the weekly review are later slices. No stored record changed its shape.
