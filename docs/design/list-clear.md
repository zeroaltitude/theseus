# Clearing rows from the terminal UI's list (issue 139)

The owner's words: "The TUI view is too noisy -- I'd like the power to 'clear' done tasks, and 'clear' old sessions. I
don't want them to be deleted from the record. But their visibility in the tui should be dismissable."

## What the owner sees

In `theseus tui`'s list:

- `x` clears the row under the cursor: a done task (complete, cancelled, or a failure he dismissed with `d`), or a
  session with nothing working, nothing waiting on him, nothing scheduled and no task under it still open. Any other
  row is refused in words, in the footer: `not cleared: it is working`, `it waits on you`, `1 of its tasks is not
  done`, `it has something scheduled: a wake at 09:00`, `it failed and still asks for you: dismiss it first (d)`.
- `X` clears in bulk. The footer shows what it would clear, what stays and why, and asks once: `clear 3 done tasks, 2
  sessions idle over N days? enter clears, esc keeps · N: 7 · 162 conversations active in the last 7 days stay`. The
  first digit he types replaces the 7; the counts follow as he types. A question an agent asked once from the command line
  is cleared whatever its age. Enter
  (or `y`) sends one request; esc (or `n`) clears nothing.
- `C` shows only the cleared rows (`only cleared` in the header); `u` there brings the one under the cursor back. `a`
  or esc goes back to the whole list.
- A cleared session comes back by itself when something happens in it: a message, a wake that fires, a question, a
  task started under it. A task under a cleared conversation that works or asks shows, with the conversation above it.
- `?` lists the keys.

Nothing is erased or archived: the session, its history, recall, the ledger and `theseus history` are as they were.
`theseus status` and `theseus tasks` list as before (no flag: they are reads of the record, filtered by their own
arguments, and the clear is a tidy of the terminal UI's list).

## How it works

- **Two methods, the owner's.** `list.clear` and `list.unclear` (`theseus_protocol::list_clear`), each taking
  `sessions` and `executions`. They sit beside `execution.dismiss` rather than widening it: a dismissal says a
  failure needs no one any more (a field on the execution's record, on every surface), while a clear is about the
  list, for rows that need no one already. Both are judged as `execution.dismiss` is (`Act::Session`: the owner, from
  a private place), refused by the CLI's client inside a job (`client::OPERATORS`, which the TUI's connection goes
  through too), and not for MCP.
- **The mark** is a META record per execution, `list.cleared:<execution id>` (`ClearMark`: `at_ms`, when, and `upto`,
  the WAL position of the execution's record it covered), written with one `list.cleared` ledger row in one frame.
  The row holds counts and ids only: `count`, `executions`, `sessions`, `refused`. `list.unclear` ends the key (a
  tombstone) with one `list.uncleared` row. The daemon keeps it, so it holds across restarts and is the same on every
  terminal.
- **Coming back needs no write.** The push's execution board reads the marks at its seed and from those rows, and a
  view carries `cleared_at_ms` only while the execution's newest record is at or before `upto` and the view neither
  needs the owner nor works. A message's turn, a wake that fires (the execution is queued), a question (it waits on
  the owner) and a task started under it (the parent's carve) each write the execution's record, so the next view has
  no mark. The comparison is by position, not by clock, so a turn that starts between the check and the write still
  counts as new.
- **The refusals are the daemon's** (`rpc/list_clear.rs`), whatever the client checked first.
- **The TUI** (`crates/theseus-tui/src/clear.rs`) leaves out a row whose view says `cleared_at_ms`, and the rows under
  it, unless a row needs the owner or works; the header's counts and the tab queue leave them out too.

## The store

No stored record gains a field, so the store's format number is unchanged. The new META keys and ledger kinds read
as ordinary records to a build before this one, which never asks for them and lists every row.

*— written by Tabitha/Claude*
