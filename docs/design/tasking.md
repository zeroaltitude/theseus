# Tasking: a promise is kept by something that runs (issue 73)

*Phase 1, the promise rule, Phase 2, the pursuit, and Phase 3's re-ask check, as built (Phase 1b widened the reader).
Jev's part of Phase 3 (an inbound yes, `loop.v2` acting at the last stop) is designed and not built.*

## Why

A reply in the owner's DM ended on "I'll continue with item 2 next." Nothing was behind the sentence: the turn had
written four plan items, and no code runs a plan item. The turn's one stop nudge was already spent, the promise
table had no "continue" in it, and the table only counted rows. Nothing ran for 68 minutes, until the owner asked.

## The rule

A turn in a private place that ends on a promise of undone work must end with something behind it. Code:
`crates/theseus-core/src/turn/promise_step.rs`, the reader in `crates/theseus-core/src/initiative/promise.rs`.

- **What is read: the closing words.** The text the turn wrote after its last tool call and after the last harness
  note it answered (`model_call.rs` marks where they begin). "I'll check X", said just before the call that checks
  X, is work done, not a promise. The reader cuts sentences, drops fenced code, quoted lines, code spans and quoted
  strings, skips questions, sentences that wait on the person ("tell me", "if you", "say the word", "your
  yes", "up to you", "happy to", "with your") and sentences of conduct ("from now on", "I'll wait", "I'll
  remember"), and finds a promise by a phrase of its table ("I'll continue", "I'll start", "I'll begin", "next,
  I'll", "I'll tell you what", and the old follow-up phrases), by "I'll … next", or (Phase 1b) by the broad
  forms: any "I'll"/"I will" and a word, "I'm going to", "let me" and a word but "know", "will do", "on it", a
  sentence that begins "starting", "continuing" or "moving on to", and "I'm (now) starting, working on, about
  to". The last promising sentence is the one quoted. It is free and deterministic, so the rule holds with Jev
  down.
- **Why the broad forms (Phase 1b).** Phase 0 labelled 725 closings since 10-18 (32 promises). The table alone
  kept 8 of the 32 (precision 53%); the broad reader, pre-registered before any error analysis, keeps 26 (recall
  81%, precision 30%; on the held-out half 85% and 26%). About 13 hits a week, two in three of them not promises:
  each costs the guard's one more call, which the model answers with `none` (below).
- **What is behind it:** a wake, a watch, a task or a routine the turn set, or a wake it moved
  (`Pending::scheduled`; a routine while it holds a wake that is not paused); a call or budget question of the
  turn waiting on the operator; a job of the turn still running, or one that ended while it ran (its result
  starts the next turn); in a task, a wake the task holds. **A plan item is behind nothing.** The stop nudge asks
  the same question before it asks Jev (issue 79): on 2026-12-05 a turn that had set its wake with `wake.at` was
  nudged anyway and posted its reply twice. A backed stop is not nudged; Jev judges it after the turn, in shadow.
- **The guard**, once a turn, at a stop with no tool calls, after the stop nudge, the end note, the doubt note and
  the deliverable hint, under `may_continue`: one harness node (`harness:promise`, a constant text that quotes
  nothing of the model's) and its `promise.guarded` row in one frame, and one more model call. The model starts a
  task, sets a wake, or says it stopped; or, when its message promised nothing, answers with the one word `none`
  (Phase 1b's decline): that answer was the harness's, so it is posted nowhere, the turn's output is the reply as
  it was, no line shows, the cockpit's transcript shows neither the guard's line nor the answer (`declinedNodes`,
  in `cockpit/src/lib/nudge.ts`: the first assistant message after the guard, the harness's own lines allowed
  between), and nothing is counted kept or unkept. An answer after another tool call is no
  decline. (`theseus history` and the terminal UI show the session's nodes as stored, the answer included.)
- **The fallback wake.** A promise still unbacked where the turn ends (the guard spent, a strict loop cap, a
  `progress_stop`, which is never sent back to work, or an answer of the turn cut at the window, after which no
  request of the turn may grow) gets a one-shot wake 15 minutes out on its conversation,
  quoting the sentence (`wake::set_for_promise`). One at a time a conversation (a newer one replaces it), within
  `[kernel] max_wakes`, and at most two in a row: a turn a promise wake started is the next of its run. In a task the
  wake parks it (37b) instead of letting it report.
- **Where it does not act:** a shared place, a one-run daemon (`theseus --spawn ask`) or a `--stdio` one (no wake
  of theirs fires), `[initiative] promise_guard = false`, or a session whose `session.nudge` is off. There the
  promise is counted, as before.

## What it records and shows

- `promise.guarded` (new): the sentence, its phrase, `by: closing_words`, the loop, and `loop.v2`'s live verdict on
  the same stop when the stop nudge asked for one, marked `shadow`.
- `promise.kept` / `promise.unkept`: as before, now with the sentence, `by`, `guarded`, and for unkept the outcome
  (`wake`, `stopped`, `unbacked`), the harness's wake and why none was set. A declined guard writes neither: the
  turn's `promised` says `declined`, and its line is never shown (`TurnPromise::shown`, `promiseShown`).
- The result's `promised` (`theseus_protocol::nudge::TurnPromise`), on `turn.ended` too, when the harness acted:
  the quiet line under the reply on every surface (`harness_lines`; the cockpit's `promiseLine` mirrors it):
  `Promised "I'll continue with item 2 next": a wake is set for 16:41.`, or `…: kept: task 4f2a1b started.`
- `work.digest` counts the window's guarded and unkept promises (`🤝 promises: guarded 2 · unkept 1 (a wake set
  for 1)`), and `theseus status`'s header the unkept ones since the store's look. The morning note keeps its count.

## Jev, in shadow

`loop.v2`'s `announced_unfinished` is the rule's second signal. Phase 1 acts only on the reader. The guard's row
carries the stop's live verdict, and a guarded turn's last stop is judged after the turn in shadow, as a nudged
turn's is (`Nudge::judged_last`), so Phase 0's replay can compare the two. Acting on it at the last stop is Phase 3.

## Thin guidance

A task's plan guide (`PLAN_GUIDE`, in its brief) says that a plan that outlasts the turn needs a task for the rest or
a wake. `task_create`'s own text and the system block's plan note are left as they were: the default request sits
within a few tokens of the limit `tests_books` and `tests_budget_loop` give it ($1.40 against a 128,000-token output
reservation), so any sentence there moves those tests, and the rule, not a sentence, is what keeps the promise.

## Tests

`tests_promise_guard.rs` (the guard, the fallback wake and its turn, the task's park, the shared place, the sentences
that wait, the rule off, the progress stop, one at a time, two in a row; issue 79's wake set before the promise,
moved wake and routine; Phase 1b's decline), `tests_issue73.rs` (the afternoon replayed:
the guard fires once; branch A keeps the promise with a wake, branch B gets the harness's wake, whose turn quotes
it; the corpus's negatives fire nothing), the reader's table in `initiative/promise.rs`, and
`crates/theseusd/tests/promise_guard.rs` (a socket daemon and a one-run ask).

## Phase 2: the pursuit (the owner's yes, pursued to its end)

Code: `crates/theseus-core/src/pursuit.rs` (the record, the yes, the limits, the lines' words),
`turn/pursuit_step.rs` (the driver at a turn's end), `pursuit_lines.rs` (the conversation's lines), `[tasks] pursue`
(`config/tasks.rs`, on by default).

- **Opening.** `task_create` with `pursue: true` and `approval`, the owner's yes quoted exactly. The quote must match
  one message of the conversation, and that message must be the owner's own (its `said.<node>` mark): the yes on
  the record is provable, not the model's say-so. A shared place, a pursuit opening a pursuit, a fourth open pursuit
  in one conversation or a seventh in all are refused with the reason; the same yes quoted again is told the pursuit
  it opened, and a yes whose pursuit ended opens no other (a new pursuit needs a new yes). `plan` becomes plan items under the pursuit's record, in the frame that opens it; `lane` and `scope`
  ride its record. The budget is `budget_usd`, else a sum the yes names ("Please do, $40"), else the task default
  (a quarter of what the conversation has left). The brief opens with the yes and the rule: don't ask whether to
  start or continue; ask only about what the yes did not cover (merging, installing, restarting), a choice that
  changes what is built, or spend past the budget, with `owner_ask`.
- **The record:** META `pursuit.<task session>` (no store-format step): the yes and the reply it answered, scope,
  lane, budget, state (`in_progress`, `waiting_human`, `ended`), and the driver's counters.
- **The driver.** A pursuit's turn that would end and report (nothing to wait on) is decided at its end, with the
  turn's guard held, just before `task_end`:
  1. it closed itself (`task_close` on its own record: done, or abandoned, which reads `failed`): it reports, once;
  2. it spent its budget: it waits on the owner ("▶️ adds $10 and goes on; 🛑 stops it"). It asks before it goes
     past the budget: a call whose reservation (its worst case) could carry the spend past it is not made, and at each
     loop boundary, where a held task parks, a pursuit whose spend reached its budget stops (`pursuit_budget`). The
     kernel's own carve and hard multiple stand beside it, as for any task;
  3. its 40 driven turns of the day are spent, or 3 idle turns in a row, or delay.v1's adviser (asked on the second
     idle turn, `DelayKind::Pursuit`) said stop: it waits on one named question;
  4. otherwise a one-shot wake on its own execution, 60 s out after a turn that moved (a plan item closed, a file
     written, a command run), 5 minutes after one that did not; the task parks on it (37b) instead of reporting,
     and the wake's turn reads the yes, the plan done, the spend, the adviser's course, and the rule again.
  A failed turn (a provider's, transient) is tried again 1, 5 and 15 minutes out; past that, or for any other failure
  but a stop, the day's line or a budget's hard stop, it waits on the owner, naming it. Those three end the task, which
  reports as before, and the pursuit with it (`failed`). Each decision is taken under the task's lock against the
  record as it stands and written at once: a Stop that landed meanwhile (its cancel closes the pursuit under the same
  lock) wins, and nothing is written over it.
- **Waiting on the owner** is the task hold (`task.paused.<session>`): his ▶️ (`task.resume`) goes on, in the
  resume's own frame: the record is `in_progress` again with a fresh count, and after a budget question $10 more, from
  that moment (`pursuit::resumed`). His 🛑 stops it. The board shows it paused,
  and the line names the question. (A real `owner_ask` card raised by the harness, which would read
  `waiting_human` on the board, needs a node-less card in the confirm path and the answer delivered as a node:
  not built.)
- **Ending.** The owner's Stop (`/cancel`, `theseus cancel`, 🛑's Yes, `/stop all:true`) closes the pursuit
  `abandoned` in the cancel's own frame, under the task's lock: its record, its graph record (a cancel alone leaves
  a task reading `suspended`) and its `pursuit.ended` row. `task_close` on a pursuit from its conversation stops its
  session too (spawned after the tool's frame); a pursuit that closes itself is not cancelled, its turn reports.
- **After a restart.** Its wakes, record and execution are in the WAL. Once after serving (off the start path), a
  pursuit in progress whose task is parked on input with nothing to wake it gets its next turn, and a record still
  open beside a task that ended is closed as the task ended (`catch_up`), so it backs no promise and holds no slot.
- **What the owner sees.** One line to the conversation per change of state (opened with its budget and lane, an
  item done at most one per 5 minutes, waiting on you, going on, done, stopped; only waiting and ending ping, the
  rest are `quiet`), each a `notice` that
  names the task's work, so ⏸, ▶️ and 🛑 on it act on the task (`fold_note.rs` registers it). Its task view says
  `purpose: pursuit`: the agenda keeps it (`▶ Tide card · 2 of 4 done · next: …`), `theseus status` counts
  `▶ N pursuing`, and the driver's own wakes are on no list (`wake::is_pursuit`). A promise of its conversation
  while it goes on is backed by it (`pursuit::driving`).
- **Rows:** `pursuit.opened`, `pursuit.driven` (progress, idle, items, next turn, the adviser's course),
  `pursuit.asked`, `pursuit.ended`.
- **Not built here:** the "listed, nothing runs it" label for plan items, the cockpit's ▶ row, the Discord board's
  ▶ mark, and a `blocked` state; Phase 3's inbound yes. The re-ask check is Phase 3's, below.

Tests: `tests_pursuit.rs` (the yes opens one pursuit with its plan, lane and budget; four items driven to done with
no word from the owner and one report; a stall waits on one named question and ▶️ goes on; Stop closes it
`abandoned`; the same yes twice; no pursuit without the owner's yes, in a shared place or with the switch off; an
open pursuit backs its conversation's promise), and the unit tests in `pursuit.rs` and `pursuit_lines.rs`.

## Phase 3: the re-ask check (once he said yes, no asking again)

Code: `crates/theseus-core/src/turn/reask_step.rs`, the reader in `crates/theseus-core/src/initiative/reask.rs`,
`pursuit::going_here`.

- **What the replay measured** (read only, the owner's Discord conversations from 10-18 to 12-06; private case files
  outside the repository, labels by two blind raters and a blind adjudicator, κ 0.92 on the closings):
  - after 50 approvals (26 yeses, 24 asks for work), the agent asked again 25 times, after 20 of them: about four a
    week. 7 came in the approval's own turn; the rest later (median 4 minutes after it, up to 10 hours), most after
    he had written again;
  - 23 of the 25 were about work a pursuit carries: 11 asked to go on to the next step, 7 to pick stalled or cut-off
    work back up, 5 how to run it. 14 were offers ("I can … if you want"), 9 options, 2 direct questions;
  - so phrases cannot find them: the best pre-registered phrase reader kept 7 of 25 at a precision of 18%, and a
    reader of his yes found 13 of the 50 approvals at a precision of 72%. Telling a re-ask from a new question takes
    what he said yes to.
- **The rule.** While a pursuit carries his yes and goes on (`going_here`: the turn is its own, or of the conversation
  that opened it; not while one of them waits on him, by its record, by his pause, or by a card or a budget question
  of its task), a reply whose stop message (the loop that just answered) puts a question or an offer to him is held
  once, at a stop with no tool calls, first among the stop's notes, under `may_continue`, with `[tasks] pursue` on,
  outside a shared place and with the session's nudges not off. The reader takes every question or offer (the
  sentences the promise reader skips as waiting on the person); the model, which reads the conversation, decides.
  Measured on the labelled replies after that choice: it finds 23 of the 25 re-asks (17 are offers with no question
  mark), and fires on 53 of 54 new questions and on 41 of 74 replies that asked nothing (a sentence of scope such as
  "nothing ships without your yes"); each such hold is one more call, answered `new`. While a pursuit goes on, most of
  its conversation's replies pay that call.
- **The hold.** One harness node (`harness:reask`, a constant text) and its `reask.held` row in one frame, and one
  more model call. The held words leave the turn's output and its post. The model writes its reply again without
  the question and goes on (in the pursuit's own turn, it takes the step), or answers the one word `new` when its
  message asks nothing of the kind (no question to him, or one his yes did not cover: merging, installing,
  restarting, a choice that changes what is built, spending past the budget, other work). The answer is read at the
  very next stop, before any other note of that stop (an end note, the deliverable hint) can send the turn on: a
  `new` brings the held message back as it was, in the output, the post and the places, `reask.passed` says so, and
  the `new` goes nowhere. A question asked again after the hold goes out: the turn's last words always do.
- **What a place shows.** Discord streams each loop's words as they come, a task's channel too, and edits them when
  told again; nothing deletes a message. So the hold tells every place the loop's words once more
  (`model.answered`, `fact::initiative::LoopRetold`): `(Withdrawn: it asked again about work you had already said
  yes to.)`, and a pass tells them the words again. A conversation's post carries `withdrawn` too, and
  `outbox::reply_texts` puts the same line under the held loop's key, so the post that ends the turn keeps it. A held
  message long enough to stream in several parts keeps its later parts. The cockpit's transcript keeps the held
  message, marked "withdrawn", and shows neither the guard nor a `new` (`heldNodes`, `declinedNodes` in
  `cockpit/src/lib/nudge.ts`). The terminal UI adds the withdrawal as a line after the streamed words; the CLI's
  live text and `theseus history` show the nodes as they streamed and as stored.
- **What it does not cover.** A yes the agent never turns into a pursuit: with no pursuit, his yes is on no record
  the code can read, and the replay found no phrase rule that recovers it. Jev's inbound yes (designed above, shadow
  first) is that remainder. An `owner_ask` card a pursuit raises is not read either: its header tells it to ask that
  way only about what the yes did not cover.

Tests: `tests_reask.rs` (the design's acceptance line: "Should I start item 2 as a background task?" held, the
rewrite the output and the post, the streamed copy withdrawn by a second `model.answered`, the row naming the
pursuit; a merge question passed on with `new` and posted and retold as it was; a pass that an end note follows;
nothing held with no yes on record, with the pursuit waiting on the owner or paused by him, or with the session's
nudges off; in the pursuit's own turn the held question becomes the next step, counted as progress), the reader's
table in `initiative/reask.rs`, `waits_on_owner`'s in `turn/reask_step.rs`, and `cockpit/test/nudge.test.ts`.

## A task's budget (issue 90): what was asked, and changeable while it runs

The owner's rule of 2026-10-07, "for tasks and tokens, we need to notify, not restrict", reaches a task's budget in
three lines.

**1. Asked, not capped, while limits notify.** Under `[kernel] spend_limit_mode = "notify"` a task is carved the
figure asked for (`task.create`'s `budget_usd`, or the sum in the owner's quoted yes, `pursuit::named_sum`), past what
its parent has left and past its parent's whole limit (`Kernel::open_task`; a retry keeps what the failed task had). The
default, a quarter, is still a quarter of the parent's limit. The carve is the parent's spend as the task spends it
(`carry`), and the result says the figure is "past this session's limit". A parent's limit that asks (the other mode,
a pinned limit) keeps today's cap at what the parent has left. `task.fan_out` keeps its cap (its helpers are read-only
and the figure is the model's), and the owner's `task.start` is as `task.create`.

**The hard multiple still ends a runaway, and reads the chain.** A task's own ten times is no bound once its limit may
be past its parent's, so `Kernel::hard_stop` also refuses a call whose reservation would take any execution above the
task (each that notifies) past its own multiple, with that execution's figures. What a carve holds is not a call in
flight: it is spend as the task spends it, so a big carve does not stop the parent's own calls.

**2. A running task's budget can be changed.** `task.update { patch: { budget_usd } }`, alone in the patch, up or
down, on a task with a session that has not ended (`Kernel::change_task_limit`: one frame, the task's limit, the
parent's carve, and one `budget.limit_changed` row with the old and the new limit, `by` the call, and what it did to
the carve). Lowering below what the task has spent is allowed: nothing stops, the next check notifies once, and the hard
multiple of the new limit still applies. Under a limit that asks, a raise needs the room in the parent and is refused
with the figures. An open pursuit's own budget (the figure it stops and asks at) follows in the same frame. The task's
notice thresholds follow the new limit: `SpendMarks` remembers the limit each mark was made under, so a moved limit
re-arms the notices against the whole spend.

*Whose word.* It is the owner's act, as the others are. Two ways in:

- **His own words, no card** (`task_graph/budget.rs`, `by_words`): the call cites (`said`: a node id, or a quote that
  only one message holds) a message of this turn's own exchange that carries the owner's mark, typed in person, in a
  place he is alone in, with nothing from outside or another person admitted; the message names the figure (`$18`, "18
  dollars") or a factor of the budget the task has that works out to it ("double", "half"), and says no to nothing; and
  it has not authorised a change already. The turn is a conversation's, never a task's own session. Every fact is read
  by the harness, not taken from the call.
- **His yes at the card** (the Approve button, as every owner-only act): a call that is not provable that way, a
  figure his words do not name, a guest's turn, a task's own call, a message already spent. The card says the task, the
  budget now and the figure asked.

*Consumed.* The message that authorised a change is spent by it (`task.budget.said.<node>`, written in the call's
frame), and capture is told the words were an act (`Core::settled_by_act`, the settings' route of issue 22): they are
not offered as "Keep as a standing order in this place?", and an offer already made is withdrawn. No judge pack
changed: the directive judge still reads what a message says; the code that cites it as its authority sets it aside.

*Where it is not.* A task's own session may call it, and its call is always a card. A plan item with no session has
no budget. A task that ended has none to change (an ask-mode task that ended at its limit is reopened with
`execution.reopen`).

