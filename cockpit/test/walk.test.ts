import test from 'node:test'
import assert from 'node:assert/strict'
import { enough, joined } from '../src/lib/walk.ts'
import type { LedgerEntry } from '../src/protocol.gen/index.ts'

const row = (position: number): LedgerEntry => ({ position, at_unix_ms: position * 1000, kind: 'loop.started', session_id: null, turn_id: null, data: {} })

test('a read back stops once every reader has its time and its number of rows', () => {
  const day = { since: 5000, least: 3 }
  assert.equal(enough([day], 0), false, 'nothing is read yet')
  assert.equal(enough([day], 2, 4000), false, 'the day is there, and too few rows')
  assert.equal(enough([day], 3, 6000), false, 'rows enough, and not back to the day')
  assert.equal(enough([day], 3, 5000), true)
  assert.equal(enough([day, { since: -Infinity, least: 0 }], 900, 1), false, 'another asks for every row')
  assert.equal(enough([{ since: 9000, least: 2 }], 2, 9500), false, 'the newest rows alone are asked for by their time too')
})

test('pages read back, the newest first, join the copy in the ledger’s order', () => {
  const held = [row(7), row(8)]
  assert.deepEqual(joined([[row(5), row(6)], [row(3), row(4)]], held).map((r) => r.position), [3, 4, 5, 6, 7, 8])
  assert.equal(joined([], held), held)
})
