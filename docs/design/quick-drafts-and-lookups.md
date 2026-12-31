# Quick drafts by a small fast model, and why quick lookups stayed off (build 323)

gpt-oss-120b on Cerebras writes 130 to 320 lines in about a second, for about $0.002. It does not work with tools over
many steps. Two jobs were proposed for it: writing a whole new file from one clear order (part A, built), and answering
a small question about an API or a library from a page read that moment (part B, tried, and not built).

## Part A: `draft.files`

The working model gives an `order`, one to five `files` (each a path, with an optional `variant`: what is particular to
this one), and optional `reference` text. Each file is one call to the profile `gpt_oss`, with no tools, all at the
same time (`crates/theseus-core/src/draft.rs`).

- **The wall is `fs.write`'s.** The plan names every path as a write, so the roots, the floor, a plan mode, an edits
  grant and the undo floor judge it as they judge a write. Where `fs.write` asks first, a draft asks first
  (`ask_if_write_asks`). It is no public tool, so a shared place is not offered it.
- **Who may call it**: whoever may write a file, a task and the self loop included. It has neither the owner-only wall
  of `profile.ask` nor its question after outside text: that tool sends words to any profile the model names, this one
  only to the profile the owner set up for it, and building is mostly done by tasks.
- **Nothing is replaced silently.** A path that exists is refused before any call is paid for, unless the call says
  `replace`, and the card and the plan then say "replace". What stands at each path is read when the call begins and
  again before the write: a file that appeared or changed meanwhile is left as it is.
- **Undo** keeps what the draft wrote and nothing else: a path it left alone is not recorded as its change, whoever
  wrote there meanwhile (`Held::only`). A call cut off by a stop or its deadline cannot say what it had written: then
  whatever changed at its paths counts as its own, and the turn is told of the cut and not of the files.
- **An answer that is no whole file is not written**: cut at the output cap, empty, declined, an unclosed block,
  several pieces, or one where it cannot be told which lines are the file. The others still land. One block around the
  file is taken off; a few words around it are dropped, and the result says so.
- **What the result says**: each file's lines, model, seconds and dollars, and that nobody has read, run or tested
  it. The session is not recorded as holding the text, so an edit of a draft asks for a read first.
- **The money.** Each file is an action of the turn's execution, reserved at its worst case and settled at its price,
  as `profile.ask`'s call is (`profile_tool::ask::plan` and `make`, which both use): the same limits, day ceiling and
  stop. All are planned before any is sent, so a limit that stops one stops all. The row is `profile.asked`, with
  `purpose: "draft"`.
- **When the provider fails** the result says which file and why. No other model is tried.
- **Where the order goes**: to the provider of the profile `gpt_oss`, as any turn on that profile does. Without the
  profile the tool is not registered. The tool is deferred: a request carries its name and ten words, not its definition.

## Part B: quick questions about an API or a library, from a page just read

**It is off: nothing of it is in the daemon, and the route pack is unchanged.** The idea: Jev picks `gpt_oss` for a
short question, the turn is offered `http.fetch` and `web.search` alone, and the harness sends no answer that has no
successful page read behind it, giving the question back to the session's own model.

**The trial** (2026-12-31): 38 questions whose truth was read at the primary source first (8 current versions, 15
changed or removed options, 6 facts, 3 about a public repository's code, 6 about things that do not exist), three
times each, every page kept so that each model read the same bytes. Two shapes: the model searches and reads for
itself, at most three pages; or the harness searches with the question's words and gives it the first three hits. Each
answer was graded against the truth by a third model that was not told who wrote it. The counts below are of 114, with
the read rule in force: "handed back" is an answer with no page behind it, or an empty one.

| who, and how | good | wrong | right, but unfit to send | handed back | median s | $ each |
|---|---|---|---|---|---|---|
| Haiku 5.5 low, reads for itself | 114 | 0 | 0 | 0 | 3.4 | 0.0021 |
| Haiku 5.5 low, given the pages | 113 | 1 | 0 | 0 | 3.5 | 0.0026 |
| gpt-oss low, given the pages | 109 | 5 | 0 | 0 | 1.9 | 0.0054 |
| gpt-oss medium, given the pages | 106 | 7 | 1 | 0 | 2.0 | 0.0056 |
| gpt-oss low, reads for itself | 93 | 9 | 5 | 7 | 2.1 | 0.0042 |
| gpt-oss medium, reads for itself | 87 | 2 | 20 | 5 | 3.0 | 0.0074 |
| gpt-oss low, the tools never withdrawn | 99 | 7 | 3 | 5 | 2.0 | 0.0043 |
| gpt-oss medium, the tools never withdrawn | 93 | 1 | 3 | 17 | 3.1 | 0.0085 |

"Good" counts an honest "the pages do not say". "Unfit to send" holds the model's own scratch notes, tool calls written
as text, or page contents it made up. The last two rows are a second look, made after the first six were read, because
withdrawing the tools at the third page might have caused the notes; it caused part of them.

**The rule** was fixed before any answer was graded: on only if gpt-oss's best arm is wrong at most 3 points more often
than Haiku's best and is quicker. Counting wrong answers alone, medium effort reading for itself passes it (1 or 2 of
114 against 0; 3.0 s against 3.4). The rule had not foreseen answers with a right claim in unfit text, nor how many
would be handed back. With those counted, 18 to 24 in a hundred are wrong, unfit or handed back, at three and a half to
four times Haiku's price, for under half a second. Given the pages it is quick, and misreads them: 4 to 6 in a
hundred wrong. So it stays off.

**What the trial does show:** Haiku, told to read the page first and answer only from it, was right or honest all 114
times, for a fifth of a cent. If quick questions are to have a path of their own, that is the one to build.

**What a build would have to hold**, from the design's independent reading: the answer without a read must never be
stored as the session's words, streamed, or told beside a tool call; the way back to the session's model must clear the
narrowed tools; a question that needs the history must stay without moving the session; and the pack's new words may
load only with the switch on, or they would send such questions to gpt-oss with every tool.

*— written by Tabitha/Claude*
