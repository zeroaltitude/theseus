// A turn's rate in words (`src/lib/speed.ts`), run by `npm test`: the same cases as theseus-protocol's `speed::tests`,
// so the cockpit's turn header says the number the reply's footer says (issue 133).
import { test } from 'node:test'
import assert from 'node:assert/strict'
import type { Decode } from '@protocol'
import { perSecond, rateWords, SPEED_MIN_TOKENS } from '../src/lib/speed.ts'
import { summarize } from '../src/lib/summary.ts'

const one = (output_tokens: number, decode_ms: number): Decode => ({ output_tokens, decode_ms, calls: 1 })

test("one call's rate is its tokens after the first over its time after the first", () => {
  assert.equal(perSecond(one(1900, 1000)), 1899)
  assert.equal(rateWords(one(1900, 1000)), '1,899 tok/s')
})

test('many loops add their tokens and their decode times', () => {
  assert.equal(perSecond({ output_tokens: 802, decode_ms: 4000, calls: 2 }), 200)
  assert.equal(rateWords({ output_tokens: 802, decode_ms: 4000, calls: 2 }), '200 tok/s')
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
  assert.equal(rateWords(one(86, 10000)), '8.5 tok/s')
  assert.equal(rateWords(one(25001, 10000)), '2,500 tok/s')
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
