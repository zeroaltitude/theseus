# The history tool's raw search (issue 110)

The owner, 2026-12-12: "there should also always be a way to raw search the full text of the past without summary",
and, the same morning: thinking blocks behind a flag, and the search is first of all the model's own tool, with the
terminal's command the same search.

Before this, nothing searched the past word for word. A page of `context.history` shows one line an exchange (the
person's words cut at 300 characters and a `did` line a model wrote), `open` gives the spoken form cut at about 3,000
tokens with tool traffic left out, and `words` asks the words index, a ranked top-K that holds a call's argv, paths and
queries but not its whole input. Issue 103's `ran` record of a turn's calls is written only as a turn ends, so an
exchange from before build 239 showed no calls at all.

## The raw search: `raw`

`context.history` with `raw: "<text>"` (code: `history_tool/raw.rs`) reads the stored nodes themselves:

- **What is searched**: the person's messages (a message written by reference, as its parts read now) and their
  attachments' text; the replies' text; every tool call's whole input; every tool result's content as stored; and with
  `thinking: true` the readable part of the reasoning. Not searched: a compaction's summary, a recall's copies, a task's
  arrangement, a synthesis (summaries and copies of nodes), and imported conversations (`place: "import"` with `words`).
- **How it matches**: the text as given, any case (Unicode lower case on both sides), never stemmed or ranked.
- **Exhaustive, bounded per call**: it walks the same timeline a page walks (`page::Lens::root`), so `place`, a span
  (`when`, `from`/`to`), `label` and `exclude` narrow it, and a fork's cut and a self loop's scope hold as they do for a
  page. Newest exchange first, every match, no top-K. A call stops between exchanges after about 1.5 s, 60,000 records
  read, 20 matches or 9,000 characters of them (`raw::Bound::CALL`), and always searches one exchange at least. Its
  `next` continues exactly after the last exchange searched; the page ends by saying how many matches in how many
  exchanges, from which date back to which, and whether more of the past remains, nothing older is on record, or the
  span's start is reached. An exchange with more matches than a page holds shows a page of them and says how many more
  there are; its handle opens it whole.
- **A match** is shown word for word, its line breaks kept, with 160 characters on each side (matches whose texts
  overlap are one), each line behind the margin `│ ` so no line of it reads as one of the page's own. It is headed by
  the time its node was written, the place, what it is (`the owner, message`, `your reply`, `call proc.run`,
  `result proc.run: exit 1`, `your thinking`), and a handle `raw:<turn>`.
- **Not the asking turn**: a model's search leaves out its own turn's exchange (its call holds the text asked).
- **Too long to search whole**: a run of more than 50,000 records is searched to there, and the page names the exchange
  with its handle; its raw open has no such bound.
- A search counts as one of the turn's five looks.

## The raw open: `open: "raw:<turn>"`

Every node of the exchange's turn, in the order written, word for word: messages, attachments' text, replies, each
call's input and each result's content where a call may be shown, and with `thinking: true` the readable reasoning.
Paged at 12,000 characters (about the spoken form's 3,000 tokens): `raw:<turn>@2` is the second page, and each page
names the next. It counts as an open.

## Who may see what

- Messages and replies: every reader, as a page shows them.
- A call's input, a result's content and the reasoning: only on the owner's own turn in a private place
  (`history_tool::calls_for`, issue 103's wall), and only of a private place's exchanges; or at the owner's own terminal,
  where every place's are shown (his `theseus history SESSION` transcript already shows them). Anywhere else the page
  says what it did not search, and a raw open counts the calls and results it leaves out.
- An MCP client may not ask for a raw search or a raw open (`history_tool::mcp::RAW_TERMINAL`).

## Secrets

Every text is scrubbed of the vault's values before it is matched, and a call's input is masked as the `ran` record
masks a call: each whole value scrubbed first, a secret-named field's value hidden, an `argv` masked argument by
argument (`ran::mask_argv_each`), any other string masked word by word with its blanks kept (`ran::mask_spaced`), then
the whole text scrubbed once more. Every value under a secret-named field is hidden, whatever its own name. A call's paths and blanks are kept as
written (only secrets change: `ran::mask_spaced`, `ran::mask_argv_raw`; the `ran` digest's own shortening is not used
here). Every text is scrubbed and masked before anything is matched, whatever was asked, so a search for a secret's
value, or for part of it, finds nothing and does the same work as a search for text never written: the same page. The
text asked is never said back, in the page, its meta, or the terminal's command to go on (`--raw <the same text>`).

## Reasoning

`thinking: true` (`--thinking` at the terminal), off by default, under the calls' wall. What is stored differs by
provider: a `thinking` block's text (Anthropic's summarized thinking, an OpenAI reasoning item's summary) is searched; a
`redacted_thinking` block, and a `thinking` block that carries only its provider's encrypted signature, hold nothing
readable. The page says how many exchanges searched hold reasoning stored unreadable, and a raw open says so of its
exchange. The words index is unchanged: it never indexes reasoning.

## Erased stays erased

A match is read from its node's newest record: a node erased since (a tombstone under its id) holds nothing, and a
quote of an erased node reads as erased.

## An exchange's nodes

The store keeps a session's records in position order, not by turn. An exchange's nodes are its turn's run
(`raw/range.rs`): from its first message, or for a live exchange its place's touch (written in the frame of its start),
back over the session's records while they are its turn's own (a turn's catch-up, a wake's or a job's late result
absorbed, is written under its id before its exchange opens), until a node of another turn or the session's start;
forward through its reply until the next turn's first node, passing over a message of the next turn queued before the
reply. A job's late result written by a cancel under an older turn, after later turns ran, is met in a later run: the
search reads it with its own turn's exchange, by that exchange's permissions and the call's filters, and the raw open
of that exchange looks on from its run for the answers to its background calls left unanswered there. A rebuilt
exchange with no message is read from the whole session by its turn's id, within the search's bound; a page's `ran`
line does not read it (one line must not scan a session).

## The `ran` record for older exchanges

`ladder::ran::of_exchange`: the record written as the turn ended, else one built now from the exchange's own nodes by
`ran::of_nodes`, masked the same way (a rebuilt exchange with no message has no run, and shows none). Nothing is written by a read. A page's line shows it under the same wall as a
written one. A words search still matches calls by the written record only: it walks up to 2,000 exchanges, and the raw
search is the exhaustive way into older calls.

## The terminal

`theseus history --raw <text>` is the same search through `history.read` (the protocol's `raw` and `thinking`), its
page printed with the command that continues it; `--open raw:<turn>` opens an exchange word for word, and `--thinking`
adds the readable reasoning to either.

## Tokens

The tool's description grew by 141 bytes and its schema by 54 (`raw`, `thinking`): about 81 tokens at Claude's 2.4
bytes a token, in the DM's and a channel's first request, where the history family loads. The self card's issue-103
line names the raw search in about 6 tokens. No budget moved.
