# Rubrics as stored data, and the classifications tool (issues 118 and 120)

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
| `after_exchange` | `exchange_end` | people, people_seen |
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
  names the rubric record this build wires for the classification and the mode it wires it at (`live`), or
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
from outside). Its reading `do`s, which change nothing (the writes are section 5):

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

## 5. Update, remove, and the owner's press (bundle 245)

The same tool writes. Each write runs on the owner's own turn in a private place (the look's wall; asked first after
outside text), on the blocking pool, in one frame, under the records' one writer (`rubrics::WRITER`).

- **`update`** takes the new version's whole TOML (`show` gives the one in place) and the classification it is for.
  The text must load under this build's loader, keep its classification's id, carry the next version number, be asked
  at the same point on the same state, and keep the same `action`: what acts on an answer is code's. A draft is
  numbered in the learned versions' range (101 up, one past the highest learned or drafted), never a shipped version's,
  and the learning loop's write checks the name is still free under the same writer, so one name never holds two
  texts. For a classification the build has, it is a **drafted
  version**: a `pack.version` row exactly as the learning loop writes a learned one (its parent the version in place,
  its root the build's; the proposal names the owner's turn), and its `rubric.version` record (source `drafted`), in
  one frame. It stands nowhere until a move places it, and the versions before it stay stored and replayable. The route
  draft keeps every question, its kind and every category code reads (wording, descriptions, bars and an added category
  are its own). Since bundle 246 (section 6) every classification a point asks takes a draft. A repeated call with the
  same text writes nothing.
- **`create`** went in issue 176: a classification made at run time was asked, and nothing could read its answer. One
  that was made keeps its records and its past judgments; it is asked no more.
- **`remove`** turns a version off on the ladder. Its records and past judgments are kept.
- **`place`** moves a version on the ladder (`canary` with a share, `live`, `off`). **The owner's press** is a
  card on the ladder's session (`rpc/packs.rs`, `Core::tool_move`), shown on his DM board and posted to his DM as every
  open question is (`[notify]`), answered by `action.confirm` under the place rule, so no tool and no agent answers it.
  It errs toward the card: it is asked for making a version act (a canary or live); for any move of a version the
  build has (code names it, and what reads it, such as the check behind an allowed call or the focus the route reads,
  may act whatever its own mode says); for any move of a learned or drafted version that acts now in some session
  (a canary or live); and for a move that changes which version stands in its root's place (a placed one taken
  off) when the root or another of its versions acts (review r1). His press writes the `pack.mode` row (the bar is read as
  his promotion reads it, and a forced move says so on the card); a decline or no answer writes a declined row and moves
  nothing. Only a draft that stands nowhere, or one that stands in the place of versions none of which acts, moves with
  no card: written at once, the row naming the owner's turn and the tool.

## 6. Every classification takes a draft (bundle 246)

- **Every point asks the placed version** (`JudgeService::placed`): the version standing in the root's place, in that
  version's own mode, and code reads its answers as the root's (`judge::reads_as`). A version stands there when it was
  drafted from the tool on the owner's turn and he pressed. One the nightly learning loop wrote stands only at the two
  roots it rewrites, the loop's and the gate's (`lineage::REWRITTEN`), since only there was its answer ever read
  (issue 176). The roots are `judge::ASKED_IN_PLACE`: the inbound batch's (classify, the route pack, effort, work,
  directive, split, onto), focus, families, tools, the gate's (security, allow_said, call_kind, task_words, undo),
  content, loop, stuck, same_fault, same_report, private, filing, people and people_seen, rerank, the ontology sweep's four, heard, delay and DEFCON. Two
  classifications the build carries are asked at no point (`citation.v1`, `precedence.v1`), so a draft of either is
  refused: it would stand nowhere.
- **The owner's press covers it all.** Every move that changes which version stands in a root's place is his card, and
  so is making any version act (section 5). A draft that stands nowhere moves without one. So a draft of the route pack,
  undo, call_kind or DEFCON changes nothing until he presses it.
- **A draft keeps what code reads.** Every question of the root, its kind, and every category (an option or a level)
  must stay; wording, descriptions, bars and new categories are the draft's own. Code reads answers by those ids, so
  a draft that dropped one would be placed and silently read as nothing.
*written by Tabitha/Claude*
