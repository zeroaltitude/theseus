// DEFCON in the cockpit (issue 87, slice 4; `src/lib/defcon.ts`), run by `npm test`: the Policy view's Acknowledge is
// bound to exactly the hard signals it listed, soft ones are never pressed for, and every DEFCON warning leads to it.
// Invented statuses.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { DEFCON_HREF, ackAsk, ackParams, defconTitle, hardListed, signalLine, signalsListed } from '../src/lib/defcon.ts'

type D = Record<string, any>
const sig = (id: string, hard: boolean, at_ms: number, over: D = {}): any => ({
  id, kind: id.split('@')[0], hard, at_ms, row: 'signing.refused', what: 'something asked the signing door for the key', ...over,
})
const status = (open: any[], over: D = {}): any => ({
  level: 2, name: 'Guarded', floor: 2, meaning: "the code's reading: the signing key was asked for.", risks: [], reading: 'the floor',
  hard: open.filter((s) => s.hard).length, soft: open.filter((s) => !s.hard).length, open, history: [], ...over,
})

test('the press names exactly the hard signals listed, and never a soft one', () => {
  const a = sig('signing_refused@10', true, 10)
  const b = sig('card_from_job@20', true, 20)
  const soft = sig('injection@15', false, 15)
  assert.deepEqual(ackParams([b, soft, a]), { signals: ['card_from_job@20', 'signing_refused@10'], all: false })
  assert.deepEqual(ackParams([a]), { signals: ['signing_refused@10'], all: false })
  assert.equal(ackParams([soft]), null, 'nothing hard listed: no press')
  assert.equal(ackParams([]), null)
  // `all` is never sent: a press bound to a list never clears a signal it was not shown.
  assert.equal(ackParams([a, b])!.all, false)
  assert.equal(ackParams([a, b])!.before_ms, undefined)
})

test('the lists: hard ones to acknowledge, oldest first; every one, hard first', () => {
  const st = status([sig('injection@15', false, 15), sig('signing_refused@30', true, 30), sig('card_from_job@20', true, 20)])
  assert.deepEqual(hardListed(st).map((s) => s.id), ['card_from_job@20', 'signing_refused@30'])
  assert.deepEqual(signalsListed(st).map((s) => s.id), ['signing_refused@30', 'card_from_job@20', 'injection@15'])
  assert.deepEqual(hardListed(undefined), [])
  assert.deepEqual(signalsListed(null), [])
})

test('the words say what the press clears, and that it closes nothing', () => {
  const a = sig('signing_refused@10', true, 10)
  assert.match(ackAsk([a]), /the hard signal "something asked the signing door for the key"/)
  assert.match(ackAsk([a, sig('card_from_job@20', true, 20)]), /these 2 hard signals/)
  assert.match(ackAsk([a]), /locks and unlocks nothing/)
  assert.equal(signalLine(a), 'hard · something asked the signing door for the key (signing.refused)')
  assert.equal(defconTitle(status([a, sig('injection@15', false, 15)])), 'DEFCON 2 (Guarded) · 1 hard · 1 soft')
  assert.equal(defconTitle(status([], { level: 4, name: 'normal' })), 'DEFCON 4 (normal)')
  assert.equal(defconTitle(undefined), 'DEFCON')
  // Issue 109: a soft signal past the count's 72 hours is still listed, as old.
  assert.equal(signalLine(sig('aws_runaway@3', false, 3, { old: true, row: 'aws.runaway', what: 'spend ran away' })), 'soft (old) · spend ran away (aws.runaway)')
  assert.equal(signalLine(sig('aws_runaway@4', false, 4, { row: 'aws.runaway', what: 'spend ran away' })), 'soft · spend ran away (aws.runaway)')
})

test('the Policy view lists the signals with the Acknowledge, and every warning leads to it', () => {
  assert.equal(DEFCON_HREF, '/policy#defcon')
  const policy = readFileSync(new URL('../src/views/Policy.tsx', import.meta.url), 'utf8')
  assert.match(policy, /useRpc<DefconStatus>\('defcon\.status'/)
  assert.match(policy, /run\(key, 'defcon\.ack', params, ackAsk\(these\)\)/, 'the press is defcon.ack, confirmed first')
  assert.match(policy, /id="defcon"/)
  for (const f of ['../src/components/Heartbeat.tsx', '../src/simple/Ops.tsx']) {
    const src = readFileSync(new URL(f, import.meta.url), 'utf8')
    assert.match(src, /<Link to=\{DEFCON_HREF\} data-testid="defcon-warning"/, `${f}: the warning opens the signals`)
  }
})
