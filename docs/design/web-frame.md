# The web pages' frame, the Work page and the kinds of work

Issues 158 (the clean pages use the whole width) and 157, step 1 (the Work page, which only shows). Code: `cockpit/src/simple/`.

## 1. One rule: a page is a path

A page is a path: a list, the thing chosen in it, that thing's detail, a second thing. An **arrangement** says how many steps of the path are in sight.

| arrangement | when | what is in sight |
|---|---|---|
| phone | narrower than 700 | one step; the sections are at the foot of the screen |
| tall | higher than 5:4, and narrower than 2,300 | the lists above, the open thing below |
| compact | up to 1,640 | two columns |
| wide | up to 2,300 | three |
| extra | from 2,300, and one column more from 3,100 | four, two things open |

`frame/arrange.ts` decides it, in one pure function, from the room the frame has, not from the window: a split window and a side panel are right too. `Shell.tsx` writes it on the frame as `data-arr`. `frame.css` holds
each page's columns for each arrangement. Everything inside a column is a container query on that column, so a part looks the same in a column of a given width wherever the column is.

Why the page's level is decided in code and not by a container query: the same answer is needed in code (how many things can be open, which widths are kept), and one function can be tested at every size without a browser.

- A column with a grip can be dragged, or moved with the arrow keys. Its width is kept in that browser, one set for each arrangement (`cockpit.cols.<page>.<arrangement>`): names of columns and pixels, nothing else.
- `z`, or a column's own button, gives the column the whole width. `z` again or Escape gives it back.
- Running text stops at about 75 characters (`--measure`). More room becomes more columns.
- **A number opens what it counts.** The owner, 2026-12-22: some numbers were links and some were not. A number that counts things is a button, and it opens exactly those things: the list it opens has as many lines as the
  number says. Where a list holds more than the number (finished in seven days, and before), the ones counted come first and the others stand under a heading of their own. Take the number from the list, never from a second
  count: a cap, a saved filter or a line kept for a moment must not make them differ. A number that opens nothing (money, a share) is not drawn as a button. `test/simple-pages.test.ts` presses them on
  Work, Ops, Telemetry, Benchmarks and Memories, by pointer and by keyboard, and counts the lines.
- The first column of a page of lists lies on the page's own ground with no card round it. What is open is what is bright, by day and by night.

## 2. The Work page

It reads five things (`project.list`, `project.show` for the chosen project alone, `project.attachments`, `task.list`, the page's one `work.watch`), again when Theseus says something changed and after a reconnect. It changes one thing, by a press: the project a conversation files its work under ([project-filing.md](project-filing.md)). The address
holds ids only; the words of a search stay in the page.

`work/model.ts` is its one reading, `work/outline.ts` the project's outline. What they hold to:

- **State** is read from the execution where there is one. A record calls a cancelled task "suspended".
- **Waiting and working.** A task marked blocked or waiting for a person waits for the owner, also when its run has ended, and what waits for him is not listed as working too; a run that is queued does not
  work yet. A task that was begun works while the one who holds it does, or a run under it, and is paused when nobody does; one that a listed run holds is not counted beside it. Where a conversation holds a task, Ops counts the conversation
  and this page, which lists none, the task.
- **Cost** is each listed run's own session cost, once. It says how many runs are not listed (`tasks_more`), have no cost on record, or are filed under another project now. If no listed run can be joined there is no
  number. There is no total across projects.
- **Next** is the next open milestone with a date, and says when that has passed. Nothing on the page says "ready".
- **Who started it** is the daemon's word, else its mark, else "not known". An absent mark is never "not Theseus": old records carry none.
- **Finished** is ordered by the end time where there is one, else by the last update, and says which. Of review it says only what the daemon has marked.
- **Search** runs over the whole `task.list` in the page: the daemon's filtered read leaves out a task with no run.

The outline draws the project's course: a line through its milestones by date, with today marked on it, and the work under each. One drawing for what is late, next and behind, at any width.

### Ops in the same frame

Ops keeps its lists, its acts and its keys. On a wide screen a conversation and its details stand side by side; from 2,300 (and on a tall one) the
lists stand in two columns, and from 2,300 a second thing can be kept open beside the first (`?beside=`). The page's
keys belong to the one that is lit. What is typed to a session and not sent belongs to the session and not to the box (`lib/composing.ts`), so a changed window or another choice loses no words. It is in the page's memory only.

## 3. The kinds

The owner, 2026-12-22, on the first look: "I can't tell exactly what I'm looking at in some cases." The answer is one table, with a word, a shape, a colour by day and by night, a sign for a terminal, a sign for Discord, and a meaning for each kind. It is written once, in Rust (`crates/theseus-protocol/src/work/kinds.rs`); the protocol's `ts` test writes `protocol.gen/KindTable.ts` from it, and `lib/kinds.ts` adds what only a page needs.

A **task** is something to be done, written down (a record with no session). A **subtask** is a task under a task. A **run** is one go at it by Theseus or an agent: it has a session and a cost (the protocol still calls it a
task). A **role** is a run in a panel, a **weekly review** a run of a project's review routine.

Kind and state never share a sign. The tile that leads a row is the kind; the circle and its word are the state. Amber, teal, green and rose belong to states, and `test/kinds.test.ts` keeps every kind's colour away from them.

In a terminal the sign (`▷` a run, `♙` a role, `⧉` a panel) follows the state's mark, in lists wide enough for both, and the help overlay has the legend. On Discord it is an emoji of its own
(`👤` a role, `▶️` a run, `📁` a project): a task's card says its kind before its state. The board's plain rows, all of them runs, carry the state's mark alone.

## 4. How it is looked at

`cockpit/test/stand-in/` has a made-up Theseus (`data.ts`, `record.ts`), a server that answers the page's protocol from it, and a real browser driven over its own DevTools socket: no package was added.

- `npm run look` takes pictures of the build; `--serve PORT` opens it for a person; `--daemon SOCKET` lets a scratch daemon of your own answer the rest, for the pages' other tabs.
- `test/simple-pages.test.ts` opens every page at the eleven sizes of issue 158's table, by day and by night, leaves the pictures in `cockpit/shots/`, and fails on an empty margin, a page that scrolls sideways, a line too long,
  words that do not stand out, or a complaint in the browser. It also walks through the Work page and fails if it asks for anything but its reads, or asks anyone else. Each page also names what must be in
  sight on it (`sightOf`), so a box that shrank to nothing is found. With no Chrome it says so and is skipped: the worker machine that runs the gate has none, so run the precheck on a machine that does.
