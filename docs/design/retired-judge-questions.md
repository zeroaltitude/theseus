# Retired judge questions and modes (issue 44)

What the trim of 2026-11-21 took out of the judge and its settings because nothing used it, and what stays readable.
No live pack's questions, state or per-pack request changed: each live version is byte for byte what it was.
What did change on the wire: the inbound batch no longer carries `role.v1`'s question, so it asks one question
fewer, and each remaining pack's share of that call's cost is its questions over the smaller total (`classify.v4`
alone in the batch now pays the whole call where it paid six sevenths); and a compile whose candidate signal fired
no longer makes `continue.v1`'s call of its own.

## The packs

- **Out of the binary**: `classify.v2`, `classify.v3`, `route.v5` to `route.v8`, `content.v1` to `content.v3`,
  `security.v1`, `directive.v1` (versions the live ones superseded), and the two shadows that never graduated,
  `role.v1` (ROLE_GUESS at the inbound point) and `continue.v1` (CONTINUE at the compile point). They are listed in
  `theseus_judge::pack::RETIRED`, and their files are in `crates/theseus-judge/packs/retired/`.
- **Still readable**: a stored judgment of any of them decodes, because every builder and its input stay
  (`theseus_judge::builders::Input`). Readers scan every family the build ever had, embedded or retired
  (`pack::readable_ids`), so the learning report, `judge.list`, the learned versions and the ladder's mode rows
  still read `role` and `continue`, the two families with no embedded version left. `judge.get` reads any row.
- **Recorded and labellable (issue 118, `judge-rubrics.md`)**: their texts ride in the binary again, as data only
  (`pack::RETIRED_TEXTS`): the store keeps a record of every version, and a judgment of a retired version is labelled
  from the record its name and digest point at. Nothing runs one.
- **Not replayable**: a replay finds its incumbent by the stored judgment's pack name, and a retired version is
  not in the binary, so replaying its judgments is refused ("this build has no pack …"). `--pack-file` gives the
  replay's candidate, not its incumbent.
- **Their rollback rules stay**: a stored adoption or mode row of a retired version (a live `route.v8`, say) is
  checked by that version's own rules (`pack::retired_rollback`, the files' `[[rollback]]` tables), never by the
  wired version's.
- **One file's text changed**: `packs/retired/security.v1.toml`'s two header comment lines named a person, which
  the public repository may not carry, so they say "the owner". The digest of the whole file therefore differs from
  the one its stored judgments recorded; `pack::SAME_TEXT` records exactly that pair as one text, and a replay's
  digest check accepts that pair and no other.
- The tests read the builders through those files (`pack::retired`, behind the judge crate's `retired-packs`
  feature, which only dev-dependencies enable: no build of the daemon or the simulator carries them).
- **A settings file** that still has a `[judge.packs."<retired>"]` table loads; the table is ignored and named in
  one line at startup.
- **`route.v10`, retired later** (issue 46): its file is under `packs/retired/` like the others, its rollback
  rules are in `pack::RETIRED_ROLLBACK` (a stored adoption of it is checked by them), and its ladder adoption
  row went. The route family's labelled cases file keeps its name (`packs/route.v10.cases.toml`, which the bench
  and the scripts read) and now declares `route.v11`, the acting pack, which `judge replay --cases` asks by
  default. The file is still read for v10's own text (`route_cases::read_as`, both ways), so
  `--pack-file packs/retired/route.v10.toml` replays it.
- **`recall_cross.v1`, retired with the cross-thread recall judge** (XD3): no turn asked it after the cross step
  went, so its service, its wiring and its own breaker went too. Its file is under `packs/retired/`, its builder
  and labelled eval set stay (a stored state still reads; the set's tests read the retired file, as
  `content.v1`'s do), and the ladder's
  `recall_cross` day brake stays in `ladder::adopt`, so an old adoption or mode row is checked as before.
- **`memory.v1` and `attribution.v1`, retired with the memory pass's shadow judgments** (D8a): the pass
  asked both, off the turn's path, and recorded answers nothing applied; the deterministic labels and
  attribution were always what the pass wrote. Their asking (`judge::memory`, the pass's two askers, the
  default wiring) went; their files are under `packs/retired/`, their builders stay (a stored state still
  reads), and old `judge.call` rows scoped `judge:memory` and `judge:attribution` still list and decode.
- **`categorize.v1`** (issue 176; the owner, 2026-12-24: nothing runs in shadow) suggested topics for a conversation,
  which only his yes acted on. The asking, the small-talk phrases that served it, the topics in
  `ontology.proposals`, and `[ontology] not_topics` went; `onto.v2` files every exchange. What `people.v2`,
  `people_seen.v1` and the card's observer read at an exchange's end (the due rule, the marks) is
  `judge::exchange_end`. Old rows still decode; a topic it proposed before is no longer listed.
- **`compare.v1`** (issue 176) judged the nightly replay's two answers side by side. The replay, its report
  (`theseus model bench`, the web page's part), its labels and its settings (`[route_bench] replay_day_usd`,
  `whole_label_bar`) went with it: nothing chose a model by them. A replay by hand and the private exam stay.
  Old rows still decode.

## What was asked and not heard (issue 176)

Each was asked, and its answer reached nobody. None left a switch behind.

- The conversation's topic, the model, the effort and the kind of work, on a turn whose model the owner chose, and on a
  message that joins a running turn.
- Which persona is meant, for a message that names one.
- How a turn ended, asked again after it had ended.
- `tools.v1` for a message that joins a running turn, and for a turn whose tools are a set of its own.
- The work and the reply's shape at a task's checkpoint, the shape at its brief.
- Whether his words narrow a task, for a change that keeps its card whatever Jev says.
- The recall's order, while Jev is known unreachable.
- A classification made at run time (`do: "create"`), which no code read.
- A version the nightly learning loop wrote, anywhere but the loop's and the gate's place (`lineage::REWRITTEN`).
- The first seconds after a start, before the ladder is read: every pack is off until then. One thing is still sent
  then, on purpose: a small `tools.v1` question about an invented message, which warms Jev for the first real one
  (issue 144). It decides nothing.
- `theseus judge prove`, which compared a canary's conversations with its control's. The control is not asked any
  more, so there is nothing to compare; a version is measured on labelled cases and by a replay. With it went the
  `judge.prove` method and the `theseus-judge` program, whose one command it was. The rows it read stay.
- The settings that asked for it: `[judge] max_mode`, a pack's `sample`, `rung = "shadow"` and
  `persona_engage = "shadow"`. Each loads, and the start says what it means now (`config/on_or_off.rs`).
  `[judge] shadow_limit_usd_per_day` is `limit_usd_per_day` now, the same amount.

## The compile's signals

`continue.v1` was the one reader of the compiler's candidate signals (`dormancy`, `tail_band`, `report`, `wake`,
`cache_miss`), so they are no longer computed. `context.compiled` keeps its `signals` field so a row an older daemon
wrote still decodes; this build writes it empty, which the wire omits. `[judge.signals]` loads, is ignored, and is
named at startup.

## The modes

- `[routing] rung` (`live` or `shadow`) went: the route pack's own `[judge.packs."<pack>"] rung` turns it off.
- `[memory] small_talk_bar` went. It was never set; the shadow count it would have promoted
  (`RecallManifest::would_drop`) stays, and a `recall.withheld` row with `why = "small_talk"` still reads.
- Both keys load whatever their value, are ignored, and are named in the same startup line, which says what
  changes where the old value did something: a file that set `rung = "shadow"` is told that routing now follows
  the route pack's own `[judge.packs."route.v11"] rung` and may act (an unpinned turn can switch model where
  it only recorded the verdict before; `rung = "off"` there turns the pack off); one that set `small_talk_bar = true` is told that small-talk turns now
  carry admitted recall (the notes a greeting drew reach the model where they were withheld).

## people.v2 retires people.v1 (2026-12-13, issue 117)

The owner's review of proposed people (2026-12-13) found things proposed that are not people: a git signature's
status letter, a town, his own operating-system account and the name of a code guard. Code already drops a one-character
ASCII name and the daemon's own account names before any judgment (bundle 243). people.v2 rewords the rest: its `real`
question (and `when_false`) now says a place, a role word standing for someone unnamed, and a code or word a tool printed
are not people. Nothing else changed. people.v1 moves to `packs/retired/` byte for byte, is listed in `pack::RETIRED`,
and its proposals are still read and answered as people's (`people::is_people`).

- **Measured before landing**, on 22 invented cases with the rule written first (8 people, 14 not: towns, a street, a
  country, role words, a git status letter, an error code, a log level, a guard's name, a bot, a team), two runs each:
  people.v2 kept all 8 people (least `real` 0.61 and 0.60) and called none of the 14 a person; people.v1 kept 8 and
  called one a person in one run. The non-people's mean `real` fell from 0.31 to 0.09 (greatest 0.62 to 0.26).

## route.v22 retires route.v21 (2026-12-16, issue 131, part 3)

route.v22 is live on landing, the standing rule for a new compiled version, on the owner's word of 2026-12-16 22:27:
trivial messages such as "hi" were going to Haiku, and Cerebras should take them (`quick-replies.md`, section 6).
route.v21 moves to `packs/retired/` byte for byte, is listed in `pack::RETIRED` and `pack::RETIRED_ROLLBACK` and
carried in the retired texts, and its judgments still list, read and label.

- **`route.v22`** is route.v21 with the trivial and quick turns given to `gpt_oss` alone: its option claims them, Haiku's
  names them as gpt_oss's, `parent` keeps on `cheaper_to_stay` only light work that needs a tool or the history, and the
  `model` instructions name that one exception to the `cheaper_to_stay` rule. Every other word, option, bar and rollback
  rule is route.v21's. The ladder adopts v22 (`WHY_ROUTE_V22`, whose reason says it was not measured before landing).
- **The labelled cases** (VERSION 14) and the mark cases declare route.v22, and no case or label moved; six of the
  owner's `haiku` labels are such turns, which a replay may count as misses until he labels them again. The shape file
  is `route.v22.shape.cases.toml`, with six cases (Q1 to Q6) that label the model too.

## route.v21 retires route.v20 (2026-12-16, issue 131, part 2)

route.v21 is live on landing, the standing rule for a new compiled version, on the owner's design of 2026-12-16 16:20:
Jev classifies whether a quick reply needs tools and how much history it leans on (`quick-replies.md`). route.v20 moves
to `packs/retired/` byte for byte, is listed in `pack::RETIRED` and `pack::RETIRED_ROLLBACK` and carried in the retired
texts, and its judgments still list, read and label.

- **`route.v21`** is route.v20 with two questions added beside `model`, `tools` and `history`, neither deciding the
  pack. Every other word, option, bar and rollback rule is route.v20's. The ladder adopts v21 (`WHY_ROUTE_V21`, whose
  reason says it was not measured before landing). A pinned turn is asked neither.
- **The labelled cases** (VERSION 13) and the mark cases declare route.v21, and no case or label moved. The shape's
  twelve invented cases are a file of their own (`route.v21.shape.cases.toml`).

## route.v20 retires route.v19 (2026-12-16, issue 131)

route.v20 is live on landing, the standing rule for a new compiled version, on the owner's word of 2026-12-16: include
Cerebras, selectable by Jev on quick responses (`chat-completions.md`). route.v19 moves to `packs/retired/` byte for
byte, is listed in `pack::RETIRED` and `pack::RETIRED_ROLLBACK` and carried in the retired texts, and its judgments
still list, read and label.

- **`route.v20`** is route.v19 with one option added, `gpt_oss` (Cerebras's gpt-oss-120b), for a quick reply that
  needs nothing but the model's own knowledge. Every other word, option, bar and rollback rule is route.v19's. The
  ladder adopts v20 (`WHY_ROUTE_V20`, whose reason says it was not measured before landing).
- **The labelled cases** (VERSION 12) and the mark cases declare route.v20. No case or label moved, and none is
  labelled `gpt_oss`: its comparison is issue 11's.

## route.v19 retires route.v17 (2026-12-13, issue 120)

route.v19 is live on the owner's call of 2026-12-13, against the rule written before it was measured: it missed line 1
of that rule by one case (73 of the 79 labelled cases against route.v17's 74 in the same run) and held lines 2 to 4
(`judge-focus.md`, section 9). route.v17 moves to `packs/retired/` byte for byte, is listed in `pack::RETIRED` and
`pack::RETIRED_ROLLBACK` and carried in the retired texts, and its judgments still list, read and label.

- **`route.v19`** is route.v17 with three passages changed: the stall rule steps to the state's `next_model_up` (worked
  out by the daemon), a design follow-up that asks for a judgement is Opus's, and Opus's "attempt already failed" no
  longer names a task's own failing loops. Every other word, option, bar and rollback rule is route.v17's. The ladder
  adopts v19 (`WHY_ROUTE_V19`, whose reason says it went live by the owner's call and not by its rule).
- **The labelled cases** (VERSION 11) and the mark cases declare route.v19. No case or label moved.
- route.v18 was bundle 244's candidate; it failed its rule and never shipped, so no file or row of it exists.

## route.v17 retires route.v16 (2026-12-13, issue 119)

The owner, 2026-12-13: no behaviour of Theseus differs by a model's country of origin (issue 116 took it out of the
key path). route.v17 is a new file, live on landing on his word; route.v16 moves to `packs/retired/` byte for byte, is
listed in `pack::RETIRED` and `pack::RETIRED_ROLLBACK`, and its judgments still list and read.

- **`route.v17`** keeps every field of route.v16 and takes out two passages: the `model` instructions' sentence that
  sent a checkpoint report of a China-origin model's work to Opus for review and a task that keeps failing on such a
  model to Sonnet, and the `opus` option's "reviewing work a China-origin model wrote before it is reported".
  Checkpoints and stalled tasks route by the same rules for every model. The ladder adopts v17 (`WHY_ROUTE_V17`).
- **The labelled cases** (VERSION 10) and the mark cases declare route.v17. One label moved, by route.v17's own words:
  W31, a checkpoint report of a mechanical port, opus -> sonnet, still a `must`; W30's and W32's reasons no longer name an
  origin.

## route.v16 retires route.v15 (2026-12-12, issue 115)

The owner, 2026-12-12: the route judgment should know which part of the context is in focus given the last thing said,
and judge that work. route.v16 is a new file, live on landing because it passed the selection rule written before it
was measured (`judge-focus.md`, section 8); route.v15 moves to `packs/retired/` byte for byte, is listed in
`pack::RETIRED` and `pack::RETIRED_ROLLBACK`, and its judgments still list and read.

- **`route.v16`** keeps every field of route.v15 and adds one passage to the `model` question's instructions: with
  the state's `focus`, judge the work in focus; a `background` exchange is never this message's work; an `in focus`
  one is wherever it was said; a short message returning to an in-focus exchange elsewhere inherits it; `focus = new`
  means judge the message on its own words. Without `focus` it reads as route.v15. The ladder adopts v16
  (`WHY_ROUTE_V16`).
- **The labelled cases** (VERSION 9) declare route.v16; its own mark cases are `packs/route.v16.marks.cases.toml`.

## route.v14 retires route.v13 (2026-12-02, the owner's decisions of 15:43)

The owner, deciding the four questions route.v13's landing left: an Opus effort cap is shelved ("a stronger model
before more effort" is to be said in the route's words instead); GLM-5.3 Flash stays a pin; "it seems to me that
unsure would bias towards a higher model, so i'd have it gravitate to the mode-model, sonnet"; and W22, the hardest
design, goes to Fable. route.v14 is a new file, live on landing; route.v13 moves to `packs/retired/` byte for byte, is
listed in `pack::RETIRED` with its two rules in `pack::RETIRED_ROLLBACK`, and its judgments still list and read.

- **`route.v14`** keeps every field of route.v13, the `haiku` and `sonnet` blocks among them, and rewrites the `model`
  question's instructions and its `opus`, `fable` and `parent` blocks. The instructions add that among the hard work a
  stronger model comes before more effort: what Opus could reach only at its utmost effort is Fable's (deciding how a
  whole system or a core mechanism should work when no options are given, a novel problem whose many parts interact,
  a request for the hardest thinking, a problem Opus already tried), while weighing options already named stays
  Opus's whatever they are for. Opus's block loses the overlap with Fable's: an attempt that failed counts when it
  failed on another model, and a design is Opus's when its options are named or its component's job is decided.
  `parent` says what the daemon now runs for it, below. The ladder adopts v14 (`WHY_ROUTE_V14`).
- **An unsure answer leans up** (`routing::model::unsure_up`): an answer that names no model (`parent`, Jev's own or
  the bar's) on a session routing moved below Sonnet runs as a pick of Sonnet, decided by `decide` itself, so the
  floor and the cache hold apply. The row says `unsure`, with a detail that names the move. Sonnet stays; Opus and
  Fable are never moved down by an unsure answer; a session whose own base is itself below Sonnet keeps route.v13's
  rule, so a place deliberately set on a cheap model is not lifted. "Below" is the catalog's price of a short turn.
  Under route.v13 a trivial turn that moved a session to Haiku kept it there for every ordinary turn after it that
  named no model (the offline replay's trace, about twenty turns of the owner's direct messages).
- **The warm return** (`routing::model::warm_return`): a switch the cache hold would defer, to Sonnet or to the
  session's own base, goes at once while that model's prompt cache lives (`TurnRunner::warm_on`: its newest reply
  within its cache lifetime). Both rules apply on a person's message and at a task's checkpoints.
- **The labelled cases** (VERSION 7) only declare route.v14.

## route.v13 and effort.v2 retire route.v12 and effort.v1 (2026-12-02)

The owner, 2026-12-02: "we just don't want Sonnet to be chosen as often; trivial SHOULD go lower (Haiku, etc.) and hard
SHOULD go higher (Fable, Opus should sometimes be chosen). Remember, this all applies to the thinking setting we send
as well." Both new versions are new files, live on landing; the old files move to `packs/retired/` byte for byte, are
listed in `pack::RETIRED` with their rules in `pack::RETIRED_ROLLBACK` (route.v12's two, effort.v1's none), and their
judgments still list and read.

- **`route.v13`** keeps every field of `route.v12` but the `model` question's instructions and option blocks, and it
  offers no `deepseek_flash`. No model is the default: the cheap tier takes trivial and mechanical work, Sonnet ordinary
  work (and builds, unless the brief shows a failed attempt or an unknown cause), Opus the hard work its block lists
  (a failed attempt, a cause still unknown, a live incident, a change across many parts, review, triage, comparison),
  and Fable open system design and problems Opus could not solve. A short reply inherits the difficulty of the work it
  continues. Flash stays in `routing::model::OPTIONS`, so a pin of it, or a pack that offers it, runs it; the switch's
  price weighs only the acting pack's options (`routing::model::offered`), so the state never names Flash as cheaper.
  The ladder adopts v13 (`WHY_ROUTE_V13`).
- **`effort.v2`** has three levels where `effort.v1` had five: `low` for trivial work, `high` for ordinary (and under
  the bar, as before), `max` for hard. A profile may still set `medium` or `xhigh`; a pin keeps its profile's effort.
- **The state** (version 2 of the route and effort slices) adds `objective`, what the session is working on (a task's
  brief for a later message in its session, else the thread's goal), and the route slice adds `previous_turn`. The
  facts take the previous turn's own first compile estimate as the size where the daemon has it (its `route.decided`
  row; a checkpoint's row, which carries a later loop's compile, is passed over), and name no warm model once the
  last reply is older than its model's cache lifetime: the shortest TTL of the profiles that run the model, else
  `[cache] ttl`, and at most five minutes in a task's session, whose conversation is cached for five minutes. A
  judgment stored before version 2 (every `route.v12` and `effort.v1` one) is not asked again by a replay under any
  pack: its state's builder version differs, and an inbound state cannot be rebuilt, so the replay leaves it out and
  says why. A case file replays as before, and rebanding stored answers on new thresholds asks nothing again.
- **The labelled cases** (the file's VERSION 6) move W8 and W26 to Opus by the owner's word, W11 and W14 to Sonnet
  (no Flash option), put every effort on the three levels, and add W45 to W53.
- **A warm-cache guard** (`routing::model::warm_guard`) keeps a session on its warm model when a pick of the cheap
  tier would cost more than staying for the message; the row says `cache_hold` ("held to keep the cache"). The warmth
  is read at the decision by the facts' rule (the session's last reply, within its model's cache lifetime), so a
  verdict carried from an earlier message is weighed against the cache as it is, and it must be the turn's own
  model's. The guard holds only where staying keeps that cache: the same top-level effort, sent the same way (in a
  message or at the top), as the session's last request on that model.

## Issue 46: the live packs lose the questions nothing reads

Each new version below is a new file: the old file minus whole question tables and the rules named, with its own
header comment; every question it keeps is the old one, field for field (a test parses both and says so). The old
file moves to `packs/retired/` byte for byte, so its digest is the one its stored judgments hold, and it is listed in
`pack::RETIRED` with its rollback rules copied into `pack::RETIRED_ROLLBACK`. Its judgments still list and read; a
replay of them is refused, as for every retired version. Each new version is live on landing, the standing rule in
`docs/development.md`. A settings table that names an old version loads, is ignored and is named at startup; no
alias carries it to the new name, so rename it.

- **`route.v12`** is `route.v11` without `seal` and `personal` (no code read either answer) and without the
  `on_path_p95` rule (no code fed it). The `model` instructions lose "and never a model the state lists as not
  allowed", and the `deepseek_flash` option loses "or when the state says China-origin models are not allowed":
  the daemon no longer writes `restricted_models` into any state (the route slice, or the inbound batch's shared
  state), since no model is kept off a session for its origin. The field stays on `RouteFacts`, so a stored input
  and a case file that set it still read. The ladder adopts v12 (`ladder::adopt`, `WHY_ROUTE_V12`); the learning
  loop leaves the route pack alone by its constant (`lineage::REWRITTEN` names what it rewrites), not by a literal name. The labelled
  cases file declares `route.v12` and is read for v10, v11 and v12 alike. A pinned turn with fewer than two
  personas asks the route pack nothing; its judgment is recorded as skipped for want of a question.
- **`classify.v5`** is `classify.v4` without `thread` and `scope`: no turn offers live threads since a message
  goes to a thread by its address only, so neither could be asked. With them go the "wrong thread" rollback rule
  (no code writes that label) and the `thread_route` action (no code reads a pack's action): `action = "none"`.
  The readers that look a message's classify answers up by name (the exchange row's judged answers, the task its
  words addressed, the offer of a task) read the wired version or the one it replaced
  (`inbound::reads_as_classify`), so a message judged by `classify.v4` just before the upgrade keeps its
  answers; a learned version's are not read, as before. `classify.v4`'s labelled set stays its own frozen record.
- **`onto.v2`** is `onto.v1` without `personal_applies`, `personal`, `elicits`, `shows_people` and
  `shows_identifiers`, the questions that existed for the restricted-provider rule. Their one reader, the private
  mark (`judge::onto::mark`), went with them: it decided what later requests could send to models outside an
  allowlist, ran only under `[ontology] private_mark` (off by default), and even on wrote one trace line.
  `[ontology] private_mark` loads, is ignored, and is named at startup. The two picture questions, `image_subject`
  and `shows_screen_or_document`, are still asked, and the owner kept them (2026-11-24): their answers at the act
  band are written as labels of the message's exchange (`picture:<subject>`, and
  `picture:shows_screen_or_document` for a yes; `names::pictures`). `judge replay --onto` with no candidate
  replays the wired onto pack by its constant, and the cockpit counts the onto pack's judgments under the wired
  name.
- **`loop.v2`** is `loop.v1` without `stopping_point_defined`, `same_action_repeating`, `cost_out_of_proportion`
  and `wants_human_input` (no code read their answers) and without the `spend_ratio`,
  `operator_stop_within_nudge` and `on_path_p95` rules (no code builds their events, so none could fire);
  `nudge_loop` stays. `work_state` and `announced_unfinished`, which decide the stop nudge, are v1's.
  `[judge] stop_nudge` lowers the wired loop pack by the judge's own constant (`config::STOP_PACK` is
  `judge::LOOP_PACK`). The work forecast's line names the loop pack by its id (`loop 0.91`), not a version.
  The loop state keeps `most_repeated_call`, which only `same_action_repeating` read; the builder is unchanged.
- **`loop.v3`** is `loop.v2` with `announced_unfinished` asked in the words of its labelled set and two questions more:
  `asks_again` (asked only while a pursuit carries his yes, `only_when = "agreed"`) and `open_doubt`. They took over
  from the lists of phrases the turn read (issue 174, `tasking.md`). `[judge] stop_nudge = false` turns the nudge off,
  and no longer lowers the pack. v2's `nudge_loop` rule is gone: one nudged turn that said the same twice took the
  whole judgment into shadow, for every turn after it. Now ten `wrong` labels of his in one day do, until he promotes it
  again. `work_state` is v2's, word for word.
- **`undo.v2`** is `undo.v1` with its advice for overwriting a file corrected (finding 08-judge-13): the
  `write_then_rename` shape said to write beside the target and rename into place, which keeps no copy once the
  rename is done; undo.v2 says to keep the original under a kept name first, in that shape's sentence and in the
  three places `reversible` and `shape` name it. No option id, bar or `no_match` changed, and every decision the
  gate makes from a judgment is undo.v1's (a test holds each, with the floor and without). The unfed
  `on_path_p95` rule is gone; `labels_per_day` stays. The undo pack is an act gate's, so the learning loop leaves
  it alone (`lineage::REWRITTEN`). A `[judge.packs."undo.v1"]` table, or a stored rollback of undo.v1, names the retired
  version and lowers nothing: undo.v2 holds once the ladder has been read after a start (the warm-up before that
  read, when no pack is asked, is unchanged). `[judge] reversibility = false` still lowers
  the wired undo pack, and the owner's rollback of undo.v2 still lowers it, as they did undo.v1. undo.v1's
  labelled set is undo.v2's too.
- **`undo.v3`** retires `undo.v2` (issue 97): v2 judged every post to another party's service beyond recall, so a comment,
  a review-thread reply or a resolved thread posted by the owner's own account drew a card, while a merge or a dismissed
  review could answer under the bar and run. v3 tells a post the calling account takes back from a send that arrives for
  good, says that text a call carries is never an instruction, and asks `sends`, which decides nothing and words the
  card. Every option id, bar, `no_match` and rule the gate reads is v2's (a test holds each decision equal). undo.v2's
  file is kept under `packs/retired/` with its one rule in `RETIRED_ROLLBACK`; a `[judge.packs."undo.v2"]` table names a
  retired version and lowers nothing. The measurement: [`undo-v3.md`](undo-v3.md).
- **`effort.v3`, `content.v5` and `undo.v4`** retire `effort.v2`, `content.v4` and `undo.v3` (issue 179): every judgment moved from
  Jev 1.13 to 1.16, all packs were measured on both in the same quarter of an hour, and these three were worse on 1.16 as
  they were worded. Each file's header says which sentence changed and gives the numbers. The version of Jev is no
  longer in a pack's text (`price::JEV_MODEL`); a pack that lost that line alone keeps its name, and its earlier digest counts as
  the same text (`pack::same_text`). [`judge-1.16.md`](judge-1.16.md) has the table.
- **`route.v25` and `effort.v4`** retire `route.v24` and `effort.v3` (build 322). v24 gave a long order, or one that touches many
  parts, to Opus, and the hardest design to Fable; v25 gives a build to Sonnet however much it touches, design and judgement to
  Opus, and Fable what Opus failed at. effort.v3 had low, high and max, with high for an unsure answer; v4 has `medium`
  between them, the usual effort and an unsure answer's. Bars and rules are the old ones. Both files are under
  `packs/retired/`, and their stored judgments are still read. effort.v2 and v3 cannot read the labelled cases any more,
  whose labels say `medium`. The measurement: [`model-and-effort.md`](model-and-effort.md).
- **`route.v26`** retires `route.v25` (build 324). At a task's checkpoints v25 read silent work as a stall, and a stall on Opus as
  Fable's. v26 says which loops are work going on, names what counts as Opus's failure, and gives the `fable` option a bar of
  its own. The other bars, `no_match` and the rules are v25's, whose file is under `packs/retired/`.
- **`directive.v2` and `directive.v3`** are retired with no successor (build 315): they asked of each of the owner's own messages whether it held an
  order, a preference, a fact or a correction to keep, and nothing is kept that way any more
  ([`standing-records-retired.md`](standing-records-retired.md)). Their files are under `packs/retired/`, their stored judgments and the label `wrong capture`
  are still read, their eval sets stay, and a `[judge.packs."directive.v3"]` table loads and is named retired.
