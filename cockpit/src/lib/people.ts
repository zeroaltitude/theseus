// People in the ontology (theseus-wy7y): the pulldowns' groups (topics and people, each searchable by name, id and a
// person's handles), a person's line; a proposed person's row (theseus-fvyx), its words
// and its one accept or reject. Pure, with no import but the protocol's types, so
// `node --test` runs its test (`cockpit/test/people.test.ts`) as it is.
import type {
  OntologyCategory, OntologyPersonProposals, OntologyProposalAcceptAllParams, OntologyProposalRejectAllParams,
} from '@protocol'

/** The kinds a session may be added to by hand, in the order the pulldowns show them, with each group's label. */
export const ADDABLE: readonly { kind: string; label: string }[] = [
  { kind: 'topic', label: 'topics' },
  { kind: 'person', label: 'people' },
]

export interface Group { kind: string; label: string; items: OntologyCategory[] }

/** Whether a category answers a search: its name, its id, or one of a person's handles holds the words, in any case.
 *  An empty search answers every one. */
export function matches(c: OntologyCategory, q: string): boolean {
  const words = q.trim().toLowerCase()
  if (!words) return true
  const hay = [c.name, c.id, ...(c.handles ?? [])].join(' ').toLowerCase()
  return words.split(/\s+/).every((w) => hay.includes(w))
}

/** The pulldown's groups: each addable kind's categories that `q` answers and the session does not hold (`held`, by
 *  id), by name; an empty group is left out. */
export function pulldownGroups(categories: readonly OntologyCategory[], held: ReadonlySet<string>, q = ''): Group[] {
  return ADDABLE.map(({ kind, label }) => ({
    kind,
    label,
    items: categories
      .filter((c) => c.kind === kind && !held.has(c.id) && matches(c, q))
      .sort((a, b) => a.name.localeCompare(b.name) || a.id.localeCompare(b.id)),
  })).filter((g) => g.items.length > 0)
}

/** A person's handles as a line, the display names last: `slack:U01 · discord:42 · aka Marlo, M.`. */
export function handlesLine(c: OntologyCategory): string {
  const hs = c.handles ?? []
  const ids = hs.filter((h) => !h.startsWith('name:'))
  const names = hs.filter((h) => h.startsWith('name:')).map((h) => h.slice(5)).filter((n) => n !== c.name)
  return [...ids, ...(names.length ? [`aka ${names.join(', ')}`] : [])].join(' · ')
}

/** The people, by sessions held then name: the people panel's order. */
export function peopleOf(categories: readonly OntologyCategory[], q = ''): OntologyCategory[] {
  return categories
    .filter((c) => c.kind === 'person' && matches(c, q))
    .sort((a, b) => (b.members ?? 0) - (a.members ?? 0) || a.name.localeCompare(b.name) || a.id.localeCompare(b.id))
}

/** A score's range in words: `0.62` or `0.62–0.95`. */
const rangeOf = (lo: number, hi: number): string => (lo === hi ? hi.toFixed(2) : `${lo.toFixed(2)}–${hi.toFixed(2)}`)

/** A proposed person's row in words: what was judged (a person, set by code), new or matched, its sessions and
 *  proposals, their confidence range and bands, and the real-person score (issue 117). */
export function rowMeta(g: OntologyPersonProposals): string {
  const n = g.judgments.length
  const real = g.real_min !== undefined && g.real_max !== undefined ? `real ${rangeOf(g.real_min, g.real_max)}` : null
  return [
    g.kind || 'person',
    g.new ? 'new' : `matched ${g.key}`,
    `${g.sessions} conversation${g.sessions === 1 ? '' : 's'}`,
    `${n} proposal${n === 1 ? '' : 's'}`,
    `${rangeOf(g.confidence_min, g.confidence_max)} ${g.bands.join('/')}`,
    ...(real ? [real] : []),
  ].join(' · ')
}

/** The first names a row holds, as the question its accept answers: `with “Marlo” as Marlo Quill?`; or, for an
 *  ambiguous first name, the people it may be. Empty when neither. */
export function rowAsk(g: OntologyPersonProposals): string {
  if (g.ambiguous?.length) return `ambiguous: a word of ${g.ambiguous.join(', ')}; accept it alone, with --as`
  if (g.first_names?.length) return `with ${g.first_names.map((f) => `“${f}”`).join(', ')} as ${g.name}?`
  return ''
}

/** A row's one accept: every proposal of it, each new person's as the row's person. */
export const rowAccept = (g: OntologyPersonProposals): OntologyProposalAcceptAllParams =>
  ({ min_confidence: 0, judgments: [...g.judgments], as_person: g.as_person })

/** A row's one reject: every proposal of it. */
export const rowReject = (g: OntologyPersonProposals): OntologyProposalRejectAllParams => ({ judgments: [...g.judgments] })

/** Whether a row can be accepted in bulk: an ambiguous first name is accepted alone (`theseus ontology accept --person
 *  NAME --as PERSON`). */
export const rowBulkable = (g: OntologyPersonProposals) => !(g.ambiguous?.length)

/** The rows "select all" picks: each bulkable row whose best proposal reaches `min`, by key. */
export function selectRows(rows: readonly OntologyPersonProposals[], min = 0): string[] {
  return rows.filter((g) => rowBulkable(g) && g.confidence_max >= min).map((g) => g.key)
}

/** The `accept_all` calls that answer these picks, as few as the method allows: one call takes one `as_person`, so the
 *  rows with none go in one, and each row that names its person has its own (one judge_act and one ledger scan each,
 *  one frame each). The number of proposals each files rides along,
 *  for the panel's progress. */
export function acceptCalls(rows: readonly OntologyPersonProposals[]): { params: OntologyProposalAcceptAllParams; n: number }[] {
  const plain = rows.filter((g) => !g.as_person)
  const judgments = plain.flatMap((g) => g.judgments)
  return [
    ...(judgments.length ? [{ params: { min_confidence: 0, judgments }, n: judgments.length }] : []),
    ...rows.filter((g) => g.as_person).map((g) => ({ params: rowAccept(g), n: g.judgments.length })),
  ]
}

/** The one `reject_all` that answers these rows. */
export function rejectCalls(rows: readonly OntologyPersonProposals[]): { params: OntologyProposalRejectAllParams; n: number }[] {
  const judgments = rows.flatMap((g) => g.judgments)
  return judgments.length ? [{ params: { judgments }, n: judgments.length }] : []
}
