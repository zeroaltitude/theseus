// Upkeep in one line (349): well, or what needs a look, and when memory was last sorted.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import type { Health } from '@protocol'
import { notesHeld, upkeepLine } from '../src/lib/upkeep.ts'

const NOW = 1_800_000_000_000
const H = 3_600_000
const judge = { enabled: true, breaker: 'closed', breakers: ['rerank: closed'], paused: false, key: 'ready', gone: '' }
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
  assert.match(words({ judge: { ...judge, key: 'not configured' } }), /^judging has no key/)
  assert.match(words({ judge: { ...judge, breakers: ['rerank: open (20s left)'] } }), /^ranking memories gets no answer/)
  assert.deepEqual(upkeepLine(health({ memory: { sorted_ms: NOW - 48 * H } }), NOW), { tone: 'wait', words: 'memory not sorted for 2d' })
  assert.equal(words({ memory: { sorted_ms: NOW - 48 * H }, judge: { ...judge, enabled: false } }), 'all well', 'with the judge off nothing is sorted, and that is his choice')
  assert.equal(words({ memory: { mode: 'off', sorted_ms: NOW - 48 * H } }), 'all well', 'nor with the memory off')
  assert.match(words({ index: { state: 'down' } }), /^memory down/)
  assert.match(words({ disk: { state: 'below_floor', free_mb: 1 } }), /^disk jobs refused/)
})

test('the backup: whole, how far behind, amber after ten minutes, and nothing where none is set', () => {
  const at = (d: object) => upkeepLine(health({ memory: undefined, uptime_secs: 1200, aws: { accounts: [{}, { durability: d }] } }), NOW)
  const M = 60_000
  assert.deepEqual(at({ state: 'caught_up', last_shipped_unix_ms: NOW - 28_000 }), { tone: 'ok', words: 'all well · backup whole' })
  assert.deepEqual(at({ state: 'shipping', oldest_unshipped_unix_ms: NOW - 30_000 }), { tone: 'ok', words: 'all well · backup 30s behind' })
  assert.deepEqual(at({ state: 'failing', oldest_unshipped_unix_ms: NOW - 9 * M }), { tone: 'ok', words: 'all well · backup 9m behind' })
  assert.deepEqual(at({ state: 'failing', oldest_unshipped_unix_ms: NOW - 11 * M }), { tone: 'wait', words: 'backup 11m behind' })
  assert.deepEqual(at({ state: 'failing', last_shipped_unix_ms: NOW - 15 * M }), { tone: 'wait', words: 'backup 15m behind' }, 'it cannot say what waits: since it last copied')
  assert.deepEqual(at({ state: 'waiting' }), { tone: 'wait', words: 'backup 20m behind' }, 'nor that: since the start')
  assert.deepEqual(at({ state: 'stopped' }), { tone: 'fault', words: 'backup has stopped' })
  assert.doesNotMatch(words({ aws: { accounts: [{}] } }), /backup/)
})

test('the Ship’s hold says what the index holds, and nothing when it does not say', () => {
  assert.equal(notesHeld(health({ memory: { nodes: 0 }, index: { state: 'ready', status: { nodes: 48_210 } } })), '48,210 notes')
  assert.equal(notesHeld(health()), undefined)
})
