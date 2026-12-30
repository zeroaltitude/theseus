// The labels of an item (theseus-9ymz0; build 316): the chips, their tones and words, which of many show, and the call
// Clear makes. The components are read as text, as test/ops-page.test.ts reads the page.
import test from 'node:test'
import assert from 'node:assert/strict'
import { existsSync, readFileSync } from 'node:fs'
import type { ItemFlag, ItemLabelsView } from '../src/protocol.gen/index.ts'
import { askOf, chipsOf, chipsShown, CHIPS_SHOWN, FLAG_SAYS, toneOf } from '../src/lib/labels.ts'

const read = (f: string) => readFileSync(new URL(`../src/${f}`, import.meta.url), 'utf8')
const flag = (word: string, over: Partial<ItemFlag> = {}): ItemFlag =>
  ({ flag: word, band: 'act', confidence: 0.92, source: 'http.fetch https://example.test/tides', pack: 'content.v5', at_ms: 1_000, ...over })
const item = (node: string, flags: ItemFlag[], over: Partial<ItemLabelsView> = {}): ItemLabelsView =>
  ({ node, state: 'labelled', kind: 'fetched_page', source: 'http.fetch https://example.test/tides', questions: [], flags, topics: [], ...over })

test('no labelled item is no chip, and neither is a daemon that does not know the list', () => {
  assert.deepEqual(chipsOf([]), [])
  assert.deepEqual(chipsOf(undefined), [])
  assert.deepEqual(chipsOf([item('nod_e1', [])]), [])
})

test('a chip names the flag and its item, and its tooltip the kind, the source, the confidence and the band', () => {
  const [c] = chipsOf([item('nod_e1', [flag('injection')])])
  assert.equal(c.text, '⚑ injection')
  assert.equal(c.node, 'nod_e1')
  assert.equal(c.title, 'fetched page · http.fetch https://example.test/tides · 92% · act\n'
    + 'It seems to try to steer Theseus. Theseus reads it as text, and nothing is held or refused for it.')
})

test('an item whose labels do not read is said, and offers no Clear', () => {
  const [c, ...rest] = chipsOf([item('nod_e1', [], { state: 'failed', why: 'its record does not read' })])
  assert.equal(rest.length, 0)
  assert.deepEqual([c.text, c.node, c.clear], ['⚑ labels unread', 'nod_e1', undefined])
  assert.match(c.title, /its record does not read/)
})

test('an item with no kind or source of its own is still said', () => {
  const [c] = chipsOf([item('nod_e1', [flag('secret')], { kind: undefined, source: undefined })])
  assert.match(c.title, /^item · http\.fetch https:\/\/example\.test\/tides · 92% · act\n/)
})

test('each label is its own chip, in the daemon’s order, and a cleared one has none', () => {
  const chips = chipsOf([
    item('nod_e1', [flag('secret', { removed: 'owner cli' }), flag('personal')]),
    item('nod_e2', [flag('injection'), flag('confidential')]),
    item('nod_e3', [flag('injection', { removed: 'owner cockpit' })]),
  ])
  assert.deepEqual(chips.map((c) => [c.node, c.flag]), [['nod_e1', 'personal'], ['nod_e2', 'injection'], ['nod_e2', 'confidential']])
})

test('injection is the warning tone, the others the dim one', () => {
  const chips = chipsOf([item('nod_e1', [flag('injection'), flag('secret'), flag('confidential'), flag('personal')])])
  assert.deepEqual(chips.map((c) => c.tone), ['wait', 'idle', 'idle', 'idle'])
  assert.equal(toneOf('a_new_flag'), 'idle')
})

test('a flag the table lacks still draws a chip, with no claim about what it means', () => {
  const [c] = chipsOf([item('nod_e1', [flag('a_new_flag')])])
  assert.equal(c.text, '⚑ a_new_flag')
  assert.ok(!c.title.includes('It '))
})

test('no label is said to mark or hold anything but its item', () => {
  assert.deepEqual(Object.keys(FLAG_SAYS), ['injection', 'secret', 'confidential', 'personal'])
  for (const says of Object.values(FLAG_SAYS)) assert.doesNotMatch(says, /session|conversation|private|sensitive/)
})

test('Clear calls content.clear with the item and the flag, and asks first', () => {
  const [c] = chipsOf([item('nod_e1', [flag('injection')], { kind: 'tool_result' })])
  assert.deepEqual(c.clear, { method: 'content.clear', params: { node: 'nod_e1', flag: 'injection' }, ask: askOf('injection', 'tool_result', 'content.v5') })
  assert.equal(c.clear?.ask, 'Clear the injection label from this tool result? It says the check was wrong, and the check learns from it. Theseus may then recall the item again.')
  assert.equal(askOf('secret', undefined, 'content.v5'), 'Clear the secret label from this item? It says the check was wrong, and the check learns from it.')
  // A label no model raised names no judgment, so its clearing teaches nothing.
  assert.equal(askOf('secret', 'operator_message', 'deterministic'), 'Clear the secret label from this operator message? It says the check was wrong.')
})

test('a long row folds to every injection and the newest of the rest, in order', () => {
  const few = chipsOf(Array.from({ length: CHIPS_SHOWN }, (_, i) => item(`nod_${i}`, [flag('personal')])))
  assert.deepEqual(chipsShown(few), few)
  const many = chipsOf([item('nod_old', [flag('injection')]), ...Array.from({ length: 20 }, (_, i) => item(`nod_${i}`, [flag('personal')]))])
  const shown = chipsShown(many)
  assert.equal(shown.length, CHIPS_SHOWN)
  assert.deepEqual(shown.map((c) => c.node), ['nod_old', ...Array.from({ length: CHIPS_SHOWN - 1 }, (_, i) => `nod_${20 - CHIPS_SHOWN + 1 + i}`)])
  const loud = chipsOf(Array.from({ length: 12 }, (_, i) => item(`nod_${i}`, [flag('injection'), flag('personal')])))
  assert.deepEqual(chipsShown(loud).map((c) => c.flag), Array(12).fill('injection'), 'no injection is folded away')
})

test('the deck’s row, the transcript and the turn inspector draw the labels from the one list', () => {
  const c = read('components/ItemLabels.tsx')
  assert.match(c, /useRpc<ContentListResult>\('content\.list', \{ session_id: sessionId \}/)
  assert.match(c, /chipsOf\(data\.items\)/)
  // Clear asks before it calls.
  assert.match(c, /if \(!window\.confirm\(c\.clear\.ask\)\) return[\s\S]*call<ContentCleared>\(c\.clear\.method, c\.clear\.params\)/)
  assert.match(read('views/SessionDeck.tsx'), /<LabelledItems session=\{s\.session_id\} \/>/)
  const t = read('components/Transcript.tsx')
  assert.match(t, /<LabelsOf session=\{sessionId\}>/)
  assert.equal(t.match(/<ItemLabels nodes=/g)?.length, 3, 'a message, a reply and a call')
  assert.equal(t.match(/data-item=/g)?.length, 3, 'each of them is what a chip of the deck leads to')
  const i = read('views/TurnInspect.tsx')
  assert.match(i, /<LabelsOf session=\{id\}>/)
  assert.match(i, /<ItemLabels nodes=\{\[c\.call_node, c\.result_node\]\} \/>/)
})

test('an old reply’s link to take a label off a conversation lands on the conversation', () => {
  const main = read('main.tsx')
  assert.match(main, /path: 'session\/:id\/unlabel\/:flag', element: <ToSession \/>/)
  assert.match(main, /<Navigate to=\{`\/session\/\$\{encodeURIComponent\(id\)\}`\} replace \/>/)
  assert.ok(!existsSync(new URL('../src/views/Unlabel.tsx', import.meta.url)))
})

test('the Boundaries page still reads the rows of the labels a conversation once carried', () => {
  assert.match(read('views/Boundaries.tsx'), /'content\.labelled', 'content\.removed'/)
})
