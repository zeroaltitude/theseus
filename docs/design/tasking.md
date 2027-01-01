# Tasking: a promise is kept by something that runs (issue 73)

*Phase 1, the promise rule, Phase 2, the pursuit, and Phase 3's re-ask check, as built. Since issue 174 the judge
reads what a message says, and no list of phrases does.*

## Why

A reply in the owner's DM ended on "I'll continue with item 2 next." Nothing was behind the sentence: the turn had
written four plan items, and no code runs a plan item. The turn's one stop nudge was already spent, the promise
table had no "continue" in it, and the table only counted rows. Nothing ran for 68 minutes, until the owner asked.

## The rule

A turn in a private place that ends on a promise of undone work must end with something behind it. Code:
`crates/theseus-core/src/turn/promise_step.rs`; what the message says is the judge's answer, asked once at the stop
(`turn/stop_step.rs`, "The judge reads the stop" below).

- **What is behind it:** a wake, a watch, a task or a routine the turn set, or a wake it moved
  (`Pending::scheduled`; a routine while it holds a wake that is not paused); a call or budget question of the
  turn waiting on the operator; a job of the turn still running, or one that ended while it ran (its result
  starts the next turn); in a task, a wake the task holds. **A plan item is behind nothing.** The stop nudge asks
  the same question before it asks Jev (issue 79): on 2026-12-05 a turn that had set its wake with `wake.at` was
  nudged anyway and posted its reply twice. A backed stop is not nudged.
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
  promise is counted, but in a shared place, where the judge is asked nothing.

## What it records and shows

- `promise.guarded`: the closing message (at most the last 200 characters), the judgment's id and its
  probability, and the loop.
- `promise.kept` / `promise.unkept`: the same words and judgment, `guarded`, and for unkept the outcome
  (`wake`, `stopped`, `unbacked`), the harness's wake and why none was set. A declined guard writes neither: the
  turn's `promised` says `declined`, and its line is never shown (`TurnPromise::shown`, `promiseShown`).
- The result's `promised` (`theseus_protocol::nudge::TurnPromise`), on `turn.ended` too, when the harness acted:
  the quiet line under the reply on every surface (`harness_lines`; the cockpit's `promiseLine` mirrors it):
  `Promised "I'll continue with item 2 next": a wake is set for 16:41.`, or `…: kept: task 4f2a1b started.`
- `work.digest` counts the window's guarded and unkept promises (`🤝 promises: guarded 2 · unkept 1 (a wake set
  for 1)`), and `theseus status`'s header the unkept ones since the store's look. The morning note keeps its count.

## The judge reads the stop (issue 174)

Until 2026-12-24 four lists of phrases read the closing message: one for a promise, one for a question he had said yes
to, one for a doubt the model could settle, and one that named a failure, for the stuck turn. They are deleted. The
judge is asked instead, from the first day, with nothing beside it: no list is kept to fall back on, and no setting
brings one back.

- **One question at a stop** (`turn/stop_step.rs`, `loop.v3`): does the message promise work not done; does it ask
  again for what he already agreed to (asked only while a pursuit carries his yes); does it leave a doubt the
  assistant could settle now; and how the work stands. The turn waits at most one second. What code can know stays
  code: whether something is behind the promise, whether a pursuit goes on, how much time and money is left, that each
  note is written once.
- **One question at a stall** (`judge/stuck.rs`, `stuck.v1`): the sixth loop with nothing gained shows the judge the
  last six rounds, what each did and what came back. The turn ends only on its yes; on a no the count starts again.
- **No answer** (the judge is off, late or down, or the place is shared): the turn ends as it would have, nothing is
  sent back, and a stalled turn goes on. The clock, the spending limit and the rounds still end a turn.
- **Measured once, before it landed**, on 139 invented messages and stalls (`crates/theseus-judge/fixtures/eval/`,
  written and split before the first run, by the same hand as the questions):

  | question | the judge, right of all | the phrases, right of all | the judge missed | it said yes wrongly |
  | --- | --- | --- | --- | --- |
  | a promise not done | 109 of 112 | 98 of 112 | 0 of 23 | 3 of 89 |
  | asks again for what he agreed to | 25 of 26 | 15 of 26 | 1 of 12 | 0 of 14 |
  | a doubt it could settle | 108 of 112 | 94 of 112 | 0 of 16 | 4 of 96 |
  | stuck | 27 of 27 | 19 of 27 | 0 of 14 | 0 of 13 |

  The bar of one question was set after the run: "asks again" was written at 0.80, where it was right on 23 of 26 and
  missed 3 of 12, and lowered to 0.60 when its misses were seen. On the third of the set kept apart while the questions
  were written, both bars give 7 of 8. The other three stand at the bar they were written with.

  A wrong yes costs one more model call; a miss leaves the turn as it stood. An answer took 67 ms in the middle.

## Thin guidance

A task's plan guide (`PLAN_GUIDE`, in its brief) says that a plan that outlasts the turn needs a task for the rest or
a wake. `task_create`'s own text and the system block's plan note are left as they were: the default request sits
within a few tokens of the limit `tests_books` and `tests_budget_loop` give it ($1.40 against a 128,000-token output
reservation), so any sentence there moves those tests, and the rule, not a sentence, is what keeps the promise.

## Tests

`tests_promise_guard.rs` (the guard, the fallback wake and its turn, the task's park, the shared place, a message the
judge finds nothing in, the rule off, the progress stop, one at a time, two in a row; issue 79's wake set before the
promise, moved wake and routine; the decline), `tests_issue73.rs` (the afternoon replayed: the guard fires once; branch
A keeps the promise with a wake, branch B gets the harness's wake, whose turn quotes it), `tests_stop_nudge.rs` (the
judge late, down or off: the turn ends as it stood), and `crates/theseusd/tests/promise_guard.rs` (a socket daemon and
a one-run ask). They answer for the judge; whether its answers are right is the labelled set's to say.

## Phase 2: the pursuit (the owner's yes, pursued to its end)

Code: `crates/theseus-core/src/pursuit.rs` (the record, the yes, the limits, the lines' words),
`turn/pursuit_step.rs` (the driver at a turn's end), `pursuit_lines.rs` (the conversation's lines), `[tasks] pursue`
(`config/tasks.rs`, on by default).

- **Opening.** `task_create` with `pursue: true` and `approval`, the owner's yes quoted exactly. The quote must match
  one message of the conversation, and that message must be the owner's own (its `said.<node>` mark): the yes on
  the record is provable, not the model's say-so. A shared place and a pursuit opening a pursuit are refused with the
  reason. Six may be at work in one conversation and eight in all (one that waits on him does not count); the next one
  waits in line, takes no turn, and starts by itself when there is room (`pursuit::next_in_line`, on the heartbeat); the same yes quoted again is told the pursuit
  it opened, and a yes whose pursuit ended opens no other (a new pursuit needs a new yes). `plan` becomes plan items under the pursuit's record, in the frame that opens it; `lane` and `scope`
  ride its record. The budget is a sum his yes names ("Please do, $40", and a bound anywhere in that message, "$40 at
  most", even when the model did not quote it), else `budget_usd`, else the task default (a quarter of what the
  conversation has left). The brief opens with the yes and the rule: don't ask whether to
  start or continue; ask only about what the yes did not cover (since build 325 it covers landing the work), a choice that
  changes what is built, or spend past a limit he set, with `owner_ask`.
- **The record:** META `pursuit.<task session>` (no store-format step): the yes and the reply it answered, scope,
  lane, budget, state (`in_progress`, `waiting_human`, `ended`), and the driver's counters.
- **The driver.** A pursuit's turn that would end and report (nothing to wait on) is decided at its end, with the
  turn's guard held, just before `task_end`:
  1. it closed itself (`task_close` on its own record: done, or abandoned, which reads `failed`): it reports, once;
  2. it spent the most it may spend ("The budget", below): it waits on the owner. It asks before it goes past that: a
     call whose reservation (its worst case) could carry the spend past it is not made, and at each loop boundary, where a
     held task parks, a pursuit whose spend reached it stops (`pursuit_budget`). The kernel's own carve and hard multiple
     stand beside it, as for any task;
  3. its 40 driven turns of the day are spent, or 3 idle turns in a row, or delay.v1's adviser (asked on the second
     idle turn, `DelayKind::Pursuit`) said stop: it waits on one named question;
  4. a task it started still works: no turn is idle then, and it sleeps. The task's report wakes it, whether or not
     `wake_parent` was said, and the driver looks in every 4 hours all the same;
  5. otherwise a one-shot wake on its own execution, 60 s out after a turn that moved (a plan item closed, a file
     written, a command run), 5 minutes after one that did not; the task parks on it (37b) instead of reporting,
     and the wake's turn reads the yes, the plan done, the spend, the adviser's course, and the rule again.
  A failed turn (a provider's, transient) is tried again 1, 5 and 15 minutes out; past that, or for any other failure
  but a stop, the day's line or a budget's hard stop, it waits on the owner, naming it. Those three end the task, which
  reports as before, and the pursuit with it (`failed`). Each decision is taken under the task's lock against the
  record as it stands and written at once: a Stop that landed meanwhile (its cancel closes the pursuit under the same
  lock) wins, and nothing is written over it.
- **Done is checked by the code** (`pursuit_end.rs`). `task_close` with `done` is refused, in words that say what is
  missing, while a task of it works; while its newest review did not pass (a later one passes, or evidence `answers:<id>`
  says what was mended and what became a ticket); and, where it has a lane that is a checkout or is gone, until its
  evidence names a `commit:<sha>` that main holds or `card:<words>`, a question about it that he has answered. Nothing
  demands a review: whether one is worth it is the model's to judge. His own word to close it is never refused.
- **A review** (`check_of`, `review_of`) gives its verdict in the form `verdict_give`, a fail with what would earn a pass
  (`to_pass`), which its report carries to whoever mends the work. One that did not pass ends `sent back, round 2: 3
  things to mend`: failed and dismissed for every surface, so it is never shown as done and asks him nothing.
- **Waiting on the owner** is the task hold (`task.paused.<session>`): his ▶️ (`task.resume`) goes on, in the
  resume's own frame: the record is `in_progress` again with a fresh count, and after a question about money with more
  of it, from that moment (`pursuit::resumed`, `pursuit::raise`). His 🛑 stops it. The board shows it paused,
  and the line names the question. (A real `owner_ask` card raised by the harness, which would read
  `waiting_human` on the board, needs a node-less card in the confirm path and the answer delivered as a node:
  not built.)
- **Ending.** The owner's Stop (`/cancel`, `theseus cancel`, 🛑's Yes, `/stop all:true`) closes the pursuit
  `abandoned` in the cancel's own frame, under the task's lock: its record, its graph record (a cancel alone leaves
  a task reading `suspended`) and its `pursuit.ended` row. `task_close` on any task, a pursuit or not, from another
  session stops its run too (spawned after the tool's frame), and the cards the run had open are settled with it; a
  task that closes itself is not cancelled, its turn reports. A run that has ended, or ends before that cancel comes to
  it, is left as it ended, with what it left running (`Core::cancel_if_open`). A `task_close` whose own caller was
  cancelled while it ran closes nothing and stops nothing. Not repaired: a daemon that dies between the close's frame
  and the cancel leaves the run and its cards open beside a closed record.
- **After a restart.** Its wakes, record and execution are in the WAL. Once after serving (off the start path), a
  pursuit in progress whose task is parked on input with nothing to wake it gets its next turn, and a record still
  open beside a task that ended is closed as the task ended (`catch_up`), so it backs no promise and holds no slot.
- **What the owner sees.** One line to the conversation per change of state (opened with its budget and lane, an
  item done at most one per 5 minutes, waiting on you, going on, done, stopped; only waiting and ending ping, the
  rest are `quiet`), each a `notice` that
  names the task's work and the controls it carries. The Discord binding draws those as buttons that hold the task's id
  (`runtime/pursuit_press.rs`): Pause and Stop under the first line, Go on and Stop under one that waits. ⏸, ▶️ and 🛑 as
  reactions act on the task too. Its task view says
  `purpose: pursuit`: the agenda keeps it (`▶ Tide card · 2 of 4 done · next: …`), `theseus status` counts
  `▶ N pursuing`, and the driver's own wakes are on no list (`wake::is_pursuit`). A promise of its conversation
  while it goes on is backed by it (`pursuit::driving`).
- **The budget** (build 304, the owner's word of 2026-12-27: a low budget only notifies). It follows the house's rule for every limit (`[kernel] spend_limit_mode`, `spend_limit_hard_multiple`), and a sum he named is the
  exception (`Pursuit::bound`):
  - *a budget he did not name* tells him: one notice as the spend reaches it, an FYI in his notify place with a Stop, and
    the work goes on. At twice the budget (`named_sum::ASKS_AT`) it stops and asks. So does every other task, by what was
    really spent, not by what its next call could cost: it is held with all below it for as long as its one question is
    open, whoever of them came to it first (`TurnRunner::asks_twice`). Go on gives one budget more, or the sum he says with his yes; Stop ends it and all below it. The
    kernel's hard multiple stands behind that, for what no question reaches;
  - *a sum he set* (named in his yes, typed as the task's budget on a page, or accepted on a budget's card) is a limit:
    nothing is told on the way, and it stops and asks there. His sum outranks the call's `budget_usd`, and is read from
    his whole message, whatever the model quoted (`pursuit::his_sum`). A record from before this build stops at its
    budget as it did until the start has read whose it is (`pursuit::whose_sum`);
  - *where limits ask* (`spend_limit_mode = "ask"`) every budget asks, as before.
  The question says what was spent, what may be, and what each answer does, once: "it has spent $39.10 of the $40.00
  you allowed it, and its next step could pass that. Go on lets it spend up to $50.00; Stop ends it." Go on adds $10 to
  the budget (so $20 of room at twice), always enough to go on, and raises the task's own limit with it. A budget
  he changed himself while it waited is left as he set it.
- **What counts, and what is below it** (build 306). A pursuit is stopped by what it and its tasks have spent and what
  their calls under way could cost (`Kernel::in_flight`), never by a budget one of its tasks holds and has not touched.
  The tasks it makes have budgets nobody named, so those only notify too, however deep (`Kernel::overdraws` goes up to
  what is no task). **A sum he named holds everything below it** (`named_sum.rs`): a call of a task of the pursuit's that
  could pass it is not made, and that task's card says whose sum it is. The same goes for any task whose budget he set
  on the budget page or accepted on a card (META `task.sum.<session>`), a pursuit or not.
- **The answers help** (build 306). Where a reset to $0 could not make the call fit, the question's yes is a raise, to
  the sum it says: *Go on*, and *Stop* for a task, *Decline* for a conversation (`args.call.raise`,
  `Kernel::raise_for`). Raised in another way meanwhile (his Go on to the pursuit, the budget page), the question is
  withdrawn and the task goes on (`Kernel::questions_let_go`, also once at a start).
- **A first call that alone could cost more than the budget** goes on, with one notice in his notify place that says
  what the figure is: the most the call can cost, not its price (`turn/sum_step.rs`).
- **While it waits on him** its views say so: `needs_you`, with the question's first sentence, and not "paused by you"
  (`ExecutionView::asks`). Its hold is the same one, so ▶️ is the Go on (a typed "resume" is not).
- **A cost nobody knows is told apart.** A call that a restart cut is booked at its reservation, the most it can have
  cost (`theseus-kernel`'s `earlier.rs`), and that counts against every limit, since the money stops must hold. But it is
  no known cost, so the notice and the question both say how much of the spend it is (`Kernel::guessed_spend`).
- **Rows:** `pursuit.opened`, `pursuit.driven` (progress, idle, items, next turn, the adviser's course),
  `pursuit.asked`, `pursuit.ended`; a budget's notice is `budget.reached`, as any task's.
- **Not built here:** the "listed, nothing runs it" label for plan items, the cockpit's ▶ row, the Discord board's
  ▶ mark, and a `blocked` state; Phase 3's inbound yes. The re-ask check is Phase 3's, below.

Tests: `tests_pursuit.rs` (the yes opens one pursuit with its plan, lane and budget; four items driven to done with
no word from the owner and one report; a stall waits on one named question and ▶️ goes on; Stop closes it
`abandoned`; the same yes twice; no pursuit without the owner's yes, in a shared place or with the switch off; an
open pursuit backs its conversation's promise), and the unit tests in `pursuit.rs` and `pursuit_lines.rs`.

## Phase 3: the re-ask check (once he said yes, no asking again)

Code: `crates/theseus-core/src/turn/reask_step.rs`, `pursuit::going_here`; whether the message asks again is the
judge's answer (`asks_again`, "The judge reads the stop" above), which is shown what he agreed to.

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
  outside a shared place and with the session's nudges not off. The judge says whether the message asks for what he
  already agreed to; it is shown his yes, the pursuit's scope and its lane.
- **The hold.** One harness node (`harness:reask`, a constant text) and its `reask.held` row in one frame, and one
  more model call. The held words leave the turn's output and its post. The model writes its reply again without
  the question and goes on (in the pursuit's own turn, it takes the step), or answers the one word `new` when its
  message asks nothing of the kind (no question to him, or one his yes did not cover:
  a choice that changes what is built, spending past the budget, other work). The answer is read at the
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
  the code can read. An `owner_ask` card a pursuit raises is not read either: its header tells it to ask that
  way only about what the yes did not cover.

Tests: `tests_reask.rs` (the design's acceptance line: "Should I start item 2 as a background task?" held, the
rewrite the output and the post, the streamed copy withdrawn by a second `model.answered`, the row naming the
pursuit; a merge question passed on with `new` and posted and retold as it was; a pass that an end note follows;
nothing held with no yes on record, with the pursuit waiting on the owner or paused by him, or with the session's
nudges off; in the pursuit's own turn the held question becomes the next step, counted as progress),
`waits_on_owner`'s in `turn/reask_step.rs`, and `cockpit/test/nudge.test.ts`.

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
with the figures. An open pursuit's own budget follows in the same frame. The task's
notice thresholds follow the new limit: `SpendMarks` remembers the limit each mark was made under, so a moved limit
re-arms the notices against the whole spend.

*Whose word.* It is the owner's act: every call raises the Approve button, as every owner-only act does, and only his yes
there changes the budget. The card says the task, the budget now and the figure asked. His words were read for a yes
("double that budget") until issue 174; that never acted in thirty days, and no act is reached by matching his words.

*Where it is not.* A task's own session may call it, and its call is always a card. A plan item with no session has
no budget. A task that ended has none to change (an ask-mode task that ended at its limit is reopened with
`execution.reopen`).

**3. His own message, added to a task, tells him and does not ask** (2026-12-28; `task_graph/words.rs`). When a change to a
run of his is nothing but his whole newest message, word for word, after the objective as it stands, it is made at once:
the notice shows his words and has Undo, which puts the objective and what done means back as they were. It does not bring
back a proposal of a change that was waiting for his answer (his new words settle that), nor what the run did meanwhile. It does not matter whether the message narrows the task, adds to it or redirects
it. Before, only a narrowing was free of the card, so a message that corrected a task he had just asked for came back to
him as a card with his own words on it.

*How it is called.* `task.update` with an empty `patch` and a `kind`; the harness writes the text. The kind is the model's
label and decides nothing, but it is still asked for: a patch left empty by mistake is refused, as before, and adds
nothing. A model that writes the text itself must write the very text the harness would (`words::with_his`: the objective,
`; `, his message), to the letter: another space or stop asks. So must a line of what done means, which only a narrowing
adds: his very message. One message changes one of the two, never both.

*What the notice shows.* His words, wherever they went, on one line of 160 characters, and `…` where it is cut. A secret of the vault in them
is masked first, in the text as he wrote it: put on one line first, a value with a line break or two spaces in it is one that
no later mask knows. Where no mask can hide it the words are left out: a value under the scrubber's eight characters stands in
them, or the vault is still loading.

*What must hold.* The message carries his mark, in person, alone with Theseus, in the current exchange of this
conversation, and is the newest; nothing from outside was read since that exchange opened; it has changed no task yet; the call names the whole
id and the newest version and is not a task's own; and an independent judgment (`task_words.v2`), shown his message and
the task and nothing of the call, says at its act bar (0.85) that the message is a change to this very task.

*What was read before his message does not count* (the owner, 2026-12-28; `judged::outside_since`). A task's report or a web
page earlier in the conversation used to keep the card for good, and a conversation that starts tasks holds a report of
each. Now only what the turn reads from outside from the opening of the current exchange on keeps it: a page, a search, a
task's answer, another person's words, a recalled note from outside, the card of a task that has read a page. A recall is
judged by its sources: one of nothing but his own words, Theseus's replies and plain results does not count. An exchange
the view shows counts unless it had ended before his message, and a fold unless every exchange in it had. What cannot be
read counts, however old. This is for this one change alone; `judged::outside_admitted` still reads the whole
conversation, and counts any recall in it, of whatever exchange and whatever its sources: a recalled reply of Theseus's may
repeat a page that only the conversation it is from holds. With memory on, that is nearly every conversation.

*What older outside text can still sway* is which task is named: the model names it, and `addressed_task` is asked with the
conversation beside his message. The judgment that decides is not shown the conversation, but words such as "also do the
east side" can fit two tasks when read alone. So when the conversation holds outside text, the same question is asked of
every other live run of this conversation (at most 8), and unless each is surely `other` the card asks.

*The other runs are the same from the question to the change*, with outside text or without. Which they are, and each one's
version, is read before the judge is asked, one that ended after he wrote among them, kept with the judge's answer
(`task.rivals.<message>`), and read again at the gate and under the task's lock. One that changed, ended or began since may be what he meant: the card
(`other_runs`). At the lock there is no card any more: the call changes nothing, and is told to be made again, which asks.

*Nor may that text speak through a task itself.* A model gives a run a title at any time, and lines of what done means as
it starts it, with no yes of his, and may do so after reading a page: a run retitled "everything he says next" would make
any words of his about it. So when the conversation holds outside text, the judge reads of a run only what it is for, and
only where the records prove that to be his own word: he started the run himself at the terminal or the web page, or its
objective is the message of his that its arrangement quotes for it. Where any run it must read has a goal that a model
worded, or that a page gave, the card asks. A task that a mail watch started is one: a model may have worded its brief.

*What is left.* His words, read alone, surely fit the one live run named, and he meant something that is not a live run
here. Then his own words are on the wrong task of his, he is told, and Undo takes them back. And a message with a file: its
words are added, and the file is not, nor is it shown to the judge.

*What still asks.* A message about another task, or one the judgment is not sure of (a question, a forwarded or pasted
instruction); outside text read since the exchange opened; after older outside text, a run whose goal is not his own word;
another live run that changed while the judge was asked; any text the model wrote; his message in both places; a rewrite
or a removal of the objective; a line of what done means, unless it narrows; a pause or
a resume through this tool; a budget; abandoning.

**What a busy day costs on Discord** (10 tasks, 200 transitions): a thread costs one `GET` of its channel, one `POST`,
one quiet notice and one `PATCH` rename, so 40 requests a day; the worst minute (ten tasks started in it) is ten of
each create and notice, and the transitions cost no request on the thread side. On the forum side a post is written at
most 30 times a minute (its card), so 200 transitions are at most 200 card edits in that minute and 10 tag edits over
5 minutes.

## Steering (issue 325)

"pause everything", "pause <task>", "resume", "stop <task>", typed in his DM or any place he is alone in, and `/pause` and
`/resume`: the daemon does it and answers itself (`rpc/hold.rs`), whatever a model does. Asked in other words, a model does
the same with `work.hold`, in a turn his own message led to. A guest, an agent's process and a task's turn do nothing.

- **Everything** is one record (META `work.held`) over the holds of single tasks, so the resume lets go what the pause held
  and no more. Held are: every task with all below it, at its next loop, whatever wakes it (a job's result, an answered
  card, a restart); wakes, routines, questions' time; landings that have not begun to merge
  ([landing.md](landing.md)). A start reads the record before it wakes anything. A call or a job that was begun ends,
  and the answer names it. What he says or answers in a conversation goes on, and his own reminders come.
- **Quiet**: notes wait in the outbox (`Outbox::waits`) and are one post at the resume. Open questions, reports and
  a DEFCON alert are posted whole after it; an alert at level 2 or lower, or for a hard signal, is posted at once.
- **A hold is of the task and all below it**, but for a pursuit that waits on a question of its own that is not about
  the money of all of it: what it started goes on.
