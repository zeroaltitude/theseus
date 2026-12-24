// The stand-in's `project.act` (GitHub issue 157): enough of the daemon's rule to press the page's buttons on the made-up
// world and see what they do. The real one is `theseus_core::project::acts`, and is tested there.
import type { PlanAct, PlanActParams, PlanActResult, TaskRecord } from '../../src/protocol.gen/index.ts'
import type { Made } from './data.ts'
import { changeSaid, DROP, placeOf } from '../../src/lib/plans.ts'

const ENDED = new Set(['done', 'failed', 'abandoned'])

export function planned(w: Made, now: number): (p: Record<string, unknown>) => PlanActResult {
  let n = 0
  const undos = new Map<string, { records: TaskRecord[] }>()
  const get = (id: string): TaskRecord => { const r = w.records.find((x) => x.id === id || x.id.endsWith(id)); if (!r) throw Object.assign(new Error('none'), { words: 1 }); return r }
  const q = (l: readonly TaskRecord[]) => (l.length === 1 ? `“${l[0].title}”` : `${l.length} tasks`)
  const said = (l: readonly TaskRecord[], what: string) => changeSaid({ lines: [{ what, titles: l.map((r) => r.title), ids: l.map((r) => r.id) }] })
  const below = (id: string): TaskRecord[] => w.records.filter((r) => r.parent === id).flatMap((r) => [r, ...below(r.id)])
  const place = (to: string) => (to === 'inbox' ? 'tsk_inbox' : to)
  const words = (to: string) => { const p = placeOf(to, new Map(w.records.map((r) => [r.id, r]))); return p.words === 'Inbox' ? 'in the Inbox' : `in “${p.words}”` }
  const change = (r: TaskRecord, to: Partial<TaskRecord>) => { Object.assign(r, to, { version: r.version + 1, updated_at_ms: now }); return r }
  const run = (a: PlanAct, look: boolean): PlanActResult => {
    switch (a.do) {
      case 'done': case 'drop': { const l = a.ids.map(get); for (const r of l) change(r, { state: a.do === 'done' ? 'done' : 'abandoned' }); return { said: said(l, a.do === 'done' ? 'done' : DROP.past), changed: l } }
      case 'reopen': { const l = a.ids.map(get); for (const r of l) change(r, { state: 'accepted' }); return { said: said(l, 'open again'), changed: l } }
      case 'move': { const l = a.ids.map(get); for (const r of l) change(r, { parent: place(a.to) }); return { said: l.length === 1 ? `${q(l)} is ${words(place(a.to))} now.` : `${q(l)} are ${words(place(a.to))} now: ${l.map((r) => `“${r.title}”`).join(', ')}.`, changed: l } }
      case 'edit': { const r = get(a.id); const was = r.title; const { due, waits_for, ...rest } = a.patch; void waits_for; change(r, { ...rest, ...(due != null ? { due_at_ms: due === 'none' ? undefined : new Date(`${due}T12:00:00`).getTime() } : {}) }); return { said: was === r.title ? `“${was}” is changed.` : `“${was}” is called “${r.title}” now.`, changed: [r] } }
      case 'add': case 'new': {
        const id = `tsk_made${++n}`
        const r: TaskRecord = { id, version: 1, title: a.title, objective: a.objective ?? a.title, acceptance: a.acceptance ?? [], state: 'accepted', deps: [], owner: 'agent', origin: { session: 'ses_talk1', principal: 'operator' }, evidence: [], created_at_ms: now, updated_at_ms: now, ...(a.do === 'new' ? { kind: 'project' as const } : { parent: place(a.to), ...(a.milestone ? { kind: 'milestone' as const } : {}) }), ...(a.due ? { due_at_ms: new Date(`${a.due}T12:00:00`).getTime() } : {}) } as TaskRecord
        w.records.push(r)
        return { said: a.do === 'new' ? `The project “${r.title}” is made.` : `“${r.title}” is ${words(r.parent!).replace(/^in /, 'added to ')}.`, changed: [r] }
      }
      case 'seen': { for (const c of w.changes) if (a.changes[c.id] === c.acts) c.seen = true; return { said: 'Seen.', changed: [] } }
      case 'close': {
        const p = get(a.id)
        const open = below(p.id).filter((r) => !r.session && !ENDED.has(r.state))
        const name = (l: TaskRecord[]) => l.map((r) => ({ id: r.id, title: r.title }))
        const tasks = open.filter((r) => r.kind == null), stones = open.filter((r) => r.kind === 'milestone')
        const ends = { title: p.title, tasks: name(tasks), milestones: name(stones), review: !!p.review, reminders: stones.filter((r) => r.due_at_ms != null).length, seen: String(open.length) }
        if (look) return { said: '', changed: [], ends }
        for (const r of tasks) change(r, a.open === 'inbox' ? { parent: tasks.some((x) => x.id === r.parent) ? r.parent : 'tsk_inbox' } : { state: 'abandoned' })
        for (const r of stones) change(r, { state: 'abandoned' })
        change(p, { state: a.how === 'done' ? 'done' : 'abandoned' })
        return { said: `The project “${p.title}” is closed as ${a.how === 'done' ? 'done' : DROP.state}.${tasks.length ? ` Its ${tasks.length} open tasks ${a.open === 'inbox' ? 'are in the Inbox now' : DROP.past}.` : ''}`, changed: [p, ...open], ends }
      }
      case 'undo': {
        const told = w.changes.find((c) => `${c.id}:${c.acts}` === a.id)
        if (told) { told.undone = true; return { said: `Undone. As before: ${told.lines.flatMap((l) => l.titles).map((t) => `“${t}”`).join(', ')}.`, changed: told.lines.flatMap((l) => l.ids).map(get) } }
        const u = undos.get(a.id)
        if (!u) return { said: 'There is no such act to undo.', changed: [] }
        const back = u.records.filter((r) => JSON.stringify(r) !== JSON.stringify(w.records.find((x) => x.id === r.id)))
        w.records.splice(0, w.records.length, ...u.records)
        return { said: `Undone. As before: ${back.map((r) => `“${r.title}”`).join(', ')}.`, changed: back }
      }
    }
  }
  return (p) => {
    const { act, look } = p as unknown as PlanActParams
    const before = { records: structuredClone(w.records) }
    const r = run(act, !!look)
    if (look) return r
    if (!['undo', 'seen'].includes(act.do)) { r.undo = `und_${++n}`; undos.set(r.undo, before) }
    w.again()
    return r
  }
}
