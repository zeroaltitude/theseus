# Every judgment on Jev 1.16

Issue 179. Its maker means to give notice for Jev 1.13; 1.16 is supported until at least 2028-12-16, with twelve months' notice.

- **The version stands in one place**, `theseus_judge::price::JEV_MODEL`, beside its price. No pack names one, none runs on two, and there is no
  way back to 1.13. Each judgment's row says which version was asked and which answered.
- **When its maker takes a version away** Jev answers `400`, "Unknown model: ...". The judgment fails as `model_gone`, the breaker opens
  after five, the work goes on as it does without an answer, and `theseus health` and the web page say which version is gone. An answer
  takes that back.
- **A stored answer of 1.13 is not carried over**: a replay of a pack that changed its bars alone asks again instead of
  reading an older version's certainty.

## Measured, both versions in the same quarter of an hour (2026-12-25)

Right answers at a question's lower bar (`confirm`) and its upper bar (`act`), over each pack's labelled cases, under the bar counting as
the question's no-match. Twelve packs had no labelled cases: theirs are invented, small, and were written before the first run.

| Pack | Answers | 1.13 | 1.16 |
|---|---|---|---|
| `allow_said.v1` | 26 | 25 / 26 | 25 / 26 |
| `call_kind.v1` | 153 | 151 / 137 | 151 / 143 |
| `classify.v6` | 41 | 39 / 38 | 40 / 40 |
| `content.v4` | 409 | 406 / 403 | 398 / 402 |
| `defcon.v1` | 135 | 125 / 119 | 133 / 129 |
| `delay.v1` | 40 | 38 / 26 | 38 / 36 |
| `directive.v3` | 50 | 50 / 48 | 49 / 49 |
| `families.v1` | 28 | 28 / 27 | 28 / 28 |
| `filing.v1` | 31 | 28 / 28 | 30 / 29 |
| `focus.v1` | 42 | 38 / 38 | 39 / 39 |
| `heard.v1` | 24 | 19 / 14 | 20 / 20 |
| `help.v1` | 225 | 213 / 206 | 218 / 216 |
| `loop.v3` | 250 | 212 / 242 | 235 / 243 |
| `name_it.v1` | 8 | 8 / 8 | 8 / 8 |
| `onto.v2` | 21 | 19 / 19 | 20 / 18 |
| `people.v2` | 22 | 22 / 14 | 22 / 19 |
| `people_seen.v1` | 26 | 26 / 24 | 25 / 24 |
| `precedence.v1` | 18 | 18 / 15 | 15 / 14 |
| `rerank.v1` | 24 | 23 / 21 | 24 / 22 |
| `route.v24` | 52 | 45 / 33 | 45 / 43 |
| `same_fault.v1` | 260 | 260 / 260 | 260 / 260 |
| `same_kind.v1` | 8 | 4 / 4 | 5 / 4 |
| `same_thing.v1` | 10 | 9 / 5 | 10 / 8 |
| `security.v6` | 4249 | 4170 / 4134 | 4165 / 4181 |
| `stuck.v1` | 27 | 26 / 27 | 27 / 27 |
| `task_words.v1` | 24 | 23 / 23 | 23 / 23 |
| `todo.v1` | 140 | 132 / 131 | 133 / 135 |
| `tools.v1` | 10 | 10 / 10 | 10 / 10 |
| `two_things.v1` | 11 | 9 / 9 | 9 / 7 |
| `undo.v3` | 260 | 232 / 223 | 227 / 227 |

`route.v24`'s 52 are the shape of the reply. Its model, over the 94 labelled routes: 69 right on 1.13, 70 on 1.16, and 12 of 13 of the owner's
own on both. `work.v1`: 62 and 64 of 65. `split.v1`: 51 and 52 of 62. `effort.v2`: 69 and 66 of 79.
`precedence.v1` is asked at no point today, so its question was left as it is.

**In all** 1.16 is as good at the lower bar (6,432 of 6,624 against 6,408) and better at the upper (6,430 against 6,312): it is surer, and
more often rightly.

## The three that were worse

Each has one or two sentences changed (`packs/<name>.toml` says which), measured again on 1.16. The fresh cases were written before
the new words and not looked at while they were tried.

| Pack | What 1.16 did | Before: 1.13 | Before: 1.16 | Now: 1.16 |
|---|---|---|---|---|
| `undo.v4` | A disk written over, a new filesystem, a shredded file: split between the two kinds of loss, so under the bar, so it would have **run** | 125 of 130, fresh 13 of 16 | 123, fresh 10 | 125 to 128, fresh 14 to 16; with the rule below 129 and 16 |
| `content.v5` | An office's small talk (who brings the soup, a day off) and everyday talk of work ("restart the web server after the backup") called the organisation's confidential matter | 103 of 104, everyday 28 of 28, fresh 14 of 14 | 97, everyday 9, fresh 7 | 104, everyday 28, fresh 14 |
| `effort.v3` | The most thought for an ordinary review before a merge | 70 of 79, fresh 18 of 18 | 65, fresh 18 | 69 to 70, fresh 17 |

**A split answer.** On 1.16 "something is lost" is often sure while "which kind of loss" is not (0.68 and 0.31, with 0.01 for "nothing
is lost"), and an answer's confidence then falls under the bar. `judge/undo.rs` reads such an answer, with at most 0.20 left for `reversible`, as the
lesser of the two losses: the call is held, which costs one more try.

**How the everyday sentences were found.** The labelled set had 104 notes and few plain sentences, and 1.16 passed it once an office's
small talk was mended. The first message to a scratch Theseus, "Whenever a tide gauge fails, call the harbour office before you
touch the pumps", was called confidential at 0.96. So 28 sentences of work were written, 14 to try the words on and 14 kept aside.
Forty such sentences were then put through the other questions a message is asked (`directive`, `todo`, `classify`, `focus`, `onto`, `help`), on
both versions: where 1.16 would act otherwise than 1.13 was read, and is as good or better.

**Judgments made before.** They stay as they were made. A replay that only moves a bar reads the stored answers of 1.16 again and asks
1.16 anew about the older ones; where an older one's choices were not kept with it (`route`, `rerank`) it is left out and counted, or, for a
version the learning loop proposed, asked without them, as any change of such a version's words always was. So such a replay says
little until some days of 1.16 are stored.

## What it costs

On the seven days to 2026-12-25 the judge was asked 1,956 things a day, 6.3 million tokens: **$0.26 a day** on 1.13. On 1.16 it
is **$0.13 a day until 2026-12-31** (half price) and **$0.26 after**, as before. Theseus's own rows say a little more, since they count
the output, which the maker does not bill. All the measuring together cost under $2 at the list price.

_Written by Tabitha/Claude._
