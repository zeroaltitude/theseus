# The capture bar: `directive.v3` (issue 101)

**History.** Capture, its pack and the standing records are retired in build 315: [`standing-records-retired.md`](standing-records-retired.md).

## What happened

On 2026-12-11 the owner asked a question in his DM: why some cards gave him nothing he could judge a classification by.
`directive.v2` read it as a `preference` at confidence 0.54. The core kept it as a standing record, scoped to the DM,
and posted "Kept your words as a standing record". The owner revoked it twenty seconds later: "A question is also not a
preference".

The same morning a review of the live standing records found five more machine captures, and four were wrong:

- a request for one lookup of a person, kept as a fact;
- a one-time "untrust this repo", kept as an order;
- a fragment of the conversation ("but you also restarted"), kept as a preference;
- a question with "my worry is ...", kept as a fact.

The owner revoked them all. Those revokes counted as "wrong capture" labels, so v2's own rule (`labels_per_day`, 3)
rolled it back to shadow.

## Two causes, two fixes

**The bar.** Issue 57 made the core keep a record in the confirm band (0.50 to 0.80) as well as in the act band, told
with an undo. Its reason: the owner wants approvals only where an act is dangerous and cannot be undone. Only an `order`
stayed asked. The pack's header still said it asked between 0.50 and 0.80. Every wrong record that morning was kept
below the act bar. A wrong record shapes every later answer until the owner finds and revokes it. The owner: "75% or
above seems right".

So `capture::decide` now keeps only in the act band, and the act bar is **0.75** in `directive.v3` for both questions:

- for `kind`, it decides what is kept;
- for `scope`, it decides when Jev's scope is trusted over "where the words were said".

Confirm stays at 0.50. Between 0.50 and 0.75 the owner is asked: keep, keep everywhere, or not this (`why: "unsure"`;
the ask line says "I was not sure enough to keep it without asking"). An `order` is still always asked, and a correction
below 0.50 is still noted and asked only when said twice in a week.

**The guidance.** v2's `none` answer covered requests for one act, but said nothing of questions, complaints or
fragments. Its `correction` answer was the main leak: a complaint about the last reply ("that's not what I asked for")
or a fragment read as a correction at up to 0.99. `directive.v3` keeps v2's questions, options, state, model and
rollback rule, and rewrites the words:

- `none` names a question (it asks what, why, how, whether or if; it asks for information, an explanation or a check)
  even when it voices a worry or a complaint, a complaint about the last reply that does not say how to work from now
  on, a request for one act (look this person up, check them out, untrust that, restart it), a fragment that only makes
  sense against the last reply, and thinking aloud;
- `order`, `preference` and `fact` must state what holds from now on;
- `correction` needs "do it differently from now on", not only "that was wrong";
- the instructions open with the base rate: most messages hold nothing to keep.

## The notice

The kept card's head names what was kept: "Kept your words as a standing preference" (or fact). The trigger line says
"Theseus read your message as a preference to keep from now on", replacing the generic "an order, a preference or a
fact" (`capture::kept_card`, which now takes the record's kind).

## The release: v3 is not born rolled back

A pack's mode rows are kept per version (`pack:<id>` scope, folded by the version's name), so v2's `rolled_back` row
does not touch v3. Its rollback **events** are a different matter. They are kept per pack id and local day
(`pack.event:directive:<day>`), and a version counts the events after its own latest row. With no row of its own, v3
would count v2's five "wrong capture" labels of the same day, and the next directive event would roll it back.

Two changes close that:

- `directive.v3` is adopted (`ladder::adopt::ADOPTED`, `WHY_DIRECTIVE_V3`), as `security.v5` and `route.v14` are. Its
  adoption row is written at the first ladder read after the install, and its count starts there.
- `Ladder::land` (before it keeps the arriving event) and the nightly `recheck` write any pending adoption first. The
  warm read defers the adoption to a quiet moment between turns, and a label landing in that window would otherwise
  count from position 0. The arriving event counts after the new row. Nothing is adopted from the empty stand-in a
  failed store read hands over (`Loaded::read`): that would write live rows over the owner's rollbacks
  (`tests_reread::a_failed_first_read_adopts_nothing_over_a_rollback`).

`tests_ladder::a_new_directive_version_is_not_born_rolled_back_by_the_days_labels` replays that day: v2 wired live and
rolled back by five labels, then the new build's warm read, a label before the adoption, v3 still live, v2 still rolled
back, and three labels after v3's row rolling it back. The owner has nothing to do to re-enable capture: installing
the build makes v3 live. `theseus packs` then shows `directive.v3: live (owner: decision of 2026-12-11 ...)` and v2 no
longer.

## The measurement

`fixtures/eval/directive.v3.json`, 49 cases:

- directive.v1's 21 sentences, unchanged;
- 16 dev cases written in the shape of the six revoked messages plus more of the kinds the guidance names, and five true
  positives;
- 12 holdout cases (`h_`), written and frozen (sha256) before any candidate was measured.

Invented names, no real hosts or paths. jev-1.13.0, two runs each. Each answer is scored the way the core acts on it:

- the old core (before this issue) keeps a preference, fact or correction at 0.50 and up;
- the new core keeps at 0.75 and up and asks between 0.50 and 0.75;
- an order is asked in both.

| Set | v2, old core: `none` cases kept | v3, new core: `none` cases kept (asked) | v3 choice matches |
|---|---|---|---|
| v1's 21 (15 `none`) | 0/15, 0/15 | 0/15 (0), 0/15 (0) | 21/21, 21/21 |
| dev (11 `none`, 5 positive) | 6/11, 6/11 | 0/11 (0), 0/11 (0) | 16/16, 16/16 |
| holdout (8 `none`, 4 positive) | 4/8, 5/8 | 0/8 (0), 0/8 (0) | 12/12, 11/12 |

On v2, three of the six revoked shapes (the question about the cards, the lookup of a person, the fragment) were kept
as a correction or a fact at 0.66 to 0.73. The "untrust" read as an order at 0.76 to 0.79, so it was asked. The
other two read `none`, or came in under 0.50. The complaints and fragments beside them read as corrections at 0.85 to
0.99. On v3, all six read `none` (0.64 to 1.00) in every run.

True positives under v3 and the new core:

- dev: all five kept, or asked for the order;
- v1's six: kept or asked in both runs, except one run where "From now on keep your answers under five lines" came in
  at 0.74 and was asked rather than kept;
- holdout: the order is asked, the preference and the fact are kept, and "stop apologising at the start of every
  answer" read as a correction at 0.62 and 0.65, so it is asked rather than kept.

Asking is the safe side of the bar: one press keeps it. The one holdout miss in run b (a question about why the
assistant did not ask, read as `correction` at 0.27) is below confirm. It is only noted, and asked if said twice.

No deterministic question detector was added: the pack holds the rule on every case measured.

Spend: $0.012 of judge calls (seven `jev-probe --eval` runs: v2 twice on the whole set, the candidate twice on the dev half and twice on the whole set, one that the loader refused before any call).

*— written by Tabitha/Claude*
