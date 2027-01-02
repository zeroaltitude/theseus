# How it is laid out, and what happens as it grows

The [README's tables](../README.md#dependencies) say what each part of Theseus is for. This page says how each one is laid out, and
what happens when there is ten or a thousand times as much. Sizes are given against the log's, as seen on one server after some
months of daily use. **Measured** means that a test was run; **expected** means that we worked it out and have not tried it.

## How it remembers

**Write-ahead log.** There is one log for everything: every channel, the terminal, the page, every task and every persona. There
are no separate sessions on the disk; which conversation an entry belongs to is a label on it. That is why what was said in one
place can be found in another.

- *Layout.* Files of 64 MB, numbered in order (`000000001.seg`). A full one is never written again, and none is removed. The log has
  no index of its own. [Byte by byte](#the-log-byte-by-byte) is below.
- *When it is safe.* A write is answered when it is in the file and in the index. Right after that the log is forced to the disk, once
  for all that was written meanwhile. If Theseus crashes in between, nothing is lost; if the power goes, what was written in that
  moment is. What must not be lost at all waits for the disk.
- *As it grows.* A start reads only the newest end, so it takes the same time however long the log is; the older part is checked
  again behind it. 1 TB is about 15,000 files, and nothing in the layout stops there (expected). 1 PB does not fit one machine: old
  files would have to live in S3 alone, which is not built.

**Exact lookup (redb).**

- *Layout.* One file with about twenty tables: by number, by key, by conversation, by kind, and by time, to the minute. So "last
  Tuesday" goes straight to its place in the log.
- *As it grows.* About half the size of the log. A lookup takes a few more steps down a tree and hardly slows. Lost, it is built
  again from the log, and that time grows with the log.

**Search by words (tantivy).**

- *Layout.* An index in pieces; small ones are merged into larger ones by themselves. It is read from the disk as needed.
- *As it grows.* About a seventh of the size of the log. It looks words up and does not read through, so it should stay quick at
  1 TB (expected).

**Search by meaning (nomic-embed), and running that model (candle).**

- *Layout.* Each text is turned into numbers once; the same text said twice is done once. A short form finds and a long form
  decides, together about 2 KB a text. The model runs in a process of its own, outside the one that answers you, and leaves
  memory after ten minutes without use.
- *As it grows.* A question takes the model the same time whatever is stored. Another model means doing every text again.

**Finding the nearest meanings.**

- *Layout.* One long list of numbers on disk. The part that is recent, often used or important is kept at hand; the rest is in
  groups of near ones.
- *As it grows.* **This is what will need work first.** Before an answer it reads the part at hand and an eighth of the rest, and a
  search on purpose reads it all, so both slow as the list grows. At 1 TB a search on purpose would take many seconds
  (expected). Long before that an index such as HNSW is worth its trouble; [the design](design/m6-memory.md) leaves room for one.

### What lies beside the log

Not everything is in it. In the state folder there are also:

- **Pictures and files** that came with a message or that a tool made, each once, under the hash of its content (`store/blobs/`).
  The log only names them, and they can't be made again from it.
- **Settings and places** (`theseus.toml`, `bindings.toml`), your instructions and the personas, each a file of its own.
- **Sign-ins** to other servers, and what the authenticator app needs. They are in no copy.
- **What can be made again:** redb's file, the search index and the vectors.
- **The output of old jobs** can't be made again, and nothing but a look back needs it.

So what you may throw away is the last two alone.

### The log, byte by byte

A file is one frame after another, with nothing before, between or behind them. A frame is what was written in one go, and holds
one entry or several. Every number is little-endian, the smallest byte first.

| Frame | Bytes | What it is |
|---|---|---|
| Signature | 4 | `THWM` as a number, `0x5448574D`; so a hex dump shows `MWHT` |
| Length | 4 | of all that follows the checksum |
| Checksum | 4 | CRC-32 over the signature and all that follows the checksum |
| Mark | 8 | the last entry that was known to be safely on the disk when this frame was written |
| Count | 4 | how many entries follow |
| Entries | | one after another |

| Entry | Bytes | What it is |
|---|---|---|
| Position | 8 | its number in the whole log, one more than the entry before |
| Kind | 2 | a message, a task, a cost … |
| Version | 2 | not used any more: written as 0, and nothing reads it |
| Time | 8 | milliseconds since 1970 |
| Length of the key | 2 | |
| Length of the conversation's name | 2 | |
| Length of the content | 4 | |
| *These are 28 bytes; then follow* | | |
| Key | as said | what the entry is about, if it has one |
| Conversation | as said | the label that says where it belongs, if it has one |
| Content | as said | JSON; empty in an entry that only takes a key away |

**Packed, and written field by field.** There are no gaps, and it is not a copy of a structure in memory. So neither the compiler
nor the processor has a say in it, and a program in any language can read it.

**Two signatures in one file.** Frames from before the mark was added begin with `THWL` (`0x5448574C`), have no mark, and their
checksum leaves the signature out. They are read for ever and never written. The reader looks at the signature of each frame, so both
kinds can lie side by side in one file, and a log never has to be converted.

**What the mark is for.** A broken frame at the end of the log is either a write that a crash cut in half, which may go, or a
disk that has lost something, which may not. If a later frame's mark says that the broken one was already safe, it is the
disk.

**How redb points into it.** For each position redb holds 16 bytes: the number of the file (4), the offset of the entry in it
(8) and its length (4). One read then fetches the entry.

**The other way round in redb's keys.** Keys made of several parts, such as kind and minute, or conversation and position, are
compared byte by byte from the left. So the numbers in them are big-endian, the largest byte first: then the order of the bytes is
the order of the numbers, and everything of one kind and one day lies together.

## How it thinks and works

| Role | Layout | As it grows |
|---|---|---|
| Thinking | Claude never sees the log. A message goes out with the conversation so far and the few memories that matter | The past costs nothing. A conversation does: it is summed up as it goes, and a very long one was slow to take up again after a start ([21.8 seconds at 10,000 steps](benchmarks/2026-10-12-scale.md), measured in October 2026 and not since) |
| Quick judgment | One short question for a message or an action | With what Theseus does, not with what it knows |
| A safe room for commands | A new room for each command, gone afterwards | 200 commands at once had all started [within 30 seconds](benchmarks/2026-10-12-scale.md) (measured) |
| Doing many things at once | One process | [3,000 open connections](benchmarks/2026-10-12-scale.md); and with 200,000 conversations at rest, health answered in 9 ms (both measured) |
| Knowing code | One server for a project and language, shared by its checkouts. One that nobody asks is stopped after a while | Memory: several GB for a large project ([measured](design/language-servers.md)) |
| Web page, terminal | Both talk to the same process and ask for one page of a list at a time | A long list does not slow them |

## How it reaches the world

| Role | Layout | As it grows |
|---|---|---|
| Reaching your phone | A channel is a door to the same memory. That holds for a shared one too, so [connect only places whose people you trust with it](features/memory-across-sessions.md) | Discord limits how fast one may post; messages wait their turn |
| Web search | One request for a search | The price of a search |
| Ears and voice | Sound goes out and comes back while it is spoken | The price of a minute |
| Keeping keys | A key is fetched when it is needed and is only kept in memory | With the number of keys |
| A copy elsewhere | The log's files, and the newest one's end every few seconds; beside them the pictures and files, the settings and the personas. [What is not in it](back-up-and-restore.md#what-is-not-in-it) | With the log and the files: 1 TB costs about $23 a month at S3's list price |
| Being known to another Theseus | One small file beside the state folder, in no copy that Theseus makes | It does not |
