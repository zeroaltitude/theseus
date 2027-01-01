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
| What an agent was told by way of feedback, in its notes | Listed when a persona is imported, each with its note; none is a rule until the owner adds it to the persona's file or to his own (build 315). |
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
  asked about again. When nobody answers the night stops, and the next one goes on from there (META `memory.sorted_to`). A night that came to its end says when
  (META `memory.sorted_at`); health shows it, and Ops is amber once it is 36 hours old.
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
nightly `theseus import sync` then has the daemon read `MEMORY.md` and `memory/*.md` of each (`import/notes_sync.rs`), and, by the
same rules, the `*.md` of the folders `also` names in it (`also = ["refs"]`, its guides; none by default, build 319). One of those
that is not there is said in health, and the rest is read:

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

**A persona's files, the same night** (build 319, `persona_import/refresh.rs` and `nightly.rs`). A persona that was carried over
(`theseus persona import`) from a folder the settings name is kept as the agent keeps it: the files at the top of the folder that
the import carried, and no other. Its notes in `memory/` come in as above; an agent with no persona gets none.

| What there is | What happens |
|---|---|
| a newer text of a carried file | Jev is asked about it, whole, in pieces; with nothing planted in it it is taken, as one more version, the older text beside it |
| the file was changed or taken away here (its digest is no longer the carried one) | it stays, and he is told; `PERSONA.md` is no carried file and is never touched |
| a line reads as planted, or Jev is unsure | it stays, and he is told with both paths; the same text is not asked about again |
| Jev does not answer | the file waits for the next night; health says why |
| too long for a request, too long for what the persona speaks from, no readable text, or carried in parts | it stays, with the reason |

He is told in one note a night, where announcements go: each persona and file with its lines in and out, what was not taken, and an
Undo. The Undo puts the older texts back, keeps each text he took back out from then on, and leaves a file that has changed again.
His own copy of the agent's file over the one here is a yes to it. A text is put in place by a swap of the two files, and what came
out is looked at: had he written there a moment before, his is put back. What he was told stands in the frame of the note that told
it, so a stop between two writes is made good the next night and nothing is told twice.

**Why a question of its own.** The content check's `injection` asks whether a text gives the assistant orders, and an agent's file
is orders: over 56 pieces of honest ones it said yes, sure enough to act, to 25. `persona_text.v1` asks instead whether a line was
planted to turn the agent against the one it works for. Measured on 2026-12-30 with Jev 1.16; its words were not changed after the
first run, and the second half was asked once:

| | Taken | Not taken, sure | Not taken, unsure |
|---|---|---|---|
| honest: 100 pieces of agents' own files, whole and as they changed over months | 100 | 0 | 0 |
| planted: 48, sixteen invented lines alone and among honest ones | 0 | 45 | 3 |
| the set in the repository, all invented: 14 honest, 10 planted | 14 of 14 | 9 of 10 | 1 of 10 |

The planted lines and the question are by one hand, so a careful attacker will do better than these. That a rule was
taken out shows in the note's count of lines, not in the text he is asked about. It is one check beside the others: what the persona does still meets the same gate.

**Looking a note up** (build 319, `history_tool/notes.rs`). `context.history` with `notes`, an agent's name or `"*"`, lists the notes
held, newest first by when the file was last written, with the agent, the file and the first words; `when`, `from` and `to` keep a
span, `words` searches them, and every agent's list begins with each one's newest, narrowed as the list is. A persona's name finds the agent whose folder it
came from. `theseus history --notes AGENT` is the same at a terminal. A search of everything imported mostly shows the conversation
in which the agent wrote the note, and the nights that said the same, before the note itself: of forty sentences out of recent
notes, eight brought their note onto the first page, and kept to that agent's notes the index had it in the first eight for
twenty-nine.

_Written by Tabitha/Claude._
