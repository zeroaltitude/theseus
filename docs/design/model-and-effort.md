# Which model, and how much effort (build 322)

Jev picks the model and the effort of a turn. The owner settled on 2026-12-31 what the picks should be, after a test in which
fourteen ways to staff one hard feature were built and graded side by side.

| Work | Model | Effort |
|---|---|---|
| most code | Sonnet | medium |
| hard code | Sonnet | high |
| most design | Opus | medium |
| hard design | Opus | high |
| a long, creative design that goes through several reviews | Opus | max |

`route.v25` picks the model and `effort.v4` the effort. Both are asked at the same point of a turn, and neither sees the
other's answer.

## What makes work hard

Never its length, the number of its conditions, a strict tone, or that it touches permissions. No word is matched.

- **Code** is hard when the cause of a fault is unknown, when one attempt at it has failed, or when many parts must change
  and the order to change them in is itself the problem.
- **Design** is hard when it says how a whole system or one of its core mechanisms should work, when no pattern at hand fits,
  or when it must hold at a size or in conditions nobody has met.
- A review, a judgement of whether something is right, a comparison on the merits and an unexplained live incident are
  `high`.
- **`max` is rare**: the long, creative design above, a second or later fix that did not hold, a judgement whose failure
  would harm many people or lose much money, or a person who asks for the most.

An answer under the bar is `medium` (it was `high`).

The steps between levels are still those of the whole scale (low, medium, high, xhigh, max), so `high` and `max` are two
steps apart for the sticky rule and for what a replay calls close. A model that knows no `medium` is sent `high`.

## Where hard code leaves Sonnet

Hard code stays Sonnet's while its cause is to be found by the build, or its difficulty is the order of the change. It goes
to Opus once a fix did not hold, a build was sent back twice, or a first look has not found the cause. A review's first
rejection can go either way: Opus's words name it, Sonnet's name the carrying out of a review's findings, and of five such
held-out orders four went to Sonnet. The effort does not change with that line. Fable is for what Opus tried and did not
solve, or for a person who asks.

## A task Theseus starts himself

A task the owner starts with no model named carries a mark, `task.route.<session>` (`turn/brief_step.rs`): its first turn
asks Jev about its brief, and a stall asks again. `task.create` never wrote that mark, so a task a model started ran on the
model its conversation ran on, and nothing looked at the work. `task::create` writes it now, for helpers and panel roles too,
unless a model is named: by the call (`profile`), by a check, or by `profile.run`.

**The mark must not run without `effort.v4`.** Under `effort.v3` most of these briefs read as `max`.

## The measurement

2026-12-31, Jev 1.16. Each set was run three times in a row, and what runs is the majority of the three. The labels of the 79
cases were written anew for four levels: 29 moved, each with its reason in its `why` (`route.v10.cases.toml`, VERSION 17).

| Set | effort.v3 | effort.v4 | On `max`, v3 / v4 | Unsure, v4 |
|---|---|---|---|---|
| 79 labelled cases | 46 | 76 | 14 / 4 | 2 |
| 48 invented cases (`fixtures/eval/effort.v4.json`) | 18 | 46 | 21 / 8 | 5 |
| 59 briefs the words were tuned on (no labels) | | | 55 / 0 | 15 |
| 118 held-out briefs | 33 | 113 | 69 / 0 | 7 |
| the 19 builds among them | 0 | 17 | 16 / 0 | 4 |

| Set | route.v24 | route.v25 |
|---|---|---|
| 94 labelled cases, the labels of before | 84 | 82 |
| the same, with W22, W25 and M9 labelled anew | 81 | 85 |
| 118 held-out briefs | 98 | 116 |
| the 19 builds among them | 1 | 17 |

- The held-out briefs were labelled before Jev saw them, by the builder, and put to it in one evaluation (three runs), after
  the words were settled. Where two answers were fair, both counted: six of the 19 builds could be `medium` or `high`. 54 of
  the 118 are reviews.
- v3 is graded here by labels it could not all give: it has no `medium`.
- Of the nine invented cases labelled `max` eight land there (the ninth is the dosing table below): a third fix that did not
  hold, a second failed explanation, two long creative designs, a person asking for the most, and three checks whose failure
  would harm many or cost much. On the labelled cases it is three where the person asks for the most, and a second failed
  fix.

**Known misses.** "Check the dosing table once more before it goes to all forty wards" splits between `high` and `max`, so it
is unsure and runs at `medium`; two others like it answer `max` surely. Other words for it were tried and put back: they made
ordinary reviews unsure. A small purchase to compare runs at `high`. A landing with many steps and a round of review findings
over several pull requests ran at `high`, and the latter on Opus.

*— written by Tabitha/Claude*
