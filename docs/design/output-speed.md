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
- **The cockpit**: a turn's header in a session's transcript, beside its first token, and the ledger's `turn.ended`
  line.

## The figure

- **Rate**: output tokens a second after the first token. For one provider call it is
  (output tokens − 1) / (total time − time to the first token). The output tokens include the model's reasoning
  tokens, so this is the decode speed, not the speed of the visible text.
- **First token**: the time to the reply's first token, as the status line and the cockpit already said it: the last
  loop's, since that is the call the reply itself streams from.
- **A turn of several loops** adds its calls: its total output tokens (less each call's first) over its summed decode
  time, each call's time after its own first token. The time spent in tools between the calls, and each call's wait
  for its first token, count nowhere, so a turn with tools reads at its model's speed and not at the turn's.

## When it says nothing

- **A short reply.** Under 40 output tokens (`theseus_protocol::SPEED_MIN_TOKENS`) there is no rate: a whole reply of a
  few dozen tokens can arrive in one or two chunks of the stream, so the rate would be the chunking, not the model.
- **A figure missing or zero.** The figures are each provider call's own: its output tokens from its usage and its
  first token and total time from its own timing. A call with no first token (or one at 0 ms, which is no
  measurement), under two output tokens, or no time after its first token is not counted, so a rate is never made from
  a guess. A turn with no call counted says nothing.
- **A daemon before it** sends no `decode`, and every surface reads the result as it did.

## Where it comes from

- `theseus_protocol::Decode` (`crates/theseus-protocol/src/speed.rs`): the turn's counted output tokens, summed decode
  time and number of calls. The turn adds each provider call to it as the call settles (`turn/model_call.rs`, from the
  response's `usage.output_tokens` and `timing`). `TurnSubmitResult.decode` carries it to every client, and the
  `turn.ended` ledger row carries it to the cockpit (only when a call was counted, so an old row reads as before).
- `TurnSubmitResult::speed_words` says it for the footers; the CLI's status line takes `Decode::rate_words` only,
  since it already says the first token. The cockpit's `src/lib/speed.ts` is the same rule in TypeScript, tested on
  the same cases.
- **The first token on OpenAI's Responses arm** (the `openai` provider kind) was timed by the first *finished* output
  item, which for a long answer is nearly the end of the call. It is now the first item begun or the first delta
  (`provider/openai/wire.rs`'s `began`), as the Anthropic and Chat Completions arms already timed theirs, and a
  finished item never stands in for it: a stream that never says an item began has no first token, and no rate. So
  that arm's first token reads earlier than before, and its rate is a real decode rate.
- **The end of a Chat Completions call** (the `openai_chat` kind, Cerebras's gpt-oss-120b) is its stream's own
  `data: [DONE]`, not the connection's close, which a server may hold open after it; the Anthropic and Responses arms
  already stopped at their stream's own end (`message_stop`, `response.completed`).

The store format is unchanged (62). The new key is optional JSON, written only where a call was counted, in two stored
places: the `turn.ended` ledger row and the turn result an outbox reply's action carries. A build before it reads both
as before, since an unknown key is ignored there (as `defcon` was when it came).
