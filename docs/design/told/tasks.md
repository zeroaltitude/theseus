# Starting and stopping work: what Undo can promise (issue 58)

Design only. A stop can preserve completed work; it cannot reverse a delivered
message, a completed command or a charge. Keep the approval at the original
operation. On an approved start, an Undo should stop the same run, not the
next run of the same task. On an approved stop, offer resume only from a
durable checkpoint; if none exists, say so rather than silently starting over.

Do not implement a task edit by restoring an entire earlier record. In
`task_graph/lease.rs` a lease can change independently of the goal. Save the
changed fields and their provenances, compare the recorded post-state under
the same task lock, and refuse if another writer has since changed them.
A running task, its execution, and its children are not a snapshot.

For routines and watches, bind the receipt to the schedule generation and
the first execution it admitted. Quiesce future admissions before reporting
a stop. A run already admitted is a separate effect. Do not inherit or
recreate a grant, mail subscription, shared delivery destination or spend
authority from the Undo. If any would change, use the existing approval path.

Acceptance cases: replacement run under the same task ID; goal changed
twice; renewed lease; a timer fires while stopping; completed work remains
visible; restart between effect and receipt. Every case must also pass with
a principal that cannot approve: no new operation is admitted.
