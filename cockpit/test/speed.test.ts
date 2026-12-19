// A turn's rate in words (`src/lib/speed.ts`), run by `npm test`: the same cases as theseus-protocol's `speed::tests`,
// so the cockpit's turn header says the number the reply's footer says (issue 133).
import { test } from 'node:test'
import assert from 'node:assert/strict'
import type { Decode } from '@protocol'
import { perSecond, rateWords, SPEED_MIN_TOKENS } from '../src/lib/speed.ts'
import { summarize } from '../src/lib/summary.ts'

/** One counted call: `output_tokens` written, `written_tokens` of them inside its `decode_ms` window. */
const one = (output_tokens: number, decode_ms: number, written_tokens = output_tokens - 1): Decode => ({ output_tokens, decode_ms, calls: 1, written_tokens })

test("one call's rate is its tokens after the first over its time after the first", () => {
  assert.equal(perSecond(one(1900, 1000, 1881)), 1881)
  assert.equal(rateWords(one(1900, 1000, 1881)), '1,881 tok/s')
})

test('many loops add their tokens and their decode times', () => {
  assert.equal(perSecond({ output_tokens: 802, decode_ms: 4000, calls: 2, written_tokens: 800 }), 200)
  assert.equal(rateWords({ output_tokens: 802, decode_ms: 4000, calls: 2, written_tokens: 800 }), '200 tok/s')
})

test('a short reply, nothing counted or no figures say no rate', () => {
  assert.equal(rateWords(one(SPEED_MIN_TOKENS - 1, 100)), null)
  assert.notEqual(rateWords(one(SPEED_MIN_TOKENS, 100)), null)
  assert.equal(rateWords({ output_tokens: 0, decode_ms: 0, calls: 0 }), null)
  assert.equal(rateWords(one(500, 0)), null)
  assert.equal(rateWords(undefined), null)
  assert.equal(rateWords(null), null)
})

test('a slow rate keeps a decimal and a fast one groups its thousands', () => {
  assert.equal(rateWords(one(86, 10000, 85)), '8.5 tok/s')
  assert.equal(rateWords(one(25001, 10000, 25000)), '2,500 tok/s')
})

test('the cutoff is eight tokens (build 260): seven say no rate, eight do', () => {
  assert.equal(SPEED_MIN_TOKENS, 8)
  assert.equal(rateWords(one(7, 20, 6)), null)
  assert.equal(rateWords(one(8, 20, 7)), '350 tok/s')
})

test('a tiny window says two significant figures, and one of 100 ms every figure', () => {
  // The ledger's gpt-oss-120b reply: 38 tokens, a 13 ms window, 25 written inside it.
  assert.equal(rateWords(one(38, 13, 25)), '1,900 tok/s')
  assert.equal(rateWords(one(38, 13, 37)), '2,800 tok/s')
  assert.equal(rateWords(one(9, 1, 8)), '8,000 tok/s')
  assert.equal(rateWords(one(286, 100, 285)), '2,850 tok/s')
  assert.equal(rateWords(one(86, 13, 85)), '6,500 tok/s')
})

test('every rounding is half up and made once, as the daemon makes it', () => {
  // 25 written over 4 s is 6.25: the daemon says 6.3, and so does this.
  assert.equal(rateWords({ output_tokens: 26, decode_ms: 4000, calls: 1, written_tokens: 25 }), '6.3 tok/s')
  // 11 written over 76 ms is 144.7: 140, not 150 by way of 145.
  assert.equal(rateWords({ output_tokens: 12, decode_ms: 76, calls: 1, written_tokens: 11 }), '140 tok/s')
  // 9.96 says 10.
  assert.equal(rateWords({ output_tokens: 1000, decode_ms: 100_000, calls: 1, written_tokens: 996 }), '10 tok/s')
  // 1,250 from a short window says 1,300.
  assert.equal(rateWords({ output_tokens: 126, decode_ms: 80, calls: 1, written_tokens: 100 }), '1,300 tok/s')
})

test('a row from before the window (no written tokens, builds 257 to 259) says no rate', () => {
  // The Claude turn of 2026-12-18 20:55 that read 12,606 tok/s: its window was one burst.
  assert.equal(rateWords({ output_tokens: 897, decode_ms: 71, calls: 2 }), null)
  // The same turn as build 260 counts it: the burst call left out, the other at Sonnet's speed.
  assert.equal(rateWords({ output_tokens: 217, decode_ms: 1451, calls: 1, written_tokens: 217 }), '150 tok/s')
})

const row = (kind: string, data: Record<string, unknown>) =>
  ({ seq: 1, at_unix_ms: 2000, kind, session_id: 'ses_a', turn_id: 'trn_a', data }) as never

test("the ledger's line for a turn says its rate, and a turn with none says nothing", () => {
  const decode = one(1900, 1000)
  const line = summarize(row('turn.ended', { loops: 1, tool_calls: 0, cost_usd: 0, elapsed_ms: 1190, first_token_ms: 190, decode }))
  assert.match(line, /\(first token 190 ms\) · 1,899 tok\/s/)
  const short = summarize(row('turn.ended', { loops: 1, tool_calls: 0, cost_usd: 0, elapsed_ms: 1190, first_token_ms: 190 }))
  assert.doesNotMatch(short, /tok\/s/)
})
