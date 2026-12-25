import { test } from 'node:test'
import assert from 'node:assert/strict'
import type { OntologyPersonProposals } from '@protocol'
import { answerCall, answerMethod, confirmWords, undoWords } from '../src/lib/proposalActions.ts'

const person = { key: 'p:sable', name: 'Sable Thorn', judgments: ['jdg_3', 'jdg_4'] } as unknown as OntologyPersonProposals

test('a reject sends reject_all with the judgments, a never sends ontology.proposal.never', () => {
  assert.equal(answerMethod('reject'), 'ontology.proposal.reject_all')
  assert.equal(answerMethod('never'), 'ontology.proposal.never')
  assert.deepEqual(answerCall('reject', ['jdg_1']), ['ontology.proposal.reject_all', { judgments: ['jdg_1'] }])
  assert.deepEqual(answerCall('never', ['jdg_3', 'jdg_4']), ['ontology.proposal.never', { judgments: ['jdg_3', 'jdg_4'] }])
})

test('the confirm words name the rows and say what a never keeps', () => {
  const never = confirmWords('never', [person])
  assert.match(never, /2 proposals/)
  assert.match(never, /Sable Thorn/)
  assert.match(never, /Undo it under nevers/)
  const reject = confirmWords('reject', [person])
  assert.match(reject, /^Reject 2 proposals \(Sable Thorn\)/)
  assert.match(reject, /may propose them again/)
})

test('an undo names the never it takes back', () => {
  assert.match(undoWords({ key: 'person:sable thorn', kind: 'person', name: 'Sable Thorn', who: 'owner', at_ms: 1 }), /Undo the never on person “Sable Thorn”/)
})
