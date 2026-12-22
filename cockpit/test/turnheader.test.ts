// A transcript's turn header says how fast the model wrote (issue 133; the owner saw none, bundle 260): from the
// ledger's `turn.started` and `turn.ended` rows, through `turnRows` (what Transcript's `turns` map holds), to the
// header's own readouts rendered (`TurnSpeed`, which Transcript draws beside the turn's time).
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import type { LedgerEntry } from '../src/protocol.gen/index.ts'
import { turnRows } from '../src/lib/turns.ts'
import { TurnSpeed } from '../src/components/turnSpeed.ts'
import { TurnModel } from '../src/components/turnModel.ts'

let position = 0
const row = (kind: string, at: number, data: Record<string, unknown> = {}): LedgerEntry =>
  ({ position: ++position, at_unix_ms: at, kind, session_id: 'ses_a', turn_id: 'turn_a', data }) as LedgerEntry

const header = (rows: LedgerEntry[]): string => {
  const [t] = turnRows(rows)
  return renderToStaticMarkup(createElement(TurnSpeed, { t }))
}

test("a turn.ended row with decode makes the header say its first token and its rate", () => {
  const html = header([
    row('turn.started', 1_000),
    row('turn.ended', 2_190, { loops: 1, elapsed_ms: 1_190, first_token_ms: 190, model: 'gpt-oss-120b',
      decode: { output_tokens: 1_900, decode_ms: 1_000, calls: 1, written_tokens: 1_881 } }),
  ])
  assert.match(html, /first token 190 ms/)
  assert.match(html, /1,881 tok\/s/)
})

test('a short reply, or a row from before the window, says its first token alone', () => {
  const short = header([row('turn.started', 1_000), row('turn.ended', 1_400, { first_token_ms: 290,
    decode: { output_tokens: 7, decode_ms: 12, calls: 1, written_tokens: 6 } })])
  assert.match(short, /first token 290 ms/)
  assert.doesNotMatch(short, /tok\/s/)
  const old = header([row('turn.started', 1_000), row('turn.ended', 13_190, { first_token_ms: 5_913,
    decode: { output_tokens: 897, decode_ms: 71, calls: 2 } })])
  assert.match(old, /first token 5\.91 s/)
  assert.doesNotMatch(old, /tok\/s/)
})

test('a turn.ended row with no start in the rows read still makes its header', () => {
  const html = header([row('turn.ended', 2_190, { elapsed_ms: 1_190, first_token_ms: 190,
    decode: { output_tokens: 300, decode_ms: 2_000, calls: 1, written_tokens: 300 } })])
  assert.match(html, /first token 190 ms.*150 tok\/s/)
})

test('a turn with neither figure draws nothing', () => {
  assert.equal(header([row('turn.started', 1_000), row('turn.ended', 1_200, {})]), '')
})

// Issue 147: the header names the thinking level beside the model, from the request the daemon sent.
const model = (rows: LedgerEntry[]): string => {
  const [t] = turnRows(rows)
  return renderToStaticMarkup(createElement(TurnModel, { t }))
}

test('a turn.ended row with a level makes the header name it beside the model', () => {
  const html = model([row('turn.started', 1_000), row('turn.ended', 2_000, { model: 'claude-opus-5-5', level: 'effort high' })])
  assert.match(html, /claude-opus-5-5<\/span><span[^>]*>effort high</)
})

test('a model with no level, or a row from before it, names the model alone', () => {
  const html = model([row('turn.started', 1_000), row('turn.ended', 2_000, { model: 'gpt-oss-120b' })])
  assert.match(html, /gpt-oss-120b/)
  assert.doesNotMatch(html, /turn-level/)
  assert.equal(model([row('turn.started', 1_000), row('turn.ended', 2_000, { level: 'effort high' })]), '')
})
