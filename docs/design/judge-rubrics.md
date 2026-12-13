# Rubrics as stored data, and the classifications look (issues 118 and 120)

Jev's classifications are bound to a moment in the loop, not to a kind of content. Until this step their rubrics (the
pack files) were text compiled into the binary, a retired one was out of the daemon altogether, and nothing let Theseus
see its own classifications as one thing. This note says what the step builds, what it leaves, and why.

## 1. The lifecycle stages

Each pack names its `point`; a stage is the point in the owner's words:

| stage | points | e.g. |
|---|---|---|
| `after_user_message` | `inbound` | route, focus, classify, directive, onto, effort, work, split, families |
| `before_tool_call` | `gate` | security, undo, call_kind, allow_said, task_words |
| `after_tool_call` | `item` | content (a tool result, a page, another person's words) |
| `after_model_answer` | `loop_end` | loop (is the work done) |
| `after_exchange` | `exchange_end` | people, people_seen, categorize |
| `at_recall` | `recall` | rerank |
| `background` | `consolidation`, `memory_pass`, `replay`, `probe`, `compile` | citation, same_thing, compare |
| `watch` | `voice`, `delay`, `defcon` | heard, delay, defcon |

The table is code (`judge::rubrics::stage_of`), held by a test that every embedded and retired pack has a stage.

## 2. Rubric records

- **A record each.** Every version of every rubric is a `rubric.version` ledger row in the scope
  `rubric:<classification>` (`route`), keyed by its id: `rb_<classification>_<n>`. `n` counts that classification's
  records from 1 and only goes up; the writer allocates it (the newest stored `n` plus one) under one lock, in the
  frame that writes the record. `n` is not the pack's own version number: `route.v18` may be `rb_route_14`.
- **What a record holds:** the classification, the pack's name and version, the sha256 of its text, the text whole,
  its source (`shipped`, `retired` or `learned`), its stage, and when it was written. A record is never updated or
  deleted: a change is a new version, which is a new record.
- **The shipped files seed the store.** After serving (the ladder's warm read, `Core::warm_ladder`), between turns,
  every embedded version, every retired version (their texts are now in the binary for this alone: about 250 KB; the
  daemon still never runs a retired version) and every learned version (its `pack.version` row) whose text has no
  record gets one, oldest version first, in one frame. A store already seeded writes nothing. With the judge off,
  nothing is seeded.
- **Which version is live is recorded the same way:** a `rubric.live` row (`lv_<classification>_<n>`, its own `n`)
  names the rubric record this build wires for the classification and the mode it wires it at (`live`, `shadow`), or
  `retired` when the build wires none any more. One is written only when that differs from the newest one stored, so
  each build that changes the wiring adds a record and no other does. The owner's own moves (promote, roll back) stay
  the ladder's `pack.mode` rows, which are append-only already.
- **Every judgment points at the exact record** by what it has always carried: its `pack` (name) and `pack_sha256`. A
  record is found by those two (`security.v1`'s one archived pair of digests, `pack::SAME_TEXT`, counts as one text).
  No stored record gains a field.

**The store's format does not change (62).** The two kinds are ledger rows, which every build decodes whatever their
kind (`ledger::tests::a_stored_row_decodes_whatever_its_kind`), in scopes no older build reads. The way back is to
reinstall the previous build: it ignores the rows; installing this one again finds them and appends only what is
missing.

## 3. Labelling a judgment of a retired rubric (issue 120, line 3)

`judge.label` found the judgment's pack among the versions the build runs, so a judgment of a retired version
(`route.v14`) could not be labelled ("this build has no pack route.v14"). It now falls back to the stored record that
the judgment points at (name and digest), and before the seed has run, to the retired text in the binary when its
digest is the judgment's. A judgment whose rubric text is nowhere is refused, saying so.

## 4. The look: `look.classifications`

One tool, in the `look` family: deferred (no first request carries it), registered only in a daemon started from a
config, and behind the looks' wall (the owner's own turn, in a private place; asked first when the turn has read text
from outside). It changes nothing. Its `do`:

- **`stages`** (the default): for each stage, the classifications there: each one's version in place and its record id,
  its mode and what it does (the ladder's `acts`, the pack's `action`), its questions with their kinds, categories
  (a choice's options, a score's levels) and bars (act, confirm), and how many stored versions it has.
- **`show`**: one rubric whole, by record id or by name (`route.v14`): the record and its text.
- **`search`**: past judgments, newest first, by any of these keys together: `classification` (or a version, or a
  `rubric` record id), `from` and `to`, `channel` (the place kind the judgment recorded: `dm`, `discord_channel`,
  `cli`, `task_checkpoint`, ...), `session`, `turn`, `call`, `question` and `answer`, `band`, `label` (the owner's), and
  `text`, the words of the input sent to Jev with the rubric. A line per judgment: its id, time, rubric (name and
  record id), stage, channel, session and turn, each deciding answer with its band and confidence, and its labels.
  `show_input` adds the input text of each judgment listed.
- **Who may see what:** the wall is the raw history's for a tool call's content (issue 110): the owner's own turn in a
  private place. The input text is conversation content, so it follows history's erasure: a judgment whose node is
  erased (its newest record a tombstone) shows no input text and is never matched by `text`.
- **Bounded, and says so:** a search reads at most 5,000 judgments per call and shows at most 50; the page says how far
  back it read and whether more remains, with a cursor (`before`) to go on.

## 5. What is left (118's other lines)

Create, update and remove, and the owner's press for each, are not in this step: a new rubric version written at run
time already exists as the learning loop's learned versions and the ladder's moves, and a created classification needs
a point that asks it. They are the next bundle's, built on these records.

*written by Tabitha/Claude*
