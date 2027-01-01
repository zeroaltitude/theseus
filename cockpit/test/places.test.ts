// Where he and Theseus talk, in the page's words (`src/lib/places.ts`).
import { test } from 'node:test'
import assert from 'node:assert/strict'
import type { PlaceSaid, SessionInfo } from '../src/protocol.gen/index.ts'
import { lineWords, placeName } from '../src/lib/places.ts'

const said = (over: Partial<PlaceSaid>): PlaceSaid => ({ place: 'web', name: 'The web', session: 'ses_1', yours: true, line: 'hello', at_ms: 1, ...over })
const session = (over: object) => ({ session_id: 'ses_1', kind: 'conversation', label: null, title: 'How is it going?', ...over }) as unknown as SessionInfo

test('a line says who said it, in plain words', () => {
  assert.equal(lineWords(said({})), 'You: hello')
  assert.equal(lineWords(said({ yours: false, line: '**Done**: `make` is green' })), 'Theseus: Done: make is green')
})

test('a place is named as the list names it, and what is none keeps its own name', () => {
  assert.equal(placeName(session({}), [said({})]), 'The web')
  assert.equal(placeName(session({ session_id: 'ses_2', label: 'discord DM @ana' }), [said({})]), 'DM @ana')
  for (const none of [session({ kind: 'task' }), session({ started: { by: 'agent', others: true } }), session({ session_id: 'ses_3' }), undefined]) assert.equal(placeName(none, none?.session_id === 'ses_3' ? [] : [said({})]), undefined)
})
