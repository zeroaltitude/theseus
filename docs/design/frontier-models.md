# The frontier models in the selection rules (issue 149)

The owner, 2026-12-21 20:30: Theseus has Opus 5.6, Sonnet 5.6 and GPT-6.3 Astra, and the selection rules name these
versions. At 20:44, on Astra: "usually not chosen".

## 1. What runs

- `routing::model::SONNET` and `OPUS` are the current two. The `sonnet` and `opus` options run them, the template's
  profiles name them, the dream writes with `SONNET`, and every test that means "the current Sonnet" reads the name. The
  next model is one line there, one in the template, a catalog row and a route pack's words.
- A test of what an older model does and the current one does not runs on that model by name
  (`test_support::on_sonnet_5_5`: thinking that can be turned off).
- `astra` runs GPT-6.3 Astra (`catalog::gpt`), the one OpenAI model the rules name. Its words (route.v24) admit two
  cases: a second lab's view asked for, and a problem Fable, or Opus and then Fable, has already failed.
- Sonnet 5.5 and Opus 5.5 keep their catalog rows, for pins and old records.

A profile that still runs 5.5 under the name `sonnet` or `opus` is told so at each start and by `theseusd check`
(`config/option_profiles.rs`), since a pick of that option then finds no profile and stays where it was.

## 2. What changed with the 5.6 models, and what Theseus sends

Both always think. `disabled`, `enabled` and `between_tools` are a 400, so `Catalog::thinking_off` gives nothing for
them and a one-tool call is left to `auto` with a strict, closed tool (`provider/one_tool.rs`). Each was tried live on
2026-12-21 with invented text:

| what Theseus sends | Sonnet 5.6 and Opus 5.6 |
|---|---|
| a request whose earlier turn was edited under a thinking block | 400, answered by `drop_block` (`provider/binding.rs`), then 200 |
| a later turn with earlier thinking stripped and an old result cleared, as the view lays it | 200 |
| a turn's level in an effort-only message, low then max | 200, and the whole 8,069-token prefix read back from the cache |
| `display: "updates"` | 200 |
| a tool whose schema carries `$schema`, `title`, `nullable`, `x-*`, `format`, `multipleOf` | 200, the tool called |

**The daemon's own short calls fit their caps**, thinking included (five to eight calls each, tokens out):

| call | cap | Sonnet 5.6 | Opus 5.6 |
|---|---|---|---|
| the card's observations | 1,200 | 444 to 785 | 341 to 498 |
| people in a session | 1,500 | 115 to 119 | 119 |
| a category's names | 300 | 105 to 124 | 122 to 133 |
| a class word | 100 | 47 | 47 |
| the morning note | 1,024 | 41 to 64 | 37 to 38 |
| a `did` line | 200 | 55 to 124 | 58 to 67 |
| a fold's account | 1,200 | 503 to 621 | 434 to 465 |
| the dream's guidance, at `high` | 2,048 | 293 to 685 | 267 to 599 |

Both count tokens exactly as the 5.5 models do (three files on the free counting endpoint), and both cache a prefix from
512 tokens on, as those do (509 was not written, 513 was).

So no cap moved. The dream used to wait for any model that thinks unasked; its own model no longer does
(`consolidate/guidance.rs`), and any other such pin still waits.

**The default effort is medium**, where Sonnet 5.5's was high. A turn with no level of its own, after one at another
level, goes back to the model's own default (`compiler::effort::default_of`, from the catalog), not to `high`.

**A conversation in progress** keeps its history across the switch. Its next turn on a profile moved to 5.6 writes the
prompt cache once, on the new model. On Opus a change of level no longer throws the cache away, since Opus 5.6 takes
the level in a message: a warm Opus session is now held where it was once cheaper to move.

## 3. The route cases on route.v24

Five runs of each pack, interleaved (`theseus judge replay --cases` on a scratch daemon, $0.16 in all):

| | route.v23 | route.v24 |
|---|---|---|
| route cases right, of 79 | 59 to 60 | 57 to 59 |
| musts right, of 13 | 11 | 11 |
| mark cases right, of 15 | 9 | 8 to 10 |

Two cases' usual answer changed, both under the 0.40 bar, where the turn stays on the model it is on. W44 (a task waiting
on a bench run) was Sonnet at about 0.52 and is `parent` at 0.38; it is on Sonnet already, so the same model runs. L6 (a
one-line follow-up) is a coin's toss between Sonnet and Haiku at 0.24 on both packs. `astra` was never picked.
