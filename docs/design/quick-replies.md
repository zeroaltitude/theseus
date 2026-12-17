# Quick replies that fit, and plan-aware limits (issue 131, part 2)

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

- the judgment acts (not shadow) and was answered;
- each answer is at its question's `confirm` bar (0.60) or over it;
- the verdict is this turn's own (not a late one carried from an earlier message);
- the turn is neither pinned nor steered. A pinned turn is not asked them at all
  (`judge::inbound::unasked_when_pinned`), as it is asked no `model`;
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

The invented cases are `packs/route.v21.shape.cases.toml`: twelve messages labelled from the options' words before any
run. theseus-judge's `tests_route_shape` holds every label to an option of the pack's own questions, and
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

**The room** is the least of the model's window and three limits, less the output the profile reserves and the
headroom the compiler keeps beside the reply for the turn's own calls (`view_step::CALL_HEADROOM`, 4,096), so a
pick routing lets through is one whose view can be assembled:

- `[context] working_window_tokens`, for every profile, as before;
- **`[profiles.<name>] working_window_tokens`**, new: one profile's own working window;
- **the plan's tokens a minute** (section 3). Cerebras counts a call's input and its whole `max_completion_tokens`
  against its tokens a minute before the call. So that figure bounds one request as a window does.

`TurnRunner::working_limit` is that least. The compiler's own window (`working_window`) takes the same limit, so the
view, the fill and the overage check agree with routing.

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

## 5. What is open

- **Jev's answers to the two questions are unmeasured.** Their comparison is issue 11's, with the cases file as its
  start.
- **The rolling minute is not tracked.** The fit holds one request under the tokens a minute. It does not track what
  earlier calls in the same minute spent: a second quick reply inside the minute can still meet a 429, which section 4
  answers.
- **The free trial's daily cap** (a million tokens) is kept as a figure and not enforced.

*— written by Tabitha/Claude*
