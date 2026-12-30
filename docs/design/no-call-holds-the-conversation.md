# No tool call holds the conversation (build 314)

A message sent while a turn works joins that turn at its next loop (issue 84). It is read once the call that runs has ended, so
a call that takes half an hour is half an hour of silence. A job gave way to a message, and so did the waits by design; a call
that runs in the daemon's own process did not, whatever its deadline said: a self change at its gate, a server that answers
slowly, a page that does not load.

## The rule

Every call of the daemon's own process runs in a task of its own, and its turn waits for it in one place,
`ToolRuntime::outlast` (`crates/theseus-core/src/toolrun/behind.rs`). The turn lets go of it

- **for a message**, once the call has had 3 seconds (`GIVE_WAY`). A call that ends sooner gives its result as ever;
- **in a conversation, after `[tools] proc_sync_secs`** (60 s) with no message at all, as a foreground command goes to the
  background. The calls that are there to wait (`time_wait`, `job_wait`, `task_wait`, and what hands work to tasks and waits for
  them: `profile_run`, `task_fan_out`, `task_panel`) stay; each returns by itself the moment a message comes.
  A task's turn and the self loop's stay too: nobody waits for those, and what comes after the call is all they do.

The call is not cancelled. Its place in the reply is filled at once with a `background` result that says it goes on, so a provider
sees one result for each call. What it comes to arrives the way a background job's end does: the completion queues it for the
execution and wakes it, and the turn that takes it writes the late result. A running turn takes it at its next loop.

What the turn has not started yet when it lets go is not started: the rest of the response is answered "Not run", with the reason
(it was to start after a call that still runs, or a message came first). The same call made again while the first goes on is
answered with that; a self change is the same by its item, whoever asks.

## What becomes of a call behind its turn

| | |
|---|---|
| **a stop, a cancel** | reaches it by its action, as before. An async tool's task is ended. A self change's gate is stopped by the stop's word on the action, since no turn need run then. The next turn reads that it was stopped; what a call that could only end by itself said in the end is written there too. |
| **a restart** | ends it with the process. Its mark in the store (`behind.<call>`, in the frame that filled its place) has the next start settle it as unknown at the first tick, not at its deadline, and the late result says that nobody knows how far it came. It is not run again. A restart the daemon makes itself (a changed setting) waits for calls behind as it waits for turns; `theseus health` counts them among the turns held, and says so, for whoever restarts it by that line. |
| **its deadline** | is the tool's own, as before. While it runs in this process the reconciler leaves it alone, however long. |
| **a question it ends with** (`mcp_attach`, `vault_use`, `vault_keep`, `extend_propose`) | is asked, turn or no turn. That is all a call may do with an execution whose turn it has outlived (`Kernel::behind`). |
| **its result until a turn takes it** | is a file beside the jobs' output (`spool/results`, 0600), synced before the completion that names it, and removed with the late result's frame, or by the spool's sweep. |
| **its rows and its undo** | are written at once, not in the turn's next frame. |

## What can still keep a message waiting

- **The model's own call.** It is never cut: a message sent meanwhile is read when it ends. (The owner has his answer before that,
  from a call beside the turn: [an answer at once](an-answer-at-once.md).) In a day of ordinary conversations half
  of the calls took under 7 s, nine of ten under 21 s, and the longest 73 s. A call with no bytes for a minute is ended by the
  provider's own timeout.
- What comes before a call starts and after it ends, each with a bound of its own: a judgment (0.3 to 4 s), an edit's errors from a
  language server (`[lsp] edit_wait_ms`). A wait for a secret, for AWS, or for a pull request's author gives way as a call does.

`tests_behind::every_wait_on_a_calls_road_is_listed_with_what_bounds_it` holds the list of every wait on a call's road. A new one
fails it until it says what bounds it.
