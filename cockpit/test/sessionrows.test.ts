// A long session's page (`src/lib/sessionrows.ts`, theseus-kuzw), run by `npm test`.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { turnsBefore } from '../src/lib/sessionrows.ts'

test('a turn of a long session keeps its own number when only the newest turns are here', () => {
  const held = [...Array.from({ length: 19 }, () => ({ end: 1 })), {}]
  const older = turnsBefore(held, 636, false)
  assert.deepEqual([older + 1, older + held.length], [618, 637], 'the newest ended turn is 636, and the one that runs is the next')
  assert.equal(turnsBefore(held, 12, true), 0, 'a session whose every row is here starts at one')
  assert.equal(turnsBefore(held, 0, false), 0, 'its count not read yet')
})

test('the page says the session’s own spend, says what is only of its newest calls, and asks for no rows on a clock', () => {
  const deck = readFileSync(new URL('../src/views/SessionDeck.tsx', import.meta.url), 'utf8')
  assert.match(deck, /spent=\{whole \|\| past \? undefined : session\.cost_usd\}/)
  assert.match(deck, /of the newest \{calls\.length\} model calls/)
  for (const f of ['views/SessionDeck.tsx', 'ops/JoinPane.tsx']) assert.doesNotMatch(readFileSync(new URL(`../src/${f}`, import.meta.url), 'utf8'), /useLedger\(|useHistoryRows\(/, f)
})
