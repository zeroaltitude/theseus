// What a task has beside its words (GitHub issue 157): its priority, start, notes, links and what it waits for, in the form
// and on its page; and what a project has: Theseus taking its next task by itself, and its week from the records.
import { useId, useRef, useState } from 'react'
import { ExternalLink, Sailboat, X } from 'lucide-react'
import type { LinksResult, LinkState, NextResult, PlanMore, ProjectInfo, TaskListResult, TaskRecord, WeekResult } from '@protocol'
import { usd } from '@/lib/format'
import { badLink, PRIORITIES, PRIORITY_WORD, waitTargets, type MoreDraft } from '@/lib/planmore'
import { useRpc } from '@/lib/rpc'
import { wordsOf } from '@/ops/refusal'
import { usePlan } from './usePlan'

/** What the task `id` has beside its record, from the list every page reads. */
export const useAllMore = (): TaskListResult['more'] => useRpc<TaskListResult>('task.list', {}, 0).data?.more
export const useMore = (id: string): PlanMore | undefined => useAllMore()?.[id]

/** The part of the edit form for it. A milestone and a project have notes and links; the rest is a task's. */
export function MoreFields({ r, d, onChange, records }: { r: TaskRecord; d: MoreDraft; onChange: (d: MoreDraft) => void; records: readonly TaskRecord[] }) {
  const id = useId()
  const [q, setQ] = useState('')
  const task = (r.kind ?? 'item') === 'item'
  const by = new Map(records.map((x) => [x.id, x]))
  const found = q.trim() ? waitTargets(r, records, q, d.waits).slice(0, 6) : []
  const bad = badLink(d.links)
  return (
    <>
      {task && <>
        <label htmlFor={`${id}p`}>Priority</label>
        <span id={`${id}p`} className="pl-pick" role="group" aria-label="Priority">
          {PRIORITIES.map((p) => <button key={p} type="button" className="pl-btn" aria-pressed={d.priority === p} onClick={() => onChange({ ...d, priority: d.priority === p ? '' : p })}>{PRIORITY_WORD[p]}</button>)}
        </span>
        <label htmlFor={`${id}s`}>Not before</label>
        <span className="pl-date"><input id={`${id}s`} type="date" className="pl-field" value={d.start} onChange={(e) => onChange({ ...d, start: e.target.value })} />{d.start && <button type="button" className="pl-link" onClick={() => onChange({ ...d, start: '' })}>Any time</button>}</span>
        <label htmlFor={`${id}w`}>Waits for</label>
        <div className="pl-waits">
          {d.waits.map((w) => <span key={w} className="pl-chip"><span>{by.get(w)?.title ?? 'A task that is gone'}</span><button type="button" className="pl-x" aria-label={`Do not wait for ${by.get(w)?.title ?? 'it'}`} onClick={() => onChange({ ...d, waits: d.waits.filter((x) => x !== w) })}><X size={12} aria-hidden /></button></span>)}
          <input id={`${id}w`} className="pl-field" value={q} placeholder="Find a task by its words" onChange={(e) => setQ(e.target.value)} />
          {q.trim() && <div className="pl-list">{found.map((t) => <button key={t.id} type="button" onClick={() => { setQ(''); onChange({ ...d, waits: [...d.waits, t.id] }) }}><span>{t.title}</span></button>)}{!found.length && <p className="pl-none">No open task it can wait for has those words.</p>}</div>}
        </div>
      </>}
      <label htmlFor={`${id}n`}>Notes</label><textarea id={`${id}n`} className="pl-field" rows={3} maxLength={8000} value={d.notes} onChange={(e) => onChange({ ...d, notes: e.target.value })} />
      <label htmlFor={`${id}l`}>Links <span>a line each: a name if you like, then the address</span></label><textarea id={`${id}l`} className="pl-field" rows={2} value={d.links} onChange={(e) => onChange({ ...d, links: e.target.value })} />
      {bad && <p className="pl-hint" role="status">“{bad}” is no whole web address: it begins with https://.</p>}
    </>
  )
}

/** Its links, each with how it stands where it lives: asked now, as he looks. */
export function Links({ id, links }: { id: string; links: NonNullable<PlanMore['links']> }) {
  const { data, error } = useRpc<LinksResult>('project.links', { id }, 0, { staleTime: 60_000 })
  const of = new Map<string, LinkState>((data?.links ?? []).map((l) => [l.url, l]))
  return (
    <ul className="pl-links">
      {links.map((l) => {
        const s = of.get(l.url)
        return <li key={l.url}>
          <a href={l.url} target="_blank" rel="noreferrer noopener" title={l.url}><ExternalLink size={13} aria-hidden /><span>{l.title ?? s?.title ?? l.url.replace(/^https?:\/\//, '')}</span></a>
          {s?.state && <em data-state={s.state}>{s.state}</em>}
          {(s?.why_not || error) && <small>Its state is not known: {s?.why_not ?? wordsOf(error)}</small>}
        </li>
      })}
    </ul>
  )
}

/** "Theseus takes the next one by itself": what it may spend in all and how many at once, and by name what he says yes to; or
 *  how far it is, and one press to end it. */
export function TakeNext({ p, onClose }: { p: Pick<ProjectInfo, 'id' | 'title' | 'takes'>; onClose: () => void }) {
  const { act, busy } = usePlan()
  const { data, isSuccess, isFetchedAfterMount, dataUpdatedAt, refetch } = useRpc<NextResult>('project.next', { ask: 'open', project: p.id, limit: 50 }, 0, { staleTime: 0 })
  const [budget, setBudget] = useState('20.00')
  const [many, setMany] = useState(p.takes?.at_once ?? 1)
  const id = useId()
  const sum = Number(budget.replace(/^\$/, ''))
  const good = Number.isFinite(sum) && sum >= 0.01
  // Nobody's: what is his own, and what is Theseus's already, is not in it.
  // What is shown is what he says yes to, as it is shown: read once, and one that changes meanwhile refuses the press.
  const [seen, setSeen] = useState<NextResult | null>(null)
  // Not what an earlier look at it left behind, nor what a press was refused on.
  const [after, setAfter] = useState(0)
  if (data && isSuccess && isFetchedAfterMount && dataUpdatedAt > after && !seen) setSeen(data)
  const rows = (seen?.rows ?? []).filter((r) => r.nobodys)
  // One sheet is one budget, however often its press is sent.
  const key = useRef(crypto.randomUUID())
  const send = async (a: { budget_usd?: number; at_once?: number; tasks?: string[] }) => { if (await act({ do: 'take', id: p.id, ...a }, [...(seen?.project ? [seen.project] : []), ...(a.budget_usd ? rows : [])], a.budget_usd ? key.current : undefined)) return onClose(); setAfter(dataUpdatedAt); setSeen(null); await refetch() }
  return (
    <form className="pl-sheet pl-form" data-testid="take-next" onSubmit={(e) => { e.preventDefault(); if (good && seen) void send({ budget_usd: sum, at_once: many, tasks: rows.map((r) => r.id) }) }}>
      {p.takes && <p>{p.takes.line}.</p>}
      <p>Theseus takes the tasks of this project one after another, in their order, without being asked. What spends, sends, publishes or deletes asks you first, as always.</p>
      <label htmlFor={`${id}b`}>Budget <span>for all of them together; each gets up to {usd(5, 2)}</span></label><span className="pl-date"><span aria-hidden>$</span><input id={`${id}b`} inputMode="decimal" className="pl-field" value={budget} onChange={(e) => setBudget(e.target.value)} /></span>
      <label htmlFor={`${id}m`}>How many at once</label>
      <span id={`${id}m`} className="pl-pick" role="group" aria-label="How many at once">{[1, 2, 3].map((n) => <button key={n} type="button" className="pl-btn" aria-pressed={many === n} onClick={() => setMany(n)}>{n}</button>)}</span>
      {rows.length > 0 && <><p>{rows.length === 1 ? 'You say yes to this one' : `You say yes to these ${rows.length}`} as {rows.length === 1 ? 'it is' : 'they are'} now, and to what you add yourself:</p><ul className="pl-names">{rows.map((r) => <li key={r.id}>{r.title}</li>)}</ul></>}
      {(seen?.more ?? 0) > 0 && <p className="pl-hint">{seen!.more} more are open in it and are not in this yes.</p>}
      <div className="pl-row">
        <button type="submit" className="pl-btn" data-lead="" disabled={busy || !good || !seen}><Sailboat size={14} aria-hidden /> {p.takes ? 'Give it a new budget' : 'Go ahead'}{good && `, $${sum.toFixed(2)}`}</button>
        {p.takes && <button type="button" className="pl-btn" disabled={busy || !seen} onClick={() => void send({})}>Not any more</button>}
        <button type="button" className="pl-btn" onClick={onClose}>Leave it</button>
      </div>
      {p.takes && <p className="pl-hint">What it has begun goes on, within its own budget.</p>}
    </form>
  )
}

/** The last seven days of a project, from its records. */
export function Week({ id }: { id: string }) {
  const { data, error } = useRpc<WeekResult>('project.week', { id }, 0, { staleTime: 0 })
  if (error) return <div className="pl-sheet"><p>Its week could not be read: {wordsOf(error)}</p></div>
  if (!data) return <div className="pl-sheet"><p>Reading its week…</p></div>
  const list = (name: string, rows: WeekResult['moved']) => rows.length > 0 && <><b>{name}</b><ul className="pl-names">{rows.map((r) => <li key={r.id}>{r.title}: <span>{r.what}</span></li>)}</ul></>
  return (
    <div className="pl-sheet pl-week" data-testid="project-week">
      {data.moved.length ? list('Moved', data.moved) : <p>Nothing moved in the last seven days.</p>}
      {list('Did not move', data.still)}
      <p>{data.cost_unknown ? 'What it cost cannot be read just now.' : data.runs ? `It cost ${usd(data.cost_micros / 1e6, 2)}: ${data.runs} ${data.runs === 1 ? 'run' : 'runs'} of Theseus’s.` : 'It cost nothing.'}</p>
      {list('Next, as proposed', data.next)}
    </div>
  )
}
