# The judges' inbound state follows the context system: HERE first, EVERYWHERE as background, the focus marked

**Issue 101, part 2** (folded into the capture-bar branch by the owner's word). What was found, what this branch
does, how it was measured, and the next step the owner described: a `focus` judgment. Only the first three are
built here.

## 1. What was found

On 2026-12-11 the owner asked why Theseus was answering in a Discord channel on Opus. The trace: route.v14 had
moved that channel's conversation to Opus on 2026-12-05 (Opus 0.66, Sonnet 0.31), and the light messages of
2026-12-11 gave unsure picks under the 0.40 confirm bar, which never move a session down. His reading of the trace,
10:29:

> "You're citing messages that were not on the catorce channel at all, but /are/ part of Theseus' universal context
> ... the current implementation is weighting both the historical part of the context and the current
> conversational context as equal ... we want the jev to see the current focus as weighted higher ... maybe ... we
> need a judgment as to what the current focus of the conversation is ... maintaining focus ... switching to a new
> historical topic."

And at 10:32:

> "I thought when we designed the new context system, we already had a 'historical' context block of the last N of
> every node, and a local in this conversation context block with a trailing 15 or 30 -- right?"

He was right about the model's context. Since 2026-11-24 a turn's context has HERE (this place's last 30 exchanges,
a window of 30 to 49, with a pager) and EVERYWHERE (every other place's newest, each with its place, with its own
pager): `docs/design/context-point-of-view.md`, "The shape of a turn's context". **The judges' inbound state did
not follow it.** `judge::inbound::input` built the state from the session's transcript (`Store::session_nodes`):
`previous_human_message` was the newest operator message among the nodes before the message, `last_reply` the
newest reply, and `minutes_since_last_message` the gap to the node before. No place, no window, no `/new` mark, no
age, and no word of any other place. Every pack on that state read those fields: route.v14 (the model), classify,
directive, onto, split, and effort through its own slice.

**What a session is, checked against the owner's ledger** (counts and ids only). A Discord channel's conversation
is one session per place (`discord.session.<place>` names it), live until a `/new` starts a successor; the channel's
session in question was opened on 2026-09-27. A direct message is the same, one session per DM place. A session's
exchanges are each recorded with their own place (the owner's mark), and a session can in principle carry another
place's turn (a thread answered where its last message came from, a wake at its target), so the transcript is not a
place's conversation by construction. In this case, though, every exchange the ledger holds for that session is the
channel's own. The cause was not another place. It was the transcript itself:

- The 2026-12-05 judgment that moved the channel to Opus (`jdg_01a249ecaeac73cf8c8098b7a6f2e94c`) was a **turn
  checkpoint**: a running turn asked again in its 18th loop, with no message node of its own (`context.node` empty).
- With no node, `input` took every node of the session as "before" the message. So `previous_human_message` was the
  running turn's OWN opening message, and `last_reply` was the newest non-empty reply in the whole transcript, which
  was **39 days old** (2026-10-27), because the turn's own loop replies were empty tool-call messages. The state was
  cut there (`truncated: ["last_reply"]`), and nothing in it said how old that reply was.
- The messages the owner saw cited at 10:17 were from another place. They were in the MODEL's context, its
  EVERYWHERE block, which is right for the model, and were taken by the trace as the judge's evidence. The judge's
  own evidence was the old transcript above. Both are the same failure from the owner's side: what the judge weighed
  was not the conversation the message belonged to, and nothing told it what was current.

## 2. What this branch does

### 2.1 The state: HERE and EVERYWHERE

`InboundInput` gains two blocks, built by `theseus-judge`'s `builders/here.rs` from what the core reads:

- **`here`**: the place's own newest exchanges before the message, at most 6, oldest first. Each has its age in
  minutes, who opened it (`operator`, or `another person`, never named, as `author` is not in a shared place) and
  both sides, each clipped to 240 characters. A place's first message gets `here = "none: this is the first message
  in this place"`; a place whose exchanges could not be read gets `here = "unread: ..."`.
- **`everywhere`**: the newest 3 exchanges of OTHER places, oldest first. Each has its place (the key the model's own
  EVERYWHERE block heads it with), its age, who opened it, its words clipped to 200 characters, and its one-line
  `did` summary when the ladder wrote one.

`previous_human_message`, `last_reply` and `minutes_since_last_message` now come from HERE alone
(`judge::inbound::focus`): the newest exchange's words, the newest reply HERE holds, and the minutes from that
exchange's end. A place's first message has none of the three and borrows nothing. A checkpoint's HERE leaves out
its own running turn, so its "previous message" is the exchange before the turn, not the turn's opener.

The core reads both through the view (`view/select/glance.rs`), no second walker:

- HERE is read on the place's own timeline newest first, through the view's walker (`select::walk::Walk`), as the
  ladder's window is made (`ladder::read::window`). Only exchanges since the place's `/new` mark count, only those
  recorded at this place, and only those the turn's gate admits (`Permit::scoped`, so a self-loop reviewer's turn
  sees its own place only). Both looks read through the turn's fork cut (`fork::window::Fork::permit`, `sessions`),
  as the model's own view does. So a fork's judge never sees what an ancestor wrote past the fork's point, nor the
  `did` line of an exchange the point falls in or before. A cut that cannot be read leaves HERE unread. It is the window's newest end. It is read by the timeline rather than through the
  ladder because the replay asks it as of a past message, and the ladder knows only today's window.
- EVERYWHERE is the view's own selector (`select::Everywhere::look`) with its count set to 3. It leaves out this
  place, tasks' own workings, wakes and what the gate denies, and gives nothing to a turn no person opened, as the
  model is told nothing either.
- Both read through a timeline that pages from a cursor (`At::before`): `None` for a live turn; the judged turn's
  own start in the replay.

**Where each block rides.** `here` rides every state built from the inbound input: the shared batch state
(classify, directive, onto, split) and the route slice. **`everywhere` rides the route slice alone.** The shared
state is also onto's, which files the session by what the message is about, and split's; neither should read
another place's subject as this message's. classify and directive judge the message against this conversation,
which is `here`. The effort slice keeps its three fields (the message, the previous message and the last reply),
which now come from HERE.

**Size and trim order.** Every state stays under its `state_cap_tokens` (3,000). `here` takes at most 30% of the
cap and `everywhere` 10%. When the whole state is over the cap, `everywhere` (priority 2, the lowest) shrinks first,
its oldest line first, and then goes. `here` (priority 3) shrinks next, its oldest exchange first. Only then do the
message's own fields shrink. A test drives the route state through rising pressure and holds that order
(`tests_here::the_trim_order_is_everywhere_first_then_the_oldest_of_here_then_the_message`).

**Versions.** The inbound builder is version 2, the route slice version 3. A state built from an input with no
`here` and no `everywhere` is byte for byte what it was (`skip_serializing_if`, as earlier additions did). The
state goldens are unchanged, and a test holds it.

### 2.2 The words

- **route.v15** (route.v14 retired): the `model` question tells Jev to judge the work of THIS conversation first.
  `here` is that conversation, and its newest exchange is `previous_human_message` and `last_reply`. `here = none`
  means nothing before the message is its work, and an exchange hours or days old is weak evidence of what the
  message continues. `everywhere` is OTHER conversations: background only, never this message's work unless the
  message plainly returns to that subject, and never a reason to move up. Options, bars, `no_match`, the persona
  question and the rollback rules are route.v14's, word for word. It is adopted live on landing, as route.v14 was.
- **classify.v6** (classify.v5 retired, its judgments still read as classify's, `CLASSIFY_BEFORE`): the `kind`
  question names `here` as the conversation so far, says it counts first, and says `here = none` leaves nothing to
  follow up or correct.
- **directive.v3**, amended in place, since it has never shipped (it is this branch's first part). Its `kind`
  question gains one sentence: `here` only explains what a short message refers to, and what was said there
  earlier is not this message's words.
- **onto.v2 and split.v1 keep their versions.** Their questions ask only about "the person's new message", and their
  words name no conversation field. Their state gains `here`, where it already carried the previous message and the
  last reply.
- `role.v1` is retired and asked by nothing; there is no role pack to change.

The owner's "current focus weighted higher" is done here by the state's shape and the packs' words, with no new
judgment.

### 2.3 The whole probability vector on `route.decided`

Every `route.decided` row whose judgment answered `model` now carries `model_probabilities`: every option's
probability, in the question's order, as option ids and numbers only. Example shape: `[["haiku", 0.01],
["sonnet", 0.31], ["opus", 0.66], ["fable", 0.01], ["parent", 0.01]]`. This holds in every place, shared rooms
included, and on a checkpoint's row as well as a message's. Until now the row kept only the pick and its
`pick_confidence`. The vector was in the judgment's own row only (`theseus judge show <id> --json`), and a
checkpoint's row kept neither. So "why this model?" can now be answered from the ledger alone: the pick, how sure
Jev was, and what came second.

The numbers come from the judgment the verdict was made from. The judge service keeps the newest 512 route
judgments' vectors in memory by judgment id (`JudgeService::keep_odds`, `odds`), as it keeps late verdicts, and the
row copies the one for its own judgment. A row whose judgment fell out of that list (none in practice: a turn's
wait, a late verdict's next message, a task's checkpoints are all far fewer) carries none. The judgment's own row
keeps the same numbers durably. `routing.rs` (a keel file) is untouched: the vector travels beside the verdict, not
inside it. The row's data is JSON, so no store format changes. Tests:
`fact::route::tests::the_row_keeps_the_whole_probability_vector_in_the_questions_order` (the row) and the route
open test that runs a turn through a fake Jev and reads the row back.

**Privacy.** The ledger row holds option ids and numbers only, never a word of the message or the state.

## 3. How it was measured

Two measurements, both with the live judge (jev-1.13.0): the labelled cases, and a replay of the owner's own recorded
route judgments. Reports hold counts, ids, models and probabilities only, never a word of a message. The test cases are
invented words. The case files' sha256 sums were recorded before the first run.

**The tools** (used once here, and kept for the focus follow-up):

- `theseus-sim judge-input-replay --store COPY --days 30` reads a COPY of a store, never the daemon's own (opening a
  store may write). For every recorded route judgment it takes the state the judgment was asked on, from its blob.
  It reads that state back into the builder's input and checks that the input rebuilds the stored bytes exactly
  (`sha_match`). It then reads HERE and EVERYWHERE as of that message through the view's own reader, and runs
  `judge::inbound::focus`, the daemon's function, over the input.
- It writes two `jev-probe --replay` input files (old and new) and a numbers-only meta file into a new 0700
  directory. The input files hold the owner's words, so they are working files: deleted after use, never committed.
- **As of the message**: HERE and EVERYWHERE are read through a timeline that pages from the moment the judgment's
  id was minted (a `jdg_<uuid v7>` carries its millisecond, and the turn mints it before the state is built; the
  ledger row's own time is later by as long as the sink waited, 17 minutes for one checkpoint of 2026-12-05), a
  reply, an end or a `did` line written at or after it is not shown, a fork's cut is applied, and a place whose `/new`
  mark postdates the message is excluded and counted, never replayed as a first message (none was, in this window).
- **Scrubbed as the live path scrubs**: every text the tool reads from the store is passed through the daemon's
  own exact-value scrubber over the config's resolved secrets, and the tool refuses to run without them.
  The first run of this measurement was made before that was added (review round 1, B2). Its 182 texts are the same
  182 strings the scrubbed run read, in which the scrubber replaced no vault value. So nothing secret went to the
  judge.
- `jev-probe --replay FILE --pack P [--replay-pack-file F]` asks one pack about each input and prints numbers only:
  the choice, its confidence, its band, and every option's probability.
- `jev-probe --dump-route-cases` writes the labelled route cases' inputs, as the daemon's replay builds them, for
  `--replay`.

## 4. The next step: a `focus` judgment (described, not built)

The owner's words name it: "we need a judgment as to what the current focus of the conversation is ... maintaining
focus ... switching to a new historical topic". On the plan, 10:34: "Yes, and please fold that in with the existing
work unless that already got merged built and pushed". This branch does the state and the words. The judgment is
the next issue.

**The question.** Asked first at `inbound`, for every person's message, on the shared inbound state plus a short
list of recent topics:

- `focus` Choice: `maintain` (the message continues this place's current conversation), `resume` (it returns to an
  earlier topic, here or elsewhere), `new` (a new topic), `unclear`.
- `resumed` Choice, asked only when `focus` could be `resume`: which earlier topic it returns to, from a short list
  of recent topics **with ids**. Jev answers choices and probabilities, not text, so the topics are a list code
  builds: HERE's own topics, the topics of EVERYWHERE's lines, and the place's recent ladder nodes. The view's
  recognition already files topics per exchange (`docs/design/names.md`).

**Who reads it.** The other inbound questions read its answer as a field, so the route, classify and directive
judge the work the message is about:

- `maintain`: HERE as today;
- `resume` of a topic: that topic's exchanges as the context, wherever they were said;
- `new`: neither, so a light new message never inherits a hard earlier one;
- `unclear`: today's behaviour.

It needs its own request ahead of the batch, or one more question in the route lane whose answer the others wait
on. That costs latency on the turn's path, and is the trade the follow-up must measure. It should start in shadow,
labelled against the owner's own turns as route was.

**Staged as its own follow-up issue**, not built here. A draft of its body is kept outside the repository, for Tabitha to file.

**A second follow-up, noted only: the cold-cache fresh re-route of an idle session.** An unsure pick never moves a
session down. So a conversation moved to Opus by one hard turn stays there through days of light messages, as the
channel did from 2026-12-05 to 2026-12-11. Once the prompt cache has expired, the move back costs nothing in cache.
A message after a long idle could be routed as if fresh (no "stay" bias, or the unsure rule leaning to the mode model
from above as well as below). That is the owner's to decide, and it is not part of this branch.

**Not in scope here:** the focus judgment itself; the cold-cache re-route; security.v5's "concealed" wording;
anything outside the inbound state.

## 5. The measurement (2026-12-11)

**The labelled route cases.** 79 cases: route.v14's 71, plus the 8 focus cases. Each focus case has a `here` and an
`everywhere`: a thanks or a greeting in a light conversation while hard work goes on elsewhere; a short "yes" that
inherits THIS conversation's unsolved problem; a message that plainly returns to another place's subject; a trivial
question after a hard exchange days old. Two runs of each arm. `parent` is scored as the daemon runs it (the unsure
answer leans up to Sonnet, never down from Opus or Fable).

| Arm | model (of 79) | at the confirm bar | `must` (of 13) | focus (of 8) |
|---|---|---|---|---|
| route.v14, the old state (no `here`, no `everywhere`) | 74, 74 | 71, 71 | 13, 13 | 8, 8 |
| route.v15, the new state | 74, 73 | 72, 71 | 13, 13 | 8, 8 |

No regression; route.v14's `must` cases all pass. The focus cases pass under route.v14 as well. In a case, the
previous message and the last reply are HERE's newest exchange in both arms, so the cases test the words more than
the fault. The fault shows on the owner's own turns, below.

**directive.v3** before and after its in-place amendment, on its own 49 cases (50 expectations), two runs each: before
50 and 49 met, after 50 and 50. **classify** has no labelled set for the questions it still asks: `classify.v4.json`
labels only `thread` and `scope`, which classify.v5 already dropped (0 of 9 met for v5, by construction). classify.v6's
words are held by its golden request and the core's tests only. That is a gap, said here, and the focus follow-up's
labelled set should cover `kind`.

**The owner's own turns.** The store copy is the backup taken before build 238's install (2026-12-10 14:37), and the
window is the 30 days before its newest judgment. It holds 4,405 recorded route.v14 judgments:

- 4,171 are background jobs' route asks. These build their own input, never read a transcript, and are not person
  turns, so they are left out.
- 27 answered no `model`.
- That leaves **207 judgments of the owner's own turns**: 85 in his direct messages, 4 in a Discord channel, and the
  rest at the terminal (31 messages, 87 checkpoints, briefs or wakes). There is no shared-room judgment in the window.
- All 207 states were read back and rebuilt byte-exactly.
- What the new state changes:
  - the previous message differs in 148 of the 207, and the last reply in 80;
  - 111 have `here = none`: a terminal checkpoint whose turn is the place's only exchange, or a place whose earlier
    exchanges predate the exchange ledger, as the channel's 2026-10-27 exchange does;
  - 59 get EVERYWHERE lines.

Each arm asked Jev about all 207 (picks compared as Jev gave them):

| Comparison | picks that differ (of 207) | down | up |
|---|---|---|---|
| route.v14 on the old state, asked twice (the noise) | 14 | 8 | 6 |
| route.v14 asked again vs the recorded pick | 8 and 12 | | |
| route.v15 vs route.v14, both on the old state (the words alone) | 12 | 7 | 5 |
| route.v15 on the new state vs route.v14 on the old (this branch), run a | **40** | **31** | 9 |
| the same, run b | **34** | **26** | 8 |
| route.v15, new state vs old state (the state alone) | 36 | 28 | 8 |

- **The words alone change nothing beyond the noise. The state does.** About 20 to 26 more picks change than the
  noise, mostly down.
- The moves: Opus to Sonnet 28 and 24 times, Sonnet to Opus 5 and 4.
- 29 and 23 of the changes are at the terminal, almost all checkpoints, briefs or wakes. There the old state's "previous message" was
  the running turn's own opener, which kept a long task's checkpoints on Opus. A typical shift goes from Opus at 0.46
  to 0.50 to Sonnet at 0.55 to 0.70.
- 10 changes in each run are in his direct messages (85 judged).
- The session with the most changes is the owner's DM session (`ses_…461b55e`, 10 of 85). Next come terminal sessions
  `ses_…a8615` (3 to 4 of 12) and `ses_…08ca03` (2 to 4 of 6).

**The 2026-12-05 channel judgments.** One message and three checkpoints in the channel's session:

| Judgment | Recorded (route.v14) | route.v14 asked again | route.v15, new state |
|---|---|---|---|
| The message | Sonnet 0.24 | Opus 0.30, 0.32 | Sonnet 0.46, 0.34 |
| The checkpoint that moved it (`…a6f2e94c`) | Opus 0.57 | Opus 0.59, 0.60 | Opus 0.46, 0.45 |
| The next checkpoint | Opus 0.57 | Opus 0.61 | Opus 0.50, 0.49 |
| The last checkpoint | Opus 0.81 | Opus 0.82 | Opus 0.79, 0.76 |

- For the checkpoint that moved the channel to Opus, the vector goes from Opus 0.67 / Sonnet 0.30 to Opus 0.57 /
  Sonnet 0.36.
- **This branch alone would NOT have kept that channel off Opus.** The checkpoint's own text says the task had made no
  progress for 8 loops. route.v14's stall rule (a stall from bad planning is worth a better model) still reads that
  as Opus's, from the message alone.
- What the new state removes is the 39-day-old reply and the turn's own opener posing as the previous message. Jev is
  less sure of Opus for it, but still picks Opus.
- The channel stayed on Opus through the light messages of 2026-12-11 because an unsure pick never moves a session
  down. That is the cold-cache re-route (§4), and the focus judgment's `new` would stop a light message inheriting the
  stall.
- The 2026-12-11 turns are after the copy was taken, so they are not in it. The next backup holds them.

**Judge spend for this measurement: $0.312** of the $2.00 cap: 18 runs, 2,382 calls. The run-by-run table is kept outside the repository, beside the measurement's outputs.

## 6. The focus judgment, as first built (issue 107)

_Since bundle 246 the route waits for its answer (section 8), and since issue 176 it is asked only for that: not on a
turn whose model the owner chose, nor when the route pack is off._

`focus.v1` is section 4's judgment, built **in shadow only**. It is asked and recorded, and nothing reads it:
no turn, pack, state or word changes because of its answer.

**The question.** At `inbound`, for a person's own message:

- `focus`: `maintain`, `resume`, `new` or `unclear` (the `no_match`);
- `resumed`: which of the recent topics the message returns to, or `none_listed`. It is asked only when there
  are topics.

The words say the current focus counts first: a short reply, a thanks, a yes or a follow-up belongs to `here`
unless the message plainly turns elsewhere, and `everywhere` and `topics` are background.

**The state** (`theseus-judge`'s `builders/focus.rs`, builder `focus` version 1) holds four things:

- the message and its place;
- `here` and `everywhere`, through the route slice's own field builders: the same shape, caps and trim order;
- `topics`: the categories `onto.v1` filed those exchanges under (`item_labels::topics`, `docs/design/names.md`),
  newest first, at most 8, each with its id (`topic:<local>`), its name, its age in minutes and whether it was
  HERE.

`everywhere` and `topics` are trimmed before `here`, and `here` before the message.

**The options are ids.** `resumed` offers the topics' category ids. Each option's text is its number in `topics`,
never its name, so a judgment's record (which keeps its dynamic items) holds ids and numbers only. A topic the
cap left out is no option.

**Off the turn's path, and after the route lane** (`theseus-core`'s `judge/focus.rs`):

- The point's own task (`judge_inbound`), never the turn, starts the focus task behind a gate.
- The gate opens once the route lane's verdict has gone to the turn, or at once when the point asked no route
  pack. Only then is the state built (its own HERE and EVERYWHERE read, and the topics' touches) and the request
  sent.
- The request is one of its own at `Urgency::Shadow`: it only tries for a permit and is shed when none is free.
  So it neither delays the route verdict nor takes a permit a turn waits on.
- The mode is shadow whatever the ladder says.
- It is asked only for a person's own message at a point that asks every inbound pack. Never for a task, a
  brief, a wake, a checkpoint, Theseus's own message or a slash command, and not while
  `[judge.packs."focus.v1"]` is off.

**The record** is the judgment's own row in `judge:focus`:

- its answers, as option ids and probabilities;
- its context's `focus`: the topic ids offered, how many HERE and EVERYWHERE exchanges the state held,
  `build_ms` (the state's build) and `call_ms` (the call's answer);
- `on_path_ms = 0`.

No word of a message is in the row. The words are in the state's blob, as for every pack.

**Measured cost on the turn's path: none.** The turn does none of the focus work and waits for none of it. The
other packs' requests are unchanged, with focus on and off (`tests_focus::the_other_packs_requests_are_unchanged`;
every other pack's golden state and request is byte for byte what it was). Two costs exist, both off the path:

- the build (`build_ms` on each row);
- one more Jev call a message, about 900 tokens in and 100 out: about $0.00004 at the catalog price.

**Tests:**

- `tests_focus`: each message is judged in shadow after its route request, in a request of its own; the row holds
  no word of the message; the other packs' requests are unchanged; and an off pack asks nothing.
- `builders::focus`: the topics are options by id; with no topics only `focus` is asked; and the trim order holds.

In tests the ask is off unless a test turns it on (`JudgeService::focus_in_tests`). Otherwise every test that counts
a point's requests or questions would count one more.

**The labelled set** (`fixtures/eval/focus.v1.json`) has 26 invented cases:

- 8 `m_` keep the focus: a thanks while hard work goes on elsewhere, a short yes that continues this
  conversation's unsolved problem;
- 6 `r_` return to an earlier topic by name or by a plain detail;
- 5 `n_` start a new subject: a trivial question after a hard exchange days old;
- 3 `u_` cannot be told;
- 4 `h_` are the holdout, written before the first run.

The choice rule was written before the first run: at least 21 of 26 cases met in each of two runs, with the words
changed at most once, and never against the holdout. Two runs with the live judge (jev-1.13.0) met **23 of 26
cases each** (39 of 42 expectations), and the holdout met all 7 of its expectations both times. The words were not
changed. The same three misses came both times:

- a "good morning" after a light conversation ten hours old read as `unclear` (0.40, 0.47), where `maintain` was
  wanted;
- a new question sharing a word ("harbor") with another place's topic answered `new` rightly, but `resumed` named
  that topic (0.68, 0.77);
- an ambiguous "is that done yet?" with two earlier subjects read as `maintain` (0.93) rather than `unclear`.

Spend: $0.0022 for 52 calls, of the $1.00 cap.

**What going live would need** (the owner's decision, and a new issue):

1. **His labels.** Label a sample of his own turns' focus judgments: `theseus judge` labels on `judge:focus`
   rows, or a replay of his recorded turns with `theseus-sim judge-input-replay` and `jev-probe --replay`. The
   set above is invented, and the replay of his turns has not been run for focus.
2. **Readers, one at a time, each in shadow first.**
   - The route reads it: `new` means the route judges the message without HERE's work, so a light new message
     never inherits a hard earlier one. `resume` means the resumed topic's exchanges (`names::topics::timeline`)
     stand as the previous work. `maintain` and `unclear` mean today's behaviour.
   - Then classify and directive read it the same way.
   - Each reader needs the focus answer before it asks. That means asking focus first, on the turn's path, which
     adds one call's latency (p50 about 80 ms here). Or the reader takes the previous message's focus.
3. **Topics without a filing.** An exchange `onto.v1` never filed offers no topic, so `resumed` cannot name it.
   The place's recent ladder nodes are the next source.

## 7. The cold-cache fresh route, built (issue 106)

Section 4's second follow-up, built. When a conversation's prompt cache has gone cold, the turn is routed as a
fresh conversation would be (`routing::model::fresh`).

**Cold** means the session's newest reply is older than its model's cache lifetime. That lifetime is the one
the warm-cache rules read (`JudgeService::warm_ttl`: `[cache] ttl` and the profiles'). On a cold cache:

- the cache hold does not apply, so a confident pick switches now;
- a hold an earlier turn left is dropped;
- an answer that names no model (`parent`, or one under the bar) goes to the session's own base: the profile a
  new conversation in that place starts on, which is the mode model under the default config. It no longer goes to
  the model routing moved the session to.

The floor applies as to any pick.

**What does not change:**

- pins (per turn, global, `profile.hold`);
- a task's session, whose `parent` is its parent's model;
- briefs, checkpoints inside a running turn, and a session's first message;
- every warm session.

**The record:** a `route.decided` row whose decision the cold cache changed says `reason = "cold"`. Its open
detail reads, for example, `the cache was cold (3 days idle, past its 60 min life): routed fresh, opus to sonnet`,
and `theseus why` words it. A cold cache that changes nothing keeps the reason it had.

The routing keel file (`routing.rs`) is not edited: the rule is in `routing/model.rs` and the route step.

**Tests:**

- `tests_route_cold` runs through the core: a session moved to Opus, idle past its cache's life, goes back to its
  own Sonnet on an unsure answer, where it stays warm; a confident pick on a cold cache switches with no hold, and
  the old hold is dropped; and a pin, and a decision the cold cache leaves alone, are not `cold`.
- `routing::tests_model` holds the rule: the own base, the floor, and no answer at all.

## 8. The route reads the focus: route.v16 (issue 115)

The owner, 2026-12-12: the context holds historical and local material together; the route judgment should get
metadata saying which part is in focus given the last thing said, and judge from that, with no ceiling on model or
effort. Section 6's `focus.v1` is now read by the route.

**The marks** (`theseus_judge::builders::focus_marks`, pure, so the daemon and the replay run the same rule). Each
earlier exchange the route state shows, in `here` and in `everywhere`, is marked `in focus` or `background`, from the
focus answer and the topics the view files each exchange under (`judge::focus::topics_of`):

- `new`: none is in focus, so a light new message never inherits a hard subject left behind;
- `maintain`: the current subject's exchanges are in focus. The current subject is the topics HERE's newest exchange
  was filed under; a HERE exchange is in focus when it shares one, or when either side has no topic (an unfiled
  exchange of this conversation stays its work, as before); another place's line only when it plainly shares one;
- `resume` of a listed topic: that topic's exchanges are in focus, wherever they were said, and nothing else is;
- anything else gives no marks and the route state is exactly what it was: an answer under its confirm bar,
  `unclear`, a `resume` naming no listed topic (or one no shown exchange holds), a `maintain` with no HERE exchange,
  nothing earlier at all to mark, or an answer later than its bound.

The route slice (version 4) adds `focus` to each shown exchange and one sentence of what the focus judgment found
(`focus`). The marks ride the route slice alone: classify, directive, onto and split read the state they read before,
byte for byte (`tests_focus_marks`).

**The words.** route.v16 is route.v15 with one passage added after the `everywhere` sentence: with `focus`, judge the
work in focus; a `background` exchange is never this message's work however hard it was; an `in focus` exchange is,
wherever it was said, so a hard subject returned to counts and one left behind does not; a short message whose
in-focus exchange is elsewhere inherits that work; `focus = new` means judge the message on its own words. Options,
bars, `no_match`, the persona question and the rollback rules are route.v15's. route.v15 is retired.

**On the turn's path, bounded.** When the acting route pack reads the marks (`judge::focus::route_reads`) and the turn
asks it the model (no pin), the focus ask goes first, at the turn's urgency, and the route lane waits for its answer
at most `FOCUS_WAIT` = 700 ms: about the 95th percentile of the route lane's own answer time (703 ms over the 620
newest route decisions; p50 142, p90 482). Past the bound the route is asked without marks and the focus answer is
still recorded. The focus call measured on the replay inputs below: p50 72 ms, p90 83, p95 91, max 116 (150 calls in
sequence from the workstation, state build included). Every focus row read by the route says how long the turn
waited for it (`on_path_ms`, at most the bound) and whether it was late (`focus.late`); every route row says what it
read (`context.focus`: `read`, `sure`, `marked`, `waited_ms`, `late`). A pinned turn, or a route pack that reads no
marks, asks no focus (issue 176).

**The selection rule, written before any measurement** (kept outside the repository with its frozen hashes): live on
landing only if (1) on the 79 old cases route.v16 keeps `must` 13 of 13, the focus cases 8 of 8 and the model within 1
of route.v15's lower run, in each of two runs; (2) on ten dev mark cases (`packs/route.v16.marks.cases.toml`, M ids)
it meets all but one in each of two runs and beats route.v15 without marks by at least 2 in each; (3) on the five
holdout cases (H ids, frozen before the first run, asked once) all but one in each of two repetitions; (4) on the
owner's recorded messages, on the turns that get no marks, it differs from route.v15 by no more than route.v15's own
noise plus 3. The words could change at most once, on the dev cases only. Otherwise it would land in shadow.

**The measurement** (live Jev, jev-1.13.0; judge spend $0.19 of the $2.00 cap):

| line | route.v15 | route.v16 | holds |
|---|---|---|---|
| 1. old cases, model / must / F | 71 and 72 of 79 / 13 / 8 | 74 and 73 of 79 / 13 / 8 | yes |
| 2. dev mark cases (v15 without marks) | 6 and 6 of 10 | 9 and 9 of 10 | yes |
| 3. holdout | | 4 and 4 of 5 | yes |
| 4. the owner's messages without marks: picks that differ | noise 1 | 0 and 1 (bound 4) | yes |

- The words were changed once, on the dev cases: the first text met 8 and 7 of 10; the added sentence (a short
  message returning to an in-focus exchange elsewhere inherits it) took both runs to 9. Line 1 was measured again
  with the final words. No label was changed.
- The misses: M9 and M3 (once each), and the holdout's H4. H4 and M3 have the same shape, a short return to a review
  begun in another place, which route.v16 still sends to Sonnet half the time.
- **The owner's messages**: the 151 person messages of the 31 days to 2026-12-12 in a store copy, each read as of its
  own moment (section 3's tool, which now also writes each message's focus input and each exchange's topics,
  `theseus-sim judge-input-replay`, then `judge-focus-marks`). focus.v1 was sure of `maintain` 64 times, `new` 40,
  `resume` once; 46 answers were unsure or unclear. 72 messages got marks (64 maintain, 8 new); a sure `new` with
  nothing earlier to mark gave none (32). On the 72 marked turns 3 picks changed in each run, all down (route.v15's
  noise there: 1); two changes held in both runs, Opus to Sonnet on a continuation. The four turns whose pick changed
  are listed (ids and the two picks only) for the owner to label in the issue's report, outside the repository.
- 90 of the 138 messages before 2026-12-11 had at least one exchange `onto.v1` had filed; the 13 after it had none, so
  a `resume` there cannot name its topic and gives no marks (section 6's "Topics without a filing").

**Tests**: `tests_focus` (each message is judged for focus before its route request, which reads it; the route
request waits for the focus answer; the other packs' requests are unchanged; an off pack asks nothing),
`tests_focus_route` (a sure `new` marks the earlier exchange background in the route state, and the first message has
nothing to mark; an unsure answer leaves the state unmarked; a late answer holds the route its bound and no longer,
and is still recorded, said to be late), the judge crate's `tests_focus_marks` and `focus_marks`'s own tests (each
rule above, the alignment of marks with the lines shown, and the mark cases built as the daemon builds them).

## 9. route.v19: the step up as a fact, and the design follow-up (issue 120)

The owner's review of route.v16's and route.v17's picks found two misses: case W30 (a mechanical port stalled three
loops on a cheaper model) went to Opus where his pick is Sonnet, and short follow-ups inside a discussion of how a
whole system should work went to Sonnet where he labelled some Opus. route.v18 (bundle 244) failed its rule and never
shipped; its name is not reused.

**route.v19** is route.v17 with three passages changed:

- The stall rule reads `next_model_up`, a fact the daemon works out from the newest of `task_models` (a light model
  steps up to Sonnet, Sonnet to Opus, Opus to Fable; `judge::route_facts`, `builders::route_facts`), as it already gives
  `cheaper_model`. A task's own failing loops are such a stall, not Opus's "attempt that failed". The fact is written
  into the state only for a route version that reads it (`reads_next_model_up`: route.v19 on).
- A short follow-up inside an `in focus` discussion of how a system or one of its mechanisms should work is Opus's when
  it asks for a judgement that matters; one asking for an explanation, a clarification or a status is judged as any
  other message.
- Opus's "attempt already failed" names that a checkpoint saying a task's own loops keep failing is a stall, which the
  instructions route.

**Measured against a rule written and hashed before any run** (one allowed wording change, used once, on the invented
cases only; no label moved):

| line | route.v17 (a / b) | route.v19 (a / b) | holds |
|---|---|---|---|
| 1. 79 labelled cases: model met, must, F | 72, 74; 12 of 13; 8 of 8 | 73, 73; 13 of 13; 8 of 8 | **no** (run b: 73 against 74) |
| 2. mark cases (15) | 12, 13 | 13, 13 | yes |
| 3. the owner's eleven labelled turns | Sonnet 6 and 5 of 6 kept; Opus 0 of 4 | Sonnet 5 of 6 kept; Opus 2 and 3 of 4 | yes |
| 4. raises over route.v17 on 56 other marked turns (bound 0 + 3) | | 0 and 0 | yes |

**Live on the owner's call, against the rule.** It missed line 1 by one case in one run (it lost two cheap cases, W3
and L7, and gained W30; route.v17's own two runs differ by two). The owner decided on 2026-12-13 to put it live
knowing that. The ladder's adoption row says so in its reason (`ladder::adopt::WHY_ROUTE_V19`), so the store records
that this version went live by his decision and not by its rule. route.v17 is retired byte for byte
(`packs/retired/route.v17.toml`, `pack::RETIRED`, `RETIRED_ROLLBACK` and the retired texts); its judgments still list,
read and label. The labelled cases (VERSION 11) and the mark cases declare route.v19, and no case or label moved.

## 10. route.v20: a quick-reply option on Cerebras (issue 131)

**route.v20** is route.v19 with one option added, `gpt_oss` (gpt-oss-120b on Cerebras), for a quick reply in
conversation that needs nothing but the model's own knowledge. Every other word is route.v19's, the marks and the
step up included. It went live on landing, unmeasured: its comparison with the other options is issue 11's. The
protocol, the model's row, the routing floor's new context fit and what is open are in `chat-completions.md`.

## 11. route.v21: the reply's shape beside the model (issue 131, part 2)

**route.v21** is route.v20 with two questions asked in the same call, `tools` (`needs_tools` or `no_tools`) and
`history` (`none`, `recent` or `much`), neither deciding the pack. The marks, the step up and every option's words are
route.v20's. The daemon acts on the two only where they can act (this turn's own verdict, a pack that acts, each
answer at its bar, a turn neither pinned nor steered): a quick reply is compiled small and without tools for the model
that answers it. It went live on landing, unmeasured. `quick-replies.md` has the whole of it.

## 12. route.v22: the trivial turns are gpt_oss's (issue 131, part 3)

**route.v22** is route.v21 with the trivial and quick turns (a greeting, a thank-you, an acknowledgement or a remark
that asks for nothing, a one-line factual answer, needing no tool and little or no history) given to `gpt_oss` alone,
where route.v21's Haiku option named them too; the `model` instructions and `parent` name the one exception to the
`cheaper_to_stay` rule. The marks, the step up, the two shape questions and every other word are route.v21's. The
daemon sends such a reply as a one-turn detour (`quick-replies.md`, section 6). It went live on landing, unmeasured.

*— written by Tabitha/Claude*
