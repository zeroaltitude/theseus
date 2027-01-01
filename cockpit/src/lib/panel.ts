// A panel of tasks as one group (issue 156): `theseus_protocol::work::panel`, mirrored. A role is named first, a panel is
// grouped by its id and never by its title, a role's rounds are one row with the newest on top, and a group folds only
// when the panel ended and nothing in it waits for the owner or works. Both sides are tested on
// `crates/theseus-protocol/tests/fixtures/panel_groups.json`. Pure: test/panel.test.ts.
import type { PanelPart, Shelf, TaskCard, WorkView } from '@protocol'
import { usd } from './figures.ts'

export const MARK = '⧉'
/** A title where the sign is only between two words: not every font has it. */
export const plainTitle = (t: string): string => t.replaceAll(` ${MARK} `, ' · ')

/** What the rule reads of a task: a work view, or a page's own row of one the board no longer holds. */
export interface PanelTask {
  id: string
  title: string
  panel?: PanelPart
  /** The state's word (`running`, `done`), an execution's (`complete`) included. */
  state?: string
  /** It waits for the owner: a question, or a failure not dismissed. */
  needs: boolean
  works: boolean
  paused?: boolean
  spentUsd?: number
  startedMs?: number
  position?: number
  /** A finished task's card: what came of it, and what a review made it change. */
  card?: TaskCard
  /** It failed and still asks for him: what `execution.dismiss` with the panel's id dismisses as one. */
  failed?: boolean
}

/** One round in a line: what each review said of the work, and what a later round changed because of it. */
export interface Round { round: number; /** every review of it passed; absent while none is counted */ passed?: boolean; words: string }

/** `✓ round 2 · Writer changed: the set is written first · Reviewer passed it`. */
export const roundLine = (r: Round): string => `${r.passed === undefined ? '·' : r.passed ? '✓' : '✗'} round ${r.round} · ${r.words}`

/** The rounds of a panel's tasks, the first one first (`theseus_protocol::work::panel::rounds_told`). A review speaks once
 *  the panel has counted it; a role that ran again says what the review made it change by its own report's words, and where
 *  its report does not say so, what came of it. */
export function roundsTold(tasks: readonly PanelTask[]): Round[] {
  const by = new Map<number, PanelTask[]>()
  for (const t of tasks) if (t.panel) { const n = Math.max(1, t.panel.round); by.set(n, [...(by.get(n) ?? []), t]) }
  return [...by.entries()].sort(([a], [b]) => a - b).flatMap(([round, all]) => {
    const verdicts = all.filter((t) => t.panel!.check_of !== undefined && t.panel!.passed !== undefined).map((t) => t.panel!.passed!)
    const words = all.flatMap((t) => {
      const p = t.panel!
      const who = roleName(p.role)
      if (p.check_of !== undefined) return p.passed === undefined ? [] : [`${who} ${p.passed ? 'passed it' : 'did not pass it'}${p.finding ? `: ${p.finding}` : ''}`]
      if (round <= 1 || !t.card) return []
      return [t.card.after_review ? `${who} changed: ${t.card.after_review}` : `${who}: ${t.card.outcome}`]
    })
    return words.length ? [{ round, passed: verdicts.length ? verdicts.every(Boolean) : undefined, words: words.join(' · ') }] : []
  })
}

const upper = (s: string) => s.charAt(0).toUpperCase() + s.slice(1)
export const roleName = (role: string): string => upper(role.trim())
/** `Architect`, and from the second round on `Writer · round 2`. */
export const lead = (role: string, round: number): string => (round <= 1 ? roleName(role) : `${roleName(role)} · round ${round}`)

/** The panel, role and round a title names, in today's form or the one from before issue 156. */
export function roleOf(title: string): { panel: string; role: string; round: number } | null {
  const t = title.trim()
  const old = t.startsWith(MARK) ? /^(.+) · (\S+) · round (\d+)$/.exec(t.slice(MARK.length).trimStart()) : null
  if (old) return { panel: old[1].trim(), role: old[2], round: Number(old[3]) }
  if (t.startsWith(MARK)) return null
  const now = /^(\S+?)(?: · round (\d+))? ⧉ (.+)$/.exec(t)
  return now ? { role: now[1], round: now[2] ? Number(now[2]) : 1, panel: now[3].trim() } : null
}

/** What leads a row, a card or a tab, and the panel's name that may follow it. */
export function named(v: { title: string; panel?: PanelPart }): { lead: string; panel?: string } {
  if (v.panel) return { lead: lead(v.panel.role, v.panel.round), panel: v.panel.title }
  const r = roleOf(v.title)
  return r ? { lead: lead(r.role, r.round), panel: r.panel } : { lead: v.title }
}
/** The name on one line, where no heading stands above it. */
export const fullName = (v: { title: string; panel?: PanelPart }): string => { const n = named(v); return n.panel ? `${n.lead} ${MARK} ${n.panel}` : n.lead }

export type GroupState = 'needs_you' | 'working' | 'waiting' | 'ended'
export interface RoleRow<T> { role: string; newest: T; earlier: T[]; /** The earlier rounds that stay in sight: something in them waits for the owner, works or is paused. */ inSight: T[] }
export interface PanelGroup<T> {
  id: string
  title: string
  round: number
  rounds: number
  state: GroupState
  roles: RoleRow<T>[]
  spentUsd: number
  ended?: string
  waits: string[]
  works: string[]
  /** The failures in it and under it that he has not dismissed. */
  failed: number
}

/** May it close to its heading alone? */
export const folds = (g: { state: GroupState }): boolean => g.state === 'ended'
/** Where a panel is listed, as one (issue 166): the protocol's `Group::shelf`, from where the daemon lists its tasks. */
export function shelfOfPanel<T>(g: PanelGroup<T>, shelfOf: (t: T) => Shelf | undefined): Shelf | undefined {
  const has = (s: Shelf) => tasksOf(g).some((t) => shelfOf(t) === s)
  if (g.waits.length || has('needs_you')) return 'needs_you'
  if (has('paused')) return 'paused'
  if (has('agents')) return 'agents'
  if (!folds(g)) return 'in_flight'
  return (['failed', 'dismissed', 'dropped', 'done'] as const).find(has)
}
export const tasksOf = <T>(g: PanelGroup<T>): T[] => g.roles.flatMap((r) => [r.newest, ...r.earlier])

/** `round 1 of 2 · Writer works`, `ended: every check passed in round 2`. */
export function standing<T>(g: PanelGroup<T>): string {
  const round = `round ${g.round} of ${g.rounds}`
  const end = g.ended ? `ended: ${g.ended}` : undefined
  switch (g.state) {
    case 'needs_you': return `${end ?? round} · ${g.waits.join(', ')} needs you`
    case 'ended': return end ?? 'ended'
    case 'working': return `${round} · ${g.works.join(', ')}`
    case 'waiting': return `${round} · waiting for the conversation to go on`
  }
}
export const heading = <T>(g: PanelGroup<T>): string => `${MARK} ${g.title} · ${standing(g)} · ${usd(g.spentUsd)}`

/** What something under a panel's task makes of it, by that task's id: it waits, it works, and the failures below it. */
export interface Under { waits: ReadonlySet<string>; works: ReadonlySet<string>; failures: ReadonlyMap<string, ReadonlySet<string>> }

/** The panels among `all`, those that wait for the owner first, then the newest. `under` names the panel tasks that
 *  something below them (a task a role started) makes wait or work: `heldBy`. Give it every task the page holds, not a
 *  filtered list. */
export function panelGroups<T extends PanelTask>(all: readonly T[], under: Under = { waits: new Set(), works: new Set(), failures: new Map() }): PanelGroup<T>[] {
  const by = new Map<string, T[]>()
  for (const t of all) if (t.panel) by.set(t.panel.id, [...(by.get(t.panel.id) ?? []), t])
  const out: Array<{ at: number; g: PanelGroup<T> }> = []
  for (const list of [...by.keys()].sort().map((k) => by.get(k)!)) {
    const p = (t: T) => t.panel!
    list.sort((a, b) => p(a).order - p(b).order || p(b).round - p(a).round || (b.startedMs ?? 0) - (a.startedMs ?? 0))
    // What the panel is in is its newest word: a view sent before its last step says less.
    const told = p(list.reduce((a, b) => {
      const d = Number(!!p(b).ended) - Number(!!p(a).ended) || p(b).at_round - p(a).at_round || (b.position ?? 0) - (a.position ?? 0)
      return d >= 0 ? b : a
    }))
    const waits: string[] = []
    const works: string[] = []
    const roles: RoleRow<T>[] = []
    for (const t of list) {
      const waiting = t.needs || under.waits.has(t.id)
      const working = t.works || under.works.has(t.id)
      if (waiting) waits.push(named(t).lead)
      else if (working) works.push(`${named(t).lead} ${t.paused ? 'is paused' : 'works'}`)
      const last = roles[roles.length - 1]
      if (last && last.role === p(t).role) { last.earlier.push(t); if (waiting || working) last.inSight.push(t) } else roles.push({ role: p(t).role, newest: t, earlier: [], inSight: [] })
    }
    const state: GroupState = waits.length ? 'needs_you' : works.length ? 'working' : told.ended ? 'ended' : 'waiting'
    out.push({
      at: Math.max(...list.map((t) => t.startedMs ?? 0)),
      g: { id: told.id, title: told.title, round: told.at_round, rounds: told.rounds, state, roles, spentUsd: list.reduce((n, t) => n + (t.spentUsd ?? 0), 0), ended: told.ended, waits, works,
        failed: new Set(list.flatMap((t) => [...(t.failed ? [t.id] : []), ...(under.failures.get(t.id) ?? [])])).size },
    })
  }
  return out.sort((a, b) => Number(a.g.state !== 'needs_you') - Number(b.g.state !== 'needs_you') || b.at - a.at).map((x) => x.g)
}

/** `theseus_protocol::is_failure`, mirrored: it failed, or ended blocked or out of its budget, and he has not dismissed it. */
const isFailure = (v: WorkView): boolean => !v.dismissed && !v.question && (v.kind === 'task' || v.kind === 'conversation')
  && (v.state === 'failed' || (v.state === 'needs_you' && ['blocked', 'budget_exhausted'].includes(v.report?.outcome ?? '')))

const WORKING = ['queued', 'running', 'waiting', 'unknown']
/** A work view as the rule reads it. */
export const ofView = (v: WorkView): PanelTask & { view: WorkView } => ({
  id: v.id, title: v.title, panel: v.kind === 'task' ? v.panel : undefined, state: v.state, needs: v.attention.level === 'needs_you' && !v.dismissed,
  works: v.kind === 'task' && WORKING.includes(v.state), paused: v.paused, spentUsd: v.cost?.spent_usd, startedMs: v.started_at_ms, position: v.position, card: v.card, failed: isFailure(v), view: v,
})

/** The panel tasks something under them makes wait for the owner, or work, by id: a question a role's own task asks is
 *  that role's to show, however its panel is folded. */
export function heldBy(views: readonly WorkView[]): Under {
  const by = new Map<string, WorkView>()
  for (const v of views) { by.set(v.id, v); if ((v.kind === 'task' || v.kind === 'conversation') && v.session_id) by.set(v.session_id, v) }
  const out = { waits: new Set<string>(), works: new Set<string>(), failures: new Map<string, Set<string>>() }
  for (const v of views) {
    const t = ofView(v)
    if (!t.needs && !t.works && !t.failed) continue
    let at: WorkView | undefined = v
    for (let i = 0; at && i < 32; i++) {
      if (at.panel) {
        if (t.needs) out.waits.add(at.id)
        else if (t.works) out.works.add(at.id)
        if (t.failed) out.failures.set(at.id, (out.failures.get(at.id) ?? new Set()).add(v.id))
      }
      at = at.parent ? by.get(at.parent) : undefined
    }
  }
  return out
}

/** The groups of the board's views alone. */
export const groupsOfViews = (views: readonly WorkView[]): PanelGroup<PanelTask & { view: WorkView }>[] => panelGroups(views.map(ofView), heldBy(views))
