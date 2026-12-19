// The web chat's publish control (issue 134, `src/lib/publishplaces.ts`): the session's own home first, labelled, and
// alone for the one-press button; a session with no Discord home gets the list as it was.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import type { BindingStatus, PlaceInfo } from '../src/protocol.gen/index.ts'
import { homePlace, publishAsk, publishChoices } from '../src/lib/publishplaces.ts'

const places = [
  { place: 'cli', name: 'CLI', class: 'private' },
  { place: 'web', name: 'web', class: 'private' },
  { place: 'discord:channel:111', name: '#harbour', class: 'private' },
  { place: 'discord:channel:222', name: '#quay', class: 'shared' },
  { place: 'discord:dm:900', name: 'DM @ada', class: 'private' },
] as PlaceInfo[]

const binding = (places: object[]) => ({ kind: 'discord', state: 'connected', places, connected_at_ms: 0 }) as unknown as BindingStatus
const bindings = [binding([
  { kind: 'channel', label: '#harbour', channel_id: '111', session_id: 'ses_harbour', users: ['900'], mention_only: false, last_activity_ms: 0 },
  { kind: 'dm', label: 'DM @ada', channel_id: '555', session_id: 'ses_dm', users: ['900'], mention_only: false, last_activity_ms: 0 },
])]

test("a DM's session finds its home by its user, a channel's by its id", () => {
  assert.equal(homePlace(bindings, 'ses_dm'), 'discord:dm:900')
  assert.equal(homePlace(bindings, 'ses_harbour'), 'discord:channel:111')
  assert.equal(homePlace(bindings, 'ses_web'), null)
  assert.equal(homePlace(bindings, undefined), null)
  assert.equal(homePlace(undefined, 'ses_dm'), null)
})

test('the home is first and labelled as this conversation; the others follow in their order', () => {
  const { home, choices } = publishChoices(places, bindings, 'ses_dm')
  assert.deepEqual(home, { place: 'discord:dm:900', name: 'DM @ada', words: 'this conversation: DM @ada' })
  assert.deepEqual(choices.map((c) => c.words), ['this conversation: DM @ada', '#harbour (private)', '#quay (shared)'])
  const channel = publishChoices(places, bindings, 'ses_harbour')
  assert.deepEqual(channel.choices.map((c) => c.place), ['discord:channel:111', 'discord:channel:222', 'discord:dm:900'])
})

test('a session with no Discord home gets the list as it was, and no button', () => {
  const { home, choices } = publishChoices(places, bindings, 'ses_web')
  assert.equal(home, null)
  assert.deepEqual(choices.map((c) => c.words), ['#harbour (private)', '#quay (shared)', 'DM @ada (private)'])
})

test('a home the places list does not hold is no home', () => {
  const gone = [binding([{ kind: 'channel', label: '#gone', channel_id: '333', session_id: 'ses_gone', users: [], mention_only: false, last_activity_ms: 0 }])]
  assert.equal(publishChoices(places, gone, 'ses_gone').home, null)
})

test('the question asked first names the place', () => {
  assert.equal(publishAsk('DM @ada'), 'Publish this into DM @ada? Everyone who can read DM @ada will.')
})
