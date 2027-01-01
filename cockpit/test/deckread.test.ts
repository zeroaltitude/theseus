import { test } from 'node:test'
import assert from 'node:assert/strict'
import { deckReads, readsMore } from '../src/lib/deckread.ts'

const q = (s: string) => new URLSearchParams(s)

test('a session page reads the newest messages, never a whole stream', () => {
  assert.equal(deckReads(q('')), 300)
  assert.equal(deckReads(q('n=1000')), 1000)
  for (const odd of ['n=999999', 'n=3000']) assert.equal(deckReads(q(odd)), 3000)
  for (const odd of ['n=0', 'n=-4', 'n=x', 'n=1.5']) assert.equal(deckReads(q(odd)), 300)
})

test('a link to one turn, and a moment of the past, read as far back as the page ever does', () => {
  assert.equal(deckReads(q('turn=trn_1')), 3000)
  assert.equal(deckReads(q('call=act_1')), 300)
  assert.equal(deckReads(q(''), true), 3000)
})

test('one press reads more, until all is there or the page is at its most', () => {
  assert.equal(readsMore(300, 300), 1000)
  assert.equal(readsMore(1000, 1000), 3000)
  assert.equal(readsMore(300, 120), null)
  assert.equal(readsMore(3000, 3000), null)
})
