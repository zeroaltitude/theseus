# What memory takes in, sorted by the judge

Issue 174, number 9. Until 2026-12-25 five rules sorted what enters Theseus's memory by the words in it: a note with three lines
holding "must" or "never" was a rule, a line that began with "you" was an assistant's setup, "ok" was nothing to remember,
"correction" ended an older fact, "bot" was no person. The owner: no pattern matching. The rules are gone, with nothing
beside or behind the judge.

**Everything is taken in as it is.** What it is worth is asked afterwards, and with no answer (the judge is off, down, or at
its day's limit) it stays as it was taken in.

| Before, by words | Now |
|---|---|
| Which of an agent's imported notes enter memory | All of them, on the owner's say (issue 127). At night `keep.v1` says which are worth keeping. |
| What a message is worth (`memory.labeled`'s kind and durability) | `keep.v1`'s `keeps`, at night: a sure yes about the owner's words or a note keeps it at hand (`high`), a sure no lets it go (`floor`; not a text of some 1,000 characters or more, of which the judge read the beginning), anything else is `medium`. |
| Whether his message corrects something said before | `keep.v1`'s `corrects`, at night: a sure yes ends the older thing the gate saw beside it (`supersedes`). |
| "volatile: as of ..., unverified" behind a value with a version, a time, a count or "currently" | Gone. Every recalled thing says when it was said, as before. |
| Which lines of the archive are about the owner | `about_owner.v1`, asked by the card's run about each group of lines before a draft of it is paid for (a partner's is drafted unasked). A sure no is done with. |
| A draft's words: too thin, copied, "on whose behalf" lost | The drafting model is told all three, and every draft is a question to the owner. |
| Whether feedback in an agent's notes is a rule or a wish | `directive.v3`, the question his own messages are asked, when a persona is imported: about feedback never proposed before, and never for a preview, which says "preference". |
| Whether a name is a program's ("Gull bot") | `people.v2`'s `real`, which was asked anyway. The names of Theseus's own house stay a list. |

## The night

`memory_pass/night.rs`, run by the night's tender (`[memory] consolidate_hour`) before the dream's guidance.

- **What is asked about**: the messages, replies and summaries the pass wrote down (`memory.labeled`) since the last night,
  and an agent's notes imported since. Not a tool's result, which says what one call gave. Not a note marked
  `partner-confidential`: it stays as it was taken in. Not what was withdrawn, erased or carries an injection label, looked at
  again before each call and before its answer is written. The first night looks back one day.
- **Whose words**: a message is `the person`'s by its mark. Another person's from a shared place (`somebody else`) is never kept
  at hand and ends nothing.
- **How**: eight things a call, each with who said it (`the person`, `the assistant`, `an agent's note`, `a summary`), scrubbed
  of the vault's values as every state is.
- **Once**: an answer is a `memory.sorted` row keyed by the thing, with the judgment's id. A thing that has one is not
  asked about again. When nobody answers the night stops, and the next one goes on from there (META `memory.sorted_to`).
- **What it costs** is the judge's and inside its day's limit: about 3,000 tokens a call, a hundredth of a cent. A day
  brings 50 to 90 things today: a dozen calls.
- A correction made by day therefore ends the older fact the next night. Until then recall may show both, each with its day.

## Measured once, before it landed (2026-12-25, Jev 1.16)

The set is invented, the labels were written before the first run, and the question's words were not changed after it. The words' answers are the
old code's own, run on the same texts.

| Question | The judge | The words |
|---|---|---|
| Worth keeping (52: messages, replies, summaries, notes) | 49 right, 1 wrong, 2 unsure | 11 right, 7 wrong, 34 neither |
| Sets something right (31 of his messages) | 31 | 26 |
| About the owner (24 lines) | 24 | 20 |
| Feedback: a rule or a wish (10) | 7 | 6 |

The judge's one wrong: a run's log that is written in orders ("Never push it before the gate is green ... the run of tonight has 14
reds so far") is called worth keeping. The set and the questions are by one hand, so daily use will be less kind.

## An agent's notes

**The agents' folders he names, every night** (build 308). `[import.notes.folders.<agent>]` names a folder with its agent and the
label its notes carry; none by default, and any change of it takes his yes on the settings card: that is his standing say. The
nightly `theseus import sync` then has the daemon read `MEMORY.md` and `memory/*.md` of each (`import/notes_sync.rs`):

| What happened to the file | What memory does |
|---|---|
| new | brought in, one session a note, tag `notes-sync-<agent>` |
| changed, or its folder's label changed while the file is there | the new text comes in and the older one is erased, in one frame |
| gone | the note stays: an agent that tidies, or a copy that stopped half way, takes no memory away |
| there, and he erased the note | it stays out, whatever the file says later |
| there, and an earlier import holds the same text for this agent under the same file name | left as that import holds it; its label too; when it changes, the new text comes in and the older import keeps what it said then |

The daemon reads the folders itself: no client sends a note, and no argument names a folder. Where the notes come from another
machine, looking for credentials in them is that copy's work, before they travel; here a value the vault knows is masked on its
way out, as in all of memory. The label says how private a note is; since 2026-11-22 it withholds nothing by itself.

**Any other notes** are written on the owner's say, given in person, each time (issue 127): `theseus import notes DIR` lists the notes and writes
nothing; `--write` writes them, from his own terminal alone; the `import_notes` tool does the same on his press of Approve on
its card, which lists every note, frozen under the call's id. A file named like a key is left out by its name, and counted.

_Written by Tabitha/Claude._
