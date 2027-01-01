// Upkeep in one line (349): well, or what needs a look, and when memory was last sorted.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import type { Health } from '@protocol'
import { upkeepLine } from '../src/lib/upkeep.ts'

const NOW = 1_800_000_000_000
const H = 3_600_000
const judge = { enabled: true, breaker: 'closed', paused: false, key: 'ready', gone: '' }
const health = (over: object = {}): Health => ({
  judge, index: { state: 'ready' }, memory: { sorted_ms: NOW - 4 * H }, imported: { sync: { at_ms: NOW - H } }, disk: { state: 'ok', free_mb: 90_000 }, ...over,
}) as unknown as Health
const words = (over?: object) => upkeepLine(health(over), NOW).words

test('all well, and when memory was sorted', () => {
  assert.deepEqual(upkeepLine(health(), NOW), { tone: 'ok', words: 'all well · memory sorted 4h ago' })
  assert.equal(words({ memory: undefined, judge: undefined, imported: {}, index: undefined }), 'all well', 'what is switched off is no trouble')
})

test('what needs a look takes the place of "all well", the worst first', () => {
  const two = upkeepLine(health({ judge: { ...judge, paused: true }, imported: { sync: { at_ms: NOW, error: 'x' } } }), NOW)
  assert.equal(two.tone, 'fault')
  assert.equal(two.words, 'the last import failed · judging rests: its day’s limit · memory sorted 4h ago')
  assert.match(words({ judge: { ...judge, breaker: 'open (20s left)' } }), /^judging gets no answer/)
  assert.match(words({ judge: { ...judge, key: 'failed: no such item' } }), /^judging stands still/)
  assert.match(words({ index: { state: 'down' } }), /^memory down/)
  assert.match(words({ disk: { state: 'below_floor', free_mb: 1 } }), /^disk jobs refused/)
})
