// The proposals panel's Reject and Never (theseus-648f8): which call each sends for a person's row, and the
// words that say what a Never does. Pure, with no import but the protocol's types, so
// `node --test` runs its test (`cockpit/test/proposalactions.test.ts`) as it is.
import type { OntologyNever, OntologyPersonProposals } from '@protocol'

export type Answer = 'reject' | 'never'

/** The method an answer to a set of proposals calls: a reject is `reject_all`, a never is `ontology.proposal.never`. */
export const answerMethod = (a: Answer) => (a === 'never' ? 'ontology.proposal.never' : 'ontology.proposal.reject_all')

/** The one call an answer sends for `judgments`, as `writeEach` takes it. */
export const answerCall = (a: Answer, judgments: readonly string[]): [string, unknown] => [answerMethod(a), { judgments: [...judgments] }]

/** The confirm text of an answer to rows, people by name. */
export function confirmWords(a: Answer, people: readonly OntologyPersonProposals[]): string {
  const n = people.reduce((s, g) => s + g.judgments.length, 0)
  const proposals = `${n} proposal${n === 1 ? '' : 's'}`
  const names = people.map((g) => g.name)
  const list = names.length > 6 ? `${names.slice(0, 6).join(', ')} and ${names.length - 6} more` : names.join(', ')
  if (a === 'reject') return `Reject ${proposals} (${list})?\n\nEach is labelled rejected; nothing else changes, and Jev may propose them again.`
  return `Never propose these again — ${proposals} (${list})?\n\nEach is rejected, and the person’s name is kept as a never. Undo it under nevers.`
}

/** The confirm text of one never in the list taken back. */
export const undoWords = (n: OntologyNever): string => `Undo the never on ${n.kind} “${n.name}”?\n\nIt may be proposed again.`

/** A never as a line: its kind and name, who kept it. */
export const neverLine = (n: OntologyNever): string => `${n.kind} · ${n.name}`
