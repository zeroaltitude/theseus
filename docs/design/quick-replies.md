# Quick replies that fit, and plan-aware limits (issue 131, parts 2 to 4)

**Since build 325 (2026-12-31) a small model answers small talk alone.** In a conversation the least that answers is the mode
model at medium effort (`routing::model::floor`): a late, missing or unsure answer of Jev runs there for that turn, and never
on the model before it. A pick of `gpt_oss` or Haiku is a detour only for a message that `classify` calls `social`; the
questions of fact among the cases below go to the floor. `ONE_TURN` and the warm-cache guard, which weighed moves that the
floor no longer makes, are gone; what follows says so where it names them as they were.

The owner, 2026-12-16 16:20: "The quick reply could be supplemented with jev classifications of 'requires tools',
'involves significant history' or more as you need. I like the cerebras model sheet we maintain have an on demand
versus subscription context window ... then the user / you will have to set the mode of the api key (on demand, sub 1,
sub 2, etc) to set the parameters from cerebras."

Build 254 gave Jev `gpt_oss` (gpt-oss-120b on Cerebras) for quick replies, and a context fit that weighed every pick
against the request as compiled for the session's current model. The fit refused the quick model on any long
conversation before the compiler could shrink the request to that model's window. This step fixes that gap, and the
four things the owner's design adds around it.

## 1. The reply's shape: two questions beside the model (route.v21)

route.v21 is route.v20 with two questions added, asked in the same call as `model`:

- **`tools`**: `needs_tools` (the no-match) or `no_tools`, a reply of words alone.
- **`history`**: `none`, `recent` (the last exchange or two) or `much` (the no-match).

Neither decides the pack. `judge::quick` reads them from the route judgment, and only where they can act:

- the judgment acts and was answered;
- each answer is at its question's `confirm` bar (0.60) or over it;
- the verdict is this turn's own (not a late one carried from an earlier message);
- the turn is neither pinned nor steered. Such a turn is not asked them at all, as it
  is asked no `model`;
- the turn is not a task's brief: a task's first turn is work, compiled whole. A job's model pick
  (`judge::job`) is not asked them, and a task's checkpoint reads its verdict alone.

Anything else is no shape, and the turn is compiled as it always was.

**A quick reply** is `no_tools` with `none` or `recent`. `turn::route_step::quick` compiles it for the model that
answers it:

- **No tool is offered**: the request carries no tool definitions.
- **A small history**: the view is assembled again with slot G (the window and the ladder) held to 4,000 tokens for
  `recent` and to none for `none` (`QUICK_HERE_TOKENS`, `quick_room`). The floor stays, as for any view: the frame, the
  harness's block, the message and the words of the newest three exchanges (`view::budget`, rule 8).
- **Only where it saves.** It applies on a switch to another model, whose cache is cold for this conversation anyway,
  or on the session's own model when that model's cache is cold. A turn that stays on a warm cache keeps its request
  whole: dropping the tools would change the cached prefix and write it again.

`theseus why` says "a quick reply: no tools, no history" (or "a small history") in the route row's detail.

The invented cases are `packs/route.v22.shape.cases.toml` (route.v21's file, which route.v22 declares): twelve
messages labelled from the options' words before any run, and six more that label the model too (section 6). theseus-judge's `tests_route_shape` holds every label to an option of the pack's own questions, and
`judge::quick`'s tests hold that the labels give the case's `quick`. The replay's grader (`route_cases`) grades
deciding questions only, so no measured comparison of Jev's answers was made. That is issue 11's.

## 2. The fit weighs the request as it would be compiled for the pick

The fit (`routing::model::fits_within`, through `TurnRunner::route_profiles_for`) now weighs a pick against the least
the request can come to when compiled for it (`TurnRunner::least_request`). That is the first compile's upper bound
less three quarters of what its view may cut. The view may cut every shown piece but the frame, the harness's block,
the message and the floor, as the view counts them. The three quarters are a safe-side credit, because the view's
count and the request's estimate are not the same measure. For a quick reply, the tool definitions go too, and the
history is at most the quick room. A pick whose model cannot take even that falls back (`TOO_BIG`), as before.

The compile for the pick is the one that shrinks: the view makes its own room under the pick's window
(`view_step::room`). So a request that fits by this measure is one the compiler sends.

**The room** is the least of the model's window and two limits, less the output the profile reserves and the
headroom the compiler keeps beside the reply for the turn's own calls (`view_step::CALL_HEADROOM`, 4,096), so a
pick routing lets through is one whose view can be assembled:

- `[context] working_window_tokens`, for every profile, as before;
- **`[profiles.<name>] working_window_tokens`**, new: one profile's own working window.

`TurnRunner::working_limit` is that least. The compiler's own window (`working_window`) takes the same limit, so the
view, the fill and the overage check agree with routing.

Part 2 counted **the plan's tokens a minute** in that least, as a window. Part 3 takes it out: a plan's tokens a
minute is a bucket that refills, weighed on its own and softly (section 6).

## 3. Plans: a model's limits by the way its key is bought

`catalog::plans` keeps, per provider and model, each published way of buying it, smallest first. A plan has its
window, output cap, requests and tokens a minute (and a day), and its price. The shape is general; today only
Cerebras's gpt-oss-120b has more than one plan. These are Cerebras's figures, read 2026-12-16:

| plan | window / max out | req/min | tokens/min uncached / total | per day | price in / out per MTok |
|---|---|---|---|---|---|
| `free` (the free trial) | 65,536 / 32,768 | 5 | 30,000 / 90,000 | 1M tokens | none published (credits) |
| `paygo` (pay as you go) | 131,072 / 40,960 | 1,000 | 500,000 / 1,500,000 | none | $0.35 / $0.75 |

- **The setting**: `[providers.<name>] plan = "free" | "paygo" | "<own>"`. Unset, the smallest published plan holds
  ("by default" in health). A key is never assumed to be on a bigger plan than the provider's least.
- **Plans of the operator's own**: `[providers.<name>.plans.<plan>."<model>"]`, any of the figures, for a plan the
  provider does not publish, or over a published one. Cerebras's subscriptions publish no figures ("multiple tiers",
  per model, lower limits than pay as you go), so a subscriber copies them from the console. No figure is invented in
  code.
- **Laid over the row** (`Catalog::configured`): the plan's window, output cap and prices replace the row's where the
  plan names them, unless the model's own `[catalog."<id>"]` table names that figure (the operator's word on the
  model wins). A cache price the row sets at its input price follows the plan's input price, unless the model's own
  table names it. A free trial names no
  price, so the row's list price stays, and the reservation is never smaller than a paid call's. A plan applies only
  where the config declares the model's provider. A plan the config named, or figures it gave, mark the catalog's
  version `+plan:<n>`.
- **Checked** (`plans::validate`, in `Config::validate`): a `plan` must name one the provider publishes for a model it
  serves, or one the config gives. A config plan's models must be the provider's. Its output cap must be under its
  window. A price is finite and zero or more; a window, a cap or a limit is above zero. Unknown keys are refused.
- **Health** lists each declared provider's plan by model ("plan: cerebras gpt-oss-120b free (by default):
  65,536-token window, 30,000 tokens and 5 requests a minute"). `theseus why` adds the plan to the route row's
  detail, and to a `TOO_BIG` fallback's words.
- **The provider's own figure.** Each answered call's rate-limit headers, and a 429's, give the key's tokens a minute (Cerebras:
  `x-ratelimit-limit-tokens-minute`). Where that is neither of the plan's two figures, health warns that the plan
  setting is likely wrong (`plans::Heard`, in memory). Cerebras's headers name no plan, so the figure is the only
  evidence.
- **The trap**: payment added to one Cerebras organization does not apply to a key of another. Such a key is refused
  `402` whatever plan is set. The template says so.

Cerebras's published pages do not bear out "a different window per level" past the two published plans. The free
trial's window is half of pay as you go's. The subscriptions' windows are not published, so the shape takes them as
config.

## 4. A 429 on a quick reply falls back to the session's model

A quick reply routed to another model that answers `429` is made again, in the same turn, on the session's own model
(`TurnRunner::quick_rate_limited`): the model the turn was on before the move. Its request is compiled as any turn's,
with the whole view and the tools. The session's routed record and last target are put back as they stood before the
move (`QuickFrom`), so the move leaves no trace on where the next turn starts. Once a turn: a second 429 goes on as
any failure does. The provider's
error row records the 429, and the loop's trace span records the cut (`quick_rate_limited`). Any other failure, and a
turn that was not a quick reply moved to another model, goes on as before: the transient retry is unchanged.

## 6. Part 3: the trivial turns go to gpt_oss, at once (route.v22, 2026-12-16 22:27)

The owner, 2026-12-16 22:27: trivial messages such as "hi" were going to Haiku, and he wants Cerebras to take them. Jev
answered such a turn (route.v21, 22:26) `history = none` 0.68 and `tools = no_tools` 0.84, so the shape was right, and
`model` haiku 0.69, gpt_oss 0.17. Two causes, one in the pack's words and one in the daemon's path.

**The pack (route.v22).** route.v21's Haiku and gpt_oss options both named "a greeting, a thank-you, a remark that asks
for nothing, a short factual answer". gpt_oss's added that a long or warm conversation costs more there than on Haiku
or than staying, and `parent` kept light work in place on `cheaper_to_stay`. route.v22 gives those turns to gpt_oss
alone: a greeting, a thank-you, an acknowledgement or a remark that asks for nothing, a one-line factual answer,
explanation or definition, where the reply needs no tool and little or none of the history. Haiku keeps what needs a
tool (a command to run and report, a reminder or a setting changed as stated), a small edit whose cause is known,
mechanical edits, and condensing or reformatting material. The `model` instructions name the one exception to the
`cheaper_to_stay` rule, so the two options never claim the same turn. Every other word of route.v21 is kept, and
route.v21 is retired byte for byte. It acts on landing, unmeasured (issue 11's).

**The daemon: the path a pick of gpt_oss took** (the owner's config: `plan = "free"`, profile `gpt_oss` at 2,048 of
output; a long Discord DM on Sonnet or Haiku). Each step below kept, or could keep, a greeting off gpt_oss after Jev
picked it:

| step | before | now |
|---|---|---|
| the confirm bar (0.40) | gpt_oss at 0.17 was under it, so `parent` ran | the pack's words (above); nothing in code |
| the cache hold | the session's context past `cold_switch_tokens` (30,000), so the move waited one agreeing turn, which a greeting never gets | a quick reply's pick is a **one-turn detour**: no hold (`routing::model::detour`) |
| the warm-cache guard and `CHEAP_TIER` | gpt_oss is cheap-tier; on a warm cache the guard priced the whole prefix written cold there and stayed | a detour writes only its small request there and leaves the session's cache warm, so the guard does not weigh it |
| `unsure_up` | only for an answer that names no model | unchanged: a sure pick of gpt_oss is no unsure answer |
| the fit | the plan's 30,000 tokens a minute was a window (upper bound and 4,096 of headroom), at Claude's token rates | the window hard, the minute soft (below), each pick at its own model's rates |
| the session after | a switch moved the session: its next message started on gpt_oss | a detour moves this turn alone: the session's routing record, last target and any hold stay |
| a 429 | answered on the session's model (`quick_rate_limited`) | unchanged |

`theseus why` says "a quick reply: no tools, no history, a one-turn detour: the session stays on <profile>".

**A quick reply's weight** is its own small request: its compile drops its tools and all its history but the quick
room whatever the pick's window, so the whole of that is credited, and its upper bound is what is left with the
compiler's margin (`least_request`). A greeting on a conversation of 150,000 tokens weighs its own few thousand. The fit
is a forecast of the pick's compile, and that compile is the judge: should it come to more than the quick model's
window or minute after all, the detour goes back to the session's own model at once, as on a 429 (`quick_refused`),
and the greeting is answered there, never failed. After a
detour the newest reply is on gpt-oss-120b; the session's own model's cache still lives, so the warm and cold reads
(`warm_now`, `cold`) read the session's own model first.

**The two limits, weighed apart** (the owner, 2026-12-16 22:30: "this minute is a totally fresh minute, right? it's
been hours"):

- **The window is hard**: the request's upper bound, the profile's output and the compiler's 4,096 of headroom, as
  before. A request past it falls back in routing (`TOO_BIG`) and fails in the compiler with the window's words.
- **The plan's tokens a minute is soft**: a bucket that refills. The plain estimate and the output the call reserves
  (Cerebras counts `max_completion_tokens` against it before the call), with no upper bound and no headroom
  (`routing::model::fits_minute`). A request that fits a fresh minute is sent; one that no fresh minute could hold falls
  back in routing (`PER_MINUTE`) and, where a turn runs there anyway (a pin), fails before any call with class
  `plan_per_minute` (`TurnRunner::over_the_minute`). The plan's limit does not lower the compiler's window, so its
  words never call it one.
- **A 429** when the minute's tokens are spent: a quick reply's detour is answered on the session's own model at once;
  any other turn retries as any rate limit does (two retries in the loop, then the driver's backoff, with one notice).
  The notice says the plan's tokens a minute were spent and a fresh minute refills them. On the free plan a long task
  on gpt-oss-120b meets this between its calls: it waits and goes on, or ends with that notice, never silently.
- **The words** name the limit that bound a request, everywhere a fit is worded: `theseus why` (a fallback's words, and
  the plan's two limits beside the route's detail), a task's brief (the same words) and a checkpoint (its row now
  carries them where it had none), the turn's failure, and health (the plan line says "the window holds one request; the tokens a minute refill each minute").

**gpt-oss-120b's own token rates** (`catalog::cerebras::RATES`), measured with three calls on the free trial's credits:
twelve of Theseus's own tool definitions came to 2,570 tokens (5.06 bytes a token, where Claude's figure counted 5,418,
2.1 times too many), and 6,000 bytes of the repository's Markdown to 1,565 (3.83 bytes a token, Claude's 1.16 times
too many). The row takes 3.7 for `json` (GPT's tool-result figure: a tool's output is denser than its schema) and 3.8
for text, both on the safe side. The fit weighs each pick as its own first compile would estimate the request (`Weight::at`): at the figures it was
counted at, the counts stand (a provider's own count included); at another tokenizer's, from the request's bytes at
the pick's figures with the compiler's margin, never a count made for another model and scaled. A checkpoint weighs
a task's latest request the same way. The compiler's margin is unchanged. A tool task
on the free plan that does not fit a minute is not cut to fit: it falls back, or fails saying why.

**The cases** (Q1 to Q6 in the shape file): "hi", "thanks!", "ok" and "what time zone is Phoenix in?" are gpt_oss's;
"List the files in my home directory." and a long mechanical rewrite are Haiku's. `turn::route_step::quick::tests_detour`
runs each through the turn path with the owner's Cerebras settings and holds that the call lands on the labelled
model; and the owner's case, "hi" on a long DM warm on Sonnet, lands on gpt-oss-120b while the session stays on Sonnet.
route.v10's labelled cases are the owner's: six of them labelled `haiku` are such turns (L2, L4, L5, L10, W3, W4), and
a replay may count a `gpt_oss` answer on them as a miss until he labels them again.

## 7. Part 4: a sure pick of gpt_oss never waits, and every turn says why (build 259, 2026-12-17)

The owner's log of 2026-12-17, 22:00 to 22:02 (the times are his, the counts and answers Jev's; no message text):

- 22:00:00, `reason = pinned`: his cockpit's "this turn only" ran one turn on gpt_oss. Right.
- 22:00:26 and 22:00:47: started on Sonnet, `reason = verdict`, moved to gpt_oss by Jev (model gpt_oss 1.00 and 0.94,
  history none): one-turn detours, right by route.v22. But nothing on the turn said why it ran there, and it looked
  as though the pin had stuck.
- 22:01:46, a Discord message on a long DM: `model` gpt_oss 0.96, `tools` no_tools 0.90, `history` recent 0.40.
  `reason = cache_hold`, "waits one agreeing turn for gpt_oss": it ran on Sonnet.

**Why it held.** The `history` question's bar is 0.60, so its 0.40 answer did not count, and the turn's shape was not
quick (`judge::quick`: no tool *and* no more history than the last exchange or two, each at its bar). Part 3's detour
applied only to a quick shape, so the turn took the usual path: past `cold_switch_tokens` a switch waits one agreeing
turn (the cache hold), and on a warm cache the warm-cache guard prices the whole prefix written cold on gpt_oss.

**The rule.** A sure pick of an option in `routing::model::ONE_TURN` is a one-turn detour **whatever the turn's
shape**. The list holds `gpt_oss` alone, to start. The hold exists so that one turn's opinion does not write the
session's whole context cold on another model and leave the session's own cache to die. A detour leaves the session
where it was, so its cache is not lost; what the detour writes on the pick is its own request, and on gpt-oss-120b
($0.35 a million tokens in) the whole request of a 65,000-token conversation is about two cents. Where that costs less
than the cache a switch would lose, there is nothing to wait for. Haiku and DeepSeek Flash keep the hold and the guard,
and a pick of them still moves the session.

A detour whose shape is quick is compiled small, as part 3 built it. One whose shape is not (as at 22:01:46) is
compiled whole for the pick, its tools and history offered, and the fit weighs it so: on the paygo plan
(131,072-token window, 500,000 tokens a minute) a 65,000-token DM fits; on the free plan (65,536, 30,000) it does not,
and the turn falls back to the session's model, saying which limit bound it.

**The trace, the owner's settings** (`plan = "paygo"`, the `gpt_oss` profile at 2,048 of output, a 65,000-token DM on
Sonnet, Jev's 22:01:46 answers):

| step | before (build 256) | now |
|---|---|---|
| the confirm bar (0.40) | gpt_oss at 0.96 passes | unchanged |
| the shape (`judge::quick`) | `history` under its 0.60 bar: not quick, so no detour | a sure gpt_oss pick is a detour without it |
| the cache hold | 65,000 tokens past `cold_switch_tokens` (30,000): `cache_hold`, a hold set for gpt_oss | not reached |
| `unsure_up`, `fresh` (a cold cache) | do not apply (a sure pick; a warm cache) | not reached |
| the fit | (the whole request at gpt-oss-120b's rates fits paygo's window and minute) | unchanged; on the free plan it falls back, worded by the limit |
| the switch, `route_to` | would have moved the session | the session's routing record and last target stay |
| the turn's end (`settle.rs`) | `last_target` the detour's, for a detour not compiled quick: `quick_moved` kept where it came from only for a quick reply | kept for every detour (`detoured_from`) |
| a 429, a refused compile | answered on the session's model only for a quick reply | for every detour (`quick_back`) |
| the next turn | | starts on Sonnet, its cache read warm (`warm_on`) |

`routing.rs`, which the keel holds, needed no change: the rule lives in `routing/model.rs` and `turn/route_step.rs`.

**Why, in words.** Each turn now carries one short phrase that says why it ran on its model
(`turn::route_step::why`), made once from what routing decided: the `route.decided` row's reason, the switch, the
detour, the hold, Jev's pick and a checkpoint's trigger. It names profiles and Jev's options, never the message, so a
shared place may show it.

| what happened | the phrase |
|---|---|
| a pin, "this turn only", `-P` | pinned by you |
| a quick reply's detour | Jev: quick reply |
| the floor, for this turn alone | Jev was late: this turn on sonnet |
| Jev moved the session | Jev: moved to opus |
| Jev named the model it is on | Jev: stays on sonnet |
| Jev answered `parent` | your session's model |
| the cache hold set a hold | held one turn to keep the cache |
| a cold cache routed it fresh | cache cold: routed fresh to sonnet |
| an unsure answer leaned up | Jev unsure: on sonnet |
| an unsure answer stayed | Jev unsure: your session's model |
| the pick could not run it | gpt_oss could not run it: your session's model |
| Jev late, unreachable, silent | Jev was late / Jev unreachable / no word from Jev: your session's model |
| the owner's correction | placed by your correction |
| a task's brief | Jev: sonnet for this task |
| a checkpoint moved it | moved to opus after a stall (after failed tool calls, at a new step, for the report) |
| a detour a 429 sent back | gpt_oss was busy (rate limit): your session's model |
| a detour whose own compile was too big | too big for gpt_oss: your session's model |

Where it shows, beside the model: the `route.decided` row's `why` (and `detour: true` on a detour's row); the turn's
result, `TurnRoute.why`; Discord's footer (a pin's phrase stands where the bare `pinned` stood, every other phrase
beside the route's bit); `theseus ask`'s status line and `ask --trace`'s route mark; `theseus why` ("in short: ...",
beside the routing line); the cockpit's turn header and its ledger line. A detour's narration says "this turn runs on
gpt_oss; the session stays on sonnet". A row or result from before build 259 carries no phrase and reads as it did.

A detour sent back to the session's model (a 429, or its own compile over the pick's window or minute) says where the
turn ended, not the detour it left: `quick_back` rewords the result's phrase, and the turn's `turn.ended` row carries
it as `why` (only for such a turn), which stands over the `route.decided` row's in the cockpit's turn header and in
`theseus why` (CLI and Discord). The `route.decided` row keeps what routing decided. The TUI's `/why` reads the
routing row alone.

Tests: `turn::route_step::why` (every phrase), `turn::route_step::quick::tests_one_turn` (the owner's case end to end on
the turn path, a Haiku pick that still holds and says so, a 429 on a whole detour, a pin's and a quick detour's
phrases, the whole request of a 65,000-token DM weighed on paygo and on the free trial), `routing::model::tests_detour`
(`ONE_TURN`), and each surface's own (Discord's footer, the CLI's status line
and trace, `why`, the cockpit's `route.test.ts`).

## 8. What is open

- **Jev's answers to the two questions are unmeasured.** Their comparison is issue 11's, with the cases file as its
  start.
- **The rolling minute is not tracked.** The fit holds one request under a fresh minute's tokens. It does not track
  what earlier calls in the same minute spent: a second call inside the minute can still meet a 429, which section 6
  says how each kind of turn answers.
- **The free trial's daily cap** (a million tokens) is kept as a figure and not enforced.

*— written by Tabitha/Claude*
