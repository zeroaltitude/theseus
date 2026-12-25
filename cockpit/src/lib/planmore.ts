// What a task has beside its words and its date (GitHub issue 157): priority, a start, notes, links, what it waits for; as
// the edit form holds it and as an act sends it. Pure: test/planmore.test.ts.
import type { PlanAct, PlanLink, PlanMore, Priority, TaskRecord } from '../protocol.gen/index.ts'
import { dateField, helpAct, isEnded } from './plans.ts'

/** The three steps, in the order they are drawn, as he reads them. */
export const PRIORITY_WORD: Readonly<Record<Priority, string>> = { first: 'First', normal: 'Normal', later: 'Later' }
/** What a press in the sheet for when sends: where Theseus begins then, its start, if it has one beside its date, else its date; of
 *  his own, when he is reminded: a time, `due` for its own date, or `keep` for not at all. */
export const whenAct = (id: string, begins: boolean, starts: boolean, at: string): PlanAct => (begins ? { do: 'edit', id, patch: starts ? { start: at } : { due: at } } : at === 'keep' ? helpAct(id, 'keep') : helpAct(id, 'remind', at))

export const PRIORITIES = Object.keys(PRIORITY_WORD) as Priority[]

export interface MoreDraft { priority: Priority | ''; start: string; notes: string; /** a line each: a name, then the address */ links: string; waits: readonly string[] }

export const moreDraftOf = (m: PlanMore | undefined, deps: readonly string[] = []): MoreDraft => ({
  priority: m?.priority ?? '', start: dateField(m?.start_at_ms), notes: m?.notes ?? '', links: linkLines(m?.links ?? []), waits: deps,
})

/** Each link on a line of its own, as it is typed: `Chart of the reef https://…`. */
export const linkLines = (l: readonly PlanLink[]): string => l.map((x) => (x.title ? `${x.title} ${x.url}` : x.url)).join('\n')

/** The links of what was typed: the last word of a line is the address, what stands before it is its name. */
export function linksOf(text: string): PlanLink[] {
  return text.split('\n').map((l) => l.trim()).filter(Boolean).map((l) => {
    const at = l.search(/\S+$/)
    const title = l.slice(0, at).trim()
    return { url: l.slice(at), ...(title ? { title } : {}) }
  })
}
/** A line that is no whole web address, to be said before it is sent; null for none. */
export const badLink = (text: string): string | null => linksOf(text).find((l) => !/^https?:\/\/\S+\.\S+|^https?:\/\/localhost/.test(l.url))?.url ?? null

type Patch = Extract<PlanAct, { do: 'edit' }>['patch']
/** What was changed, and nothing else: a field that was left alone is not sent, one that was emptied is cleared. */
export function morePatchOf(was: MoreDraft, d: MoreDraft): Patch {
  const p: Patch = {}
  if (d.priority !== was.priority) p.priority = d.priority || 'none'
  if (d.start !== was.start) p.start = d.start || 'none'
  if (d.notes.trim() !== was.notes.trim()) p.notes = d.notes.trim()
  if (JSON.stringify(linksOf(d.links)) !== JSON.stringify(linksOf(was.links))) p.links = linksOf(d.links)
  if (d.waits.join() !== was.waits.join()) p.waits_for = [...d.waits]
  return p
}

/** What a task can wait for: open tasks that words find, not itself, not what it is part of or has in it, and not what waits
 *  for it already. */
export function waitTargets(r: Pick<TaskRecord, 'id'>, records: readonly TaskRecord[], words: string, chosen: readonly string[]): TaskRecord[] {
  const by = new Map(records.map((x) => [x.id, x]))
  const over = (x: TaskRecord, id: string) => { for (let at = x.parent, i = 0; at && i < 64; at = by.get(at)?.parent, i++) if (at === id) return true; return false }
  const me = by.get(r.id)
  const waits = (x: TaskRecord, seen = new Set<string>()): boolean => x.deps.some((d) => d === r.id || (!seen.has(d) && (seen.add(d), !!by.get(d) && waits(by.get(d)!, seen))))
  const w = words.trim().toLowerCase().split(/\s+/).filter(Boolean)
  return records.filter((x) => !x.session && (x.kind ?? 'item') === 'item' && !isEnded(x) && x.id !== r.id && !chosen.includes(x.id)
    && !over(x, r.id) && !(me && over(me, x.id)) && !waits(x) && w.every((q) => x.title.toLowerCase().includes(q)))
}
