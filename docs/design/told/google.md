# Google trash and restore: one receipt per item (issue 58)

Design only; keep the existing Google cards, including generic writes. A
thread can partially succeed. A single success bit for the whole request
cannot safely drive either a notice or an Undo.

For each authorized item, journal its account, stable resource ID, operation,
pre-state and provider revision, then the confirmed post-state and revision.
Use only fields the operation owns: explicitly trashed is not inherited
trash, and a later mailbox label is not a label this operation may remove.
Record no-op and failure separately from changed. On timeout or restart,
reconcile the same item; an ambiguous outcome is neither success nor a
license to send a second write. If distinguishing a third-party edit from
our own write is impossible, report that uncertainty without an Undo.

For a changed item, undo through its original authorization boundary, with
a provider-side conditional write against the observed post-state. A
read-then-unconditional-write is not equivalent. If the operation has no
atomic precondition, leave the card in place and offer no automatic Undo.
Test mixed outcomes, a label added after trash, an inherited Drive trash,
a stale revision, and response loss. Neither access grants nor permanent
deletion are inverse operations.
