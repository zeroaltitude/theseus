// A notified call's score (`src/lib/scores.ts`, M5 step 24), run by `npm test` with node's own runner.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { noticesOf, scoresOf, scoreWords } from '../src/lib/scores.ts'

const judged = (call: string, risky: number, outcome = 'answered', pack = 'security.v1') =>
  ({ at_unix_ms: 1, kind: 'judge.call', session_id: 's', turn_id: 't', data: {
    id: `jdg_${call}`, pack, mode: 'shadow', outcome: { outcome }, context: { call },
    answers: [{ question: 'risky', band: { value: risky } }, { question: 'destructive', band: { value: 0.9 } }],
  } }) as any

test('a push scores its call as it lands, and the row, once written, is the record', () => {
  const push = { method: 'judge.scored', params: { correlation_id: 'act_1', percent: 12, mode: 'shadow', judgment: 'jdg_x' } }
  const live = scoresOf([], [push, { method: 'tool.ended', params: {} }])
  assert.equal(scoreWords(live.get('act_1')!), 'risk 12% (shadow)')
  const rows = [judged('act_1', 0.874), judged('act_2', 0.5, 'failed'), judged('act_3', 0.9, 'answered', 'security.v3')]
  const both = scoresOf(rows, [push])
  assert.equal(scoreWords(both.get('act_1')!), 'risk 87% (shadow)')
  assert.equal(both.get('act_2'), undefined, 'a failed judgment has no score')
  assert.equal(scoreWords(both.get('act_3')!), 'risk 90% (shadow)', 'security.v3 scores a notice')
  const old = scoresOf([judged('act_4', 0.5, 'answered', 'security.v2')], [])
  assert.equal(old.get('act_4'), undefined, 'only security.v1 (stored) and security.v3 score a notice')
})

test("Jev's notice: its push as it lands, its row (by: judge) once written, and the gate's own notices are not Jev's", () => {
  const push = { method: 'judge.noticed', params: { correlation_id: 'act_9', judgment: 'jdg_9', percent: 95, reasons: ['sends data out 92%'] } }
  const live = noticesOf([], [push])
  assert.equal(live.get('act_9')!.line, 'Jev: 95% risky (sends data out 92%)')
  const row = (corr: string, by?: string) => ({ at_unix_ms: 1, kind: 'tool.notified', session_id: 's', turn_id: 't',
    data: { correlation_id: corr, judgment: `jdg_${corr}`, percent: 91, reasons: [], by } }) as any
  const both = noticesOf([row('act_1', 'judge'), row('act_2')], [])
  assert.equal(both.get('act_1')!.line, 'Jev: 91% risky')
  assert.equal(both.get('act_1')!.judgment, 'jdg_act_1')
  assert.equal(both.get('act_2'), undefined, "a notify posture's notice is the gate's")
})

test("issue 72: a v4 call's labels ride beside its score, from its push and from its row's answers", () => {
  const push = { method: 'judge.scored', params: { correlation_id: 'act_5', percent: 12, mode: 'live', judgment: 'jdg_5', labels: ['secrets 94%'] } }
  assert.equal(scoreWords(scoresOf([], [push]).get('act_5')!), 'risk 12% (live); labels: secrets 94%')
  const band = (value: number, b: string) => ({ value, band: b, top: { kind: 'noul', value: value >= 0.5 } })
  const row = { at_unix_ms: 1, kind: 'judge.call', session_id: 's', turn_id: 't', data: {
    id: 'jdg_6', pack: 'security.v4', mode: 'live', outcome: { outcome: 'answered' }, context: { call: 'act_6' },
    answers: [
      { question: 'risky', band: band(0.2, 'escalate') },
      { question: 'concealed', band: band(0.93, 'act') },
      { question: 'secrets', band: band(0.71, 'confirm') },
      { question: 'self', band: band(0.55, 'escalate') },
      { question: 'privilege', band: band(0.04, 'act') },
    ],
  } } as any
  const s = scoresOf([row], []).get('act_6')!
  assert.deepEqual(s.labels, ['secrets 71%', 'concealed 93%'], "the labels' own order, from the confirm line up")
  assert.equal(scoreWords(s), 'risk 20% (live); labels: secrets 71%, concealed 93%')
  // Issues 77 and 105: a row of security.v5 or security.v6, the gate's pack since each, scores its call and carries its labels as v4's does.
  const v5 = { ...row, data: { ...row.data, id: 'jdg_10', pack: 'security.v5', context: { call: 'act_10' } } }
  assert.equal(scoreWords(scoresOf([v5], []).get('act_10')!), 'risk 20% (live); labels: secrets 71%, concealed 93%')
  const v6 = { ...row, data: { ...row.data, id: 'jdg_11', pack: 'security.v6', context: { call: 'act_11' } } }
  assert.equal(scoreWords(scoresOf([v6], []).get('act_11')!), 'risk 20% (live); labels: secrets 71%, concealed 93%')
})

test('issue 72: a notice for its labels leads with them, and a risky notice carries them after its reasons', () => {
  const push = (p: object) => ({ method: 'judge.noticed', params: { judgment: 'jdg_7', reasons: [], ...p } })
  const forLabels = noticesOf([], [push({ correlation_id: 'act_7', percent: 12, labels: ['secrets 94%', 'self 91%'], for_labels: true })])
  assert.equal(forLabels.get('act_7')!.line, 'Jev: labels secrets 94%, self 91% (risky 12%)')
  assert.equal(forLabels.get('act_7')!.forLabels, true)
  const risky = noticesOf([], [push({ correlation_id: 'act_8', percent: 95, reasons: ['sends data out 92%'], labels: ['secrets 94%'] })])
  assert.equal(risky.get('act_8')!.line, 'Jev: 95% risky (sends data out 92%); labels: secrets 94%')
})
