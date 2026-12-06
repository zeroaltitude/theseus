# Tasking: a promise is kept by something that runs (issue 73)

*Phase 1, the promise rule, as built. Phases 2 (the pursuit: the owner's yes becomes a task a driver keeps moving)
and 3 (recognition by Jev) are designed and not built; this page grows with them.*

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
  it was, no line shows, and nothing is counted kept or unkept. An answer after another tool call is no decline.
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
