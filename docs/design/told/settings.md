# Settings: reversible edits are not reversible restarts (issue 58)

Design only. Keep the current approval and authenticator classifications.
The proof list for an approved card is **not** a list of settings safe to
change without asking. Start the latter list empty. A candidate must be a
specific leaf with a known reader and no effect on trust, grants, execution,
network, spend, or disclosure. For example, evaluate a local display-only
preference by its reader, not the name of its parent table.

Reuse the parsed, effective difference in `config_change/diff.rs`: check both
what was named and everything it changes, including a parent-table replacement
and deletion back to a default. An Undo asked in words identifies the original
receipt; it is not a new model-written edit. Under the writer lock require
the current setting and its revision to equal the recorded result, write only
that leaf, and re-run the normal checks. An intervening change or ambiguous
receipt is not overwritten. Do not place settings bytes or secrets in notices.

For a restart, compare the running effective configuration with exactly the
validated source, build, secret references and staged revision that would
become live. Pin that revision through admission; a changed source means a
new review. A restart can interrupt work even when the diff is empty. Preserve
its existing card and stop protections. Test stale source, unrelated pending
security changes, unknown keys, a failed restart, and a lost receipt. Do not
announce success until the restarted daemon confirms its revision.
