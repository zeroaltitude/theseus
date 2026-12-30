# The standing records are retired (build 315)

**Why.** The owner decided that they repeated, in a form of their own, what an instruction file already is. A rule for every conversation belongs in a file a
person can open, read and edit: his own instruction file, `<state_dir>/AGENTS.md`, or the `AGENTS.md` of the repository it is about. Theseus
adds a line there when he asks in words, and his one yes writes and accepts it ([`prompt-file-change.md`](prompt-file-change.md)). Nothing takes the
records' place as a second system.

## What went

- **Every request**: the block at the end of the header for records that held everywhere, the part in the session's own block, "Standing here:"
  beside the message, and the check that failed a request without them. A manifest keeps its `standing` field, empty and so not written.
- **Capture**: `directive.v3` is no longer asked about his messages ([`retired-judge-questions.md`](retired-judge-questions.md)), and nothing is kept, asked or
  counted from them.
- **Every writer**: `standing.add`, `revoke`, `answer`, `proposals`, `keep`, `dismiss`, and what called them (`theseus standing add|revoke|…`,
  `/orders`, the web UI, the terminal UI, "not this" on a task, a persona's import, the owner card).
- **`[standing] capture`** and **`[card] stale_per_night`** are retired keys: a settings file that names one loads, and the start says it once.
  `[standing] yes_fact` stays.

## What stays

- **The history.** The records are META `standing:<id>`, append-only, and none is touched. `theseus standing` (`standing.list`, a read) gives each with
  how it ended. The words of a record are only there: the ledger's rows hold ids.
- **The ledger's rows** of the eight kinds nothing writes now (`LedgerKind::GONE`): `theseus ledger -k standing.added` finds them. An older store opens;
  no stored layout and no store format changed.
- **A card staged before the update** is delivered as a plain note, and a press on an old card says where a rule goes now.

- **What was only asked** was never in force: a question capture still had open (META `standing.capture`) and the proposals of a persona's import
  (`standing.proposal:<id>`) stay in the store, and nothing lists them any more.

## The records in force at the update (`prompt_file/offer.rs`)

They leave every conversation at once, so they are never dropped with no word said. At the first start of this build each becomes one line
(`direct::line_for`: an order as it is, a preference or a fact "About the owner: …", and a scope that is not everywhere, or an end, said in words), and all of
them go on **one card**, the same as for a change Theseus proposes to that file. His yes writes the file and accepts it. The daemon asks it by itself,
on a session of its own, so it goes where the daemon's questions go.

- **Once.** His no is final. A yes that could not be written, because the file had changed under the card (a card's Keep writes it too), is
  asked again within ten minutes; a question nobody answered in its time, at the next start.
- **It waits** while another text lies on disk than the version he accepted, since a yes would accept that text too, and while the file has no
  room for the lines: what passes the 65,536 bytes carried of it would be accepted and never read. `theseus health` says which.
- With no record in force nothing is asked, written or said.

## What became of what used them

| Feature | Now |
|---|---|
| The owner card's Keep and Edit | one line of his own instruction file, written and accepted by that answer; the question shows the line, and one from before this build is shown anew before a Keep on it counts; with another text on disk, "accept your file first" and the question stays open. No agent's process keeps |
| The card's "is this still true?" | gone; one still open closes when the card is read |
| The card's passes and its observer | they read the lines of his file, so nothing he keeps is asked again |
| "Not this" on a task | cancels the task and labels the offer; no promise about later work |
| A persona's import | lists the feedback in the agent's notes, with the note of each |
| A note Theseus writes itself | has his own instruction file, as he accepted it, in its request |
| A thing's card in the view | shows no fact (the view's gate never let one through) |
| The exchange ladder | keeps his corrections by name; an older node's lines that made a record stay as written |
| `look.theseus` | has no `standing` part |
| The exam | `exam/standing-ack-v1.toml` stays as a record, and nothing reads it |

## What it saves

Measured offline. The two questions of `directive.v3` are 2,685 bytes of the judge's inbound request, about 670 tokens for each of his own messages in a
private place, and one judgment less. The main request loses the heading (416 characters, about 105 tokens, cached) in a conversation that had a record in
force, and the records themselves; one without any had neither.
