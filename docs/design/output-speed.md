# How fast the model wrote: a reply's output rate (issue 133)

A reply says how fast its model wrote, beside the total time it already said:

```
1.2 s · 1,900 tok/s · first token 190 ms
```

## Where it is said

- **A reply's footer** in Discord (and a task's reply in its own channel), after the total time.
- **The CLI's status line**, the bracketed line after every `theseus ask` (with `--trace` or without), after the total
  and the first token it already said: `1190 ms (first token 190 ms) · 1,900 tok/s`.
- **The terminal UI's line after a reply**: `1.2 s · 1,900 tok/s · first token 190 ms · Sonnet 5.5`.
- **The cockpit**: a turn's header in a session's transcript (the session deck and the Operations page's join pane),
  and the ledger's `turn.ended` line.

The CLI's status line and the cockpit say the first token whenever it is known (a 0 ms one too), with or without a
rate. The Discord footer and the terminal UI say it beside the rate, which from build 260 nearly every reply has; for
a reply with no rate (under 8 tokens, or a stream that cannot support one) they say the total alone, as before. To
say the first token alone there too changes the Discord DM flow that the owner locked
(`crates/theseus-discord/src/golden/dm_flow.txt`), so that change waits for his signed keel ack.

## The figure

- **Rate**: the output tokens a call wrote while its stream showed it writing, over that time: the call's *writing
  window*. The output tokens include the model's reasoning tokens, so this is the decode speed, not the speed of the
  visible text.
- **First token**: the time to the reply's first token, as the status line and the cockpit already said it: the last
  loop's, since that is the call the reply itself streams from.
- **A turn of several loops** adds its calls: the tokens written inside each call's window over the windows' summed
  time. The time spent in tools between the calls, and each call's wait before its model began writing, count
  nowhere, so a turn with tools reads at its model's speed and not at the turn's.

### The writing window (build 260)

A stream does not always deliver output as it is written. Measured on 2026-12-18:

- Claude's summarized thinking arrives in one burst when the thinking ends, with the first part of the text behind it;
  only then is the text paced (about one delta every 38 ms).
- A tool call's arguments can arrive whole at the end.
- A server can hold the headers until the whole reply is written: one call sent 680 tokens in 5 ms.

So builds 257 to 259, which timed a call from its first delta to its end, read Claude at 450 to 136,000 tok/s (a turn
of 897 tokens with a `decode_ms` of 71 said about 12,600). The window now runs from the stream's own sign that the
model began writing to the stream's own end:

| arm | the window opens at | it closes at |
|---|---|---|
| Anthropic (`anthropic`) | the first content block's start, which comes with the headers once the prompt is read, thinking included | `message_stop` |
| OpenAI Responses (`openai`) | the first output item begun, reasoning included | `response.completed` |
| Chat Completions (`openai_chat`, gpt-oss-120b on Cerebras) | the first piece of output, since this host sends its headers before it reads the prompt | `data: [DONE]` |

Timed so, the same Claude calls read 110 to 230 tok/s, and the paced part of a stream agrees with the whole of it.

An *arrival* is a run of network reads less than a millisecond apart: what a burst delivers at once. The pieces of
output (deltas of text, reasoning or a call's arguments) in the arrival that opened the window were written before
it opened, so their share of the call's tokens is taken off: a host that sends about fifteen tokens a piece
(gpt-oss-120b's) would otherwise count its first fifteen against no time. That is the one estimate in the figure,
and it assumes the pieces carry about as many tokens each.

The window rides on each call's timing (`timing.window` in its `provider.call` row: `span_us`, `pieces`, `first`,
`arrivals`, `ended`, `hidden`), so a figure can always be traced to the stream that made it.

### What the figure is based on, and its precision

- The window is measured on the daemon's monotonic clock to the microsecond and stored to the nearest millisecond
  (`decode_ms`). A 13 ms window is therefore good to about ±0.5 ms, ±4%.
- So under 100 ms of window the rate is said to **two significant figures**: 38 tokens with 25 of them written in a
  13 ms window read `1,900 tok/s`, not `1,923`. From 100 ms, every figure (`2,850 tok/s`). Under ten, one decimal
  (`8.5 tok/s`); thousands are grouped. Every rounding is half up and made once, from the rate itself, in the
  daemon and in the cockpit alike (6.25 says `6.3`; 144.7 from a short window says `140`).
- The arrival a window opens with is a network read, so on a fast host the figure measures the stream's pace, which
  for a short reply is a handful of reads.

## When it says nothing

- **A short reply.** Under 8 output tokens (`theseus_protocol::SPEED_MIN_TOKENS`; 40 before build 260, which hid every
  "thanks" or "hi") there is no rate. The cutoff is low because the window, not the count, keeps the figure honest.
- **A call whose stream cannot support one** is left out of the sum (a turn with no call counted says nothing):
  - **one burst**: every piece arrived in the arrival that opened the window, as when a server holds a whole reply;
  - **a burst a pause split**: the pieces after the opening came more than 16 an arrival on average
    (`SPEED_MAX_PIECES_AN_ARRIVAL`), as when the reader paused a few milliseconds in the middle of a held reply. A
    paced stream carries one or two an arrival, and Claude's thinking burst with the paced text after it about
    three, so a Claude call whose tool arguments or whole short text came in one burst after its thinking says
    nothing either;
  - **a missing end**: the stream stopped without its own end (a Chat Completions stream with no `[DONE]` is closed
    by the connection, whose timing is not the model's);
  - **reasoning not streamed**: the usage counts reasoning tokens that the stream neither carried nor showed the start
    of, so they were written before the window opened;
  - under two output tokens, or a window under half a millisecond.
- **A row from builds 257 to 259** has no `written_tokens`, and every surface reads it as no rate: its window ran from
  the first delta and could have been one burst.
- **A daemon before it** sends no `decode`, and every surface reads the result as it did.

## Where it comes from

- `theseus_protocol::Window` and `Decode` (`crates/theseus-protocol/src/speed.rs`): a call's window, and the turn's
  counted output tokens, written tokens, summed window and number of calls. `Decode::add_call` decides whether a call
  counts (`Window::supports`); `per_second`, `rate_words` and `TurnSubmitResult::speed_words` say it.
- `crates/theseus-core/src/provider/pace.rs` builds each call's window as its reads and events arrive, in every arm.
  The turn adds each call as it settles (`turn/model_call.rs`, from the response's `usage.output_tokens` and
  `timing.window`). `TurnSubmitResult.decode` carries it to every client, and the `turn.ended` ledger row carries it
  to the cockpit (only when a call was counted, so an old row reads as before).
- The CLI's status line takes `Decode::rate_words` only, since it already says the first token. The cockpit's
  `src/lib/speed.ts` is the same rule in TypeScript, tested on the same cases, and its turn header is `TurnSpeed`
  (`components/turnSpeed.ts`).
- **The first token on OpenAI's Responses arm** is the first item begun or the first delta (`wire::began`), never a
  finished item.
- **An open cockpit tab after an install** keeps drawing with the code it loaded. The heartbeat bar says
  "new build: reload" once health names a build other than the one that served the page.

The store format is unchanged (62). The new keys are optional JSON, written only where a call was counted or a window
was seen: `decode.written_tokens` in the `turn.ended` ledger row and the turn result an outbox reply's action carries,
and `timing.window` in the `provider.call` row. A build before them reads all three as before, since an unknown key is
ignored there (as `defcon` was when it came).
