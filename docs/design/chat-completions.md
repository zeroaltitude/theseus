# Chat Completions, Cerebras, and a quick-reply option for Jev (issue 131)

The owner, 2026-12-16: include Cerebras, selectable by Jev on quick responses; benchmark it later under issue 11, to learn
how to guide Jev between models. This note says what was built, why each piece is where it is, and what is open.

## 1. A third wire protocol: `kind = "openai_chat"`

Cerebras serves its models on OpenAI's Chat Completions alone: `POST /v1/chat/completions` with a bearer key. It has no
Messages API, no Responses API and no token-count endpoint. So a provider block now takes a third `kind`, beside
`anthropic_messages` (the default) and `openai_responses`.

- **One client for both of OpenAI's protocols.** `provider::openai::OpenAi` holds the key, the connection, the warm-up,
  the timeouts and the error phases. `OpenAi::chat` builds the same client on Chat Completions. Only the body, the path,
  the stream and the rate-limit headers differ, and they are in `provider/openai/chat.rs`, which is pure.
- **The translation lives below the compiler**, as the Responses arm's does. A profile on Chat Completions is given the
  request an Anthropic profile would be, byte for byte, so the cache layout, the digests and `messages[..3]` hold.
- **What crosses.**
  - The system layers become one `system` message, in order.
  - A call becomes an assistant `tool_calls` entry, its arguments a JSON string.
  - A tool result becomes a `tool` message, placed ahead of the user's own words, since it must follow the call at
    once.
  - A picture or a document becomes a line saying it was left out. The models this arm serves read text only, and a
    session that holds one must still replay.
  - Thinking (Claude's or this arm's), redacted thinking and an Anthropic server tool's blocks are left out.
- **The stream.** Chat Completions sends fragments, not finished items. Text, reasoning (`delta.reasoning`) and each
  call's arguments are joined as they arrive (`chat::Stream`), and the blocks are made when the stream ends: thinking,
  then text, then the calls in order.
  - A stream that never says why it ended is truncated, the error the other arms give.
  - An error inside the stream is a stream error with the far end's words.
  - `stream_options.include_usage` asks for the usage chunk. A cached token is inside `prompt_tokens`, so it is taken
    off the input and counted once, as a read. A stream that ends without its usage chunk is not booked at zero: it is
    refused as a stream error (`no_usage`), whose usage is unknown, so the call keeps its reservation until it is
    reconciled.
  - `max_completion_tokens` is always sent, at the profile's cap: Cerebras's rate limit reserves it before the call
    runs.
  - Effort goes in `reasoning_effort`'s three words: Theseus's `xhigh` and `max` are `high`.
- **Errors.** The status classes are the other arms'. Cerebras puts `message` and `type` at the top of an error body,
  not under `error`, and both are now read (`provider::api_error_message`). Its per-window rate-limit headers
  (`x-ratelimit-limit-tokens-minute`, `x-ratelimit-limit-requests-day`, …) are read where OpenAI's own names are absent.

## 2. A session that moves between providers

A conversation can go Claude → gpt-oss → Claude in three messages. Each direction must replay.

- **Out to Chat Completions.** Claude's thinking blocks and their signatures, redacted thinking and server-tool blocks
  never reach the wire. Claude's tool ids (`toolu_…`) go as they are, and each `tool` message answers its call by
  the same id.
- **Back to Claude.** The compiler already keeps a thinking block out of any request whose provider or model is not the
  one that wrote it (`compiler/render.rs`, theseus-kol). This arm stores its reasoning with the signature `chat:`
  alone, which no provider can verify and none is sent.
  - A call's id is stored in the characters Anthropic takes (`[A-Za-z0-9_-]`): any other becomes `_`, and a missing
    one is made from the response's id and the call's index.
  - A name outside those characters is stored as `invalid_name_<it, made safe>`, cut to 64 characters. No Theseus
    tool has such a name.
  - An empty text block is never stored: one poisons the next call to Claude.
- **A tool the model was not given.** Cerebras's page warns that gpt-oss may call one. Theseus already refuses such a
  call: a name no tool has is answered `Unknown tool …` and nothing runs (`toolrun/fit.rs`), and a tool the place does
  not offer is refused by the place (`places.rs`). A name the model invented in other characters is also unknown,
  by the rule above. Nothing new was needed in the gate, and a test holds the stored shape.

## 3. The model: `gpt-oss-120b`

The model is a built-in row (`catalog/cerebras.rs`), with Cerebras's published figures of 2026-12-16:

- $0.35 in and $0.75 out a million tokens;
- a 131,072-token window and a 40,000-token output cap. The free trial's are 65,536 and 32,768, and an operator on that
  tier writes them under `[catalog."gpt-oss-120b"]`;
- text only;
- reasoning at low, medium (the default) or high: the row says `Always` and `effort`, as OpenAI's GPT rows do, so the
  effort a request names reaches the wire as it is (an `Implicit` row's three levels would send `medium` as `high`);
- an automatic cache of 128-token blocks.

**No price is published for a cache hit, so a hit is priced as input.** That is the safe side, and it is said in the
row's source. The tokenizer is unmeasured, so Claude's densest figures estimate it: an over-estimate, the safe side for
the context fit. Origin `us`, which stands on Cerebras's host only where the provider block vouches for it
(`origin = "us"`).

The sanity test that holds every built-in row to a 200K window, a 64K cap and a cache read cheaper than input
(`catalog::tests::builtin_rows_are_sane_and_priced`) passes over this one row. Its own test holds it to each figure it
publishes instead.

## 4. Jev may pick it: route.v20's `gpt_oss`

`routing::model::OPTIONS` gains `gpt_oss`, and so does `CHEAP_TIER`. route.v20 is route.v19 with one option added,
word for word otherwise. Its text offers the model for a quick reply in conversation that needs nothing but the model's
own knowledge, and not for:

- a tool, a file, a code change or a setting;
- a picture or a document;
- judgement, review, planning or care;
- a session the state says is `cheaper_to_stay`.

route.v19 is retired. route.v20 acts on landing, the standing rule for a new compiled version, and it was not measured
before it landed. Its comparison is issue 11's, with the retuning of the option texts.

OpenAI's own models stay out of Jev's hands: `catalog::gpt`'s tests still refuse any option on OpenAI's provider and
any `gpt-` model but this one open-weight model on Cerebras.

- **With no profile for it**, the shipped config, a pick of `gpt_oss` stays where it was (`fallback`), as any option
  with no profile does. Until the operator adds the profile, a quick reply Jev sends there runs on the session's own
  model.
- **The warm-cache guard** holds a move to it back from a warm cache. Its hits cost what input costs, so on a session
  warm on Sonnet the next request costs more there than staying, and the turn stays (`cache_hold`).
- **A task stalled on it steps up to Sonnet** (`next_model_up`): it is a light model, as Haiku and Flash are.

## 5. The context fit

Routing had no check that a request fits the model it picks: every option's window was 200K or more, and a turn past
one met the provider's refusal and the compiler's ring. A 131K window makes the check owed. A pick now falls back
when the request's upper bound (`compiler::Estimate::upper`, the estimate and its margin) is more than the profile's
room: the model's window less the output the profile's call reserves (`routing::room`).

- The check applies to every pick, not to this model alone: a message's, a task's brief (its first request) and a
  checkpoint's (the task's request as it stands, at its upper bound).
- The owner's own correction weighs no request: his word is not refused for size.
- The template's profile caps its output at 8,192, so its room is 122,880 tokens. Without a cap, the model's 40,000
  leave 91,072.

## 6. Since: quick replies that fit, and plans (issue 131, part 2)

The fit above weighed the request as compiled for the session's model. Since route.v21 it weighs the request as it
would be compiled for the pick, under the pick's plan and working window, and a quick reply is compiled without tools.
The model's limits are by plan (`free`, `paygo`, or one of the operator's own). Since route.v22 (part 3) the window is
weighed hard and the plan's tokens a minute soft, each pick at its own model's token rates (gpt-oss-120b's measured),
and a quick reply's pick is a one-turn detour. `quick-replies.md` has it.

## 7. What is open (as of bundle 254)

- **The live measurement.** The issue asks for time to first token and total time on a few invented quick replies,
  beside Haiku. It was not taken in bundle 254: the vault's Cerebras key was refused (`401 Wrong API Key`). It runs
  once a working key is in the vault. The probe is kept with the bundle's report.
- **What Cerebras keeps of API content.** It must be read and stated before private turns are routed there (the
  issue's last line). It was not read in this bundle.
- **The tokenizer's density** and the option's words, under issue 11.
