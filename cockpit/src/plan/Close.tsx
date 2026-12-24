// The end of a project (GitHub issue 157, step 2; issue 37 began it): what ends is read from Theseus and shown by name,
// he says where the open tasks go, and one press ends that very list; if something came into it since, he is shown the
// new one. Also a new project. Neither ever costs anything.
import { useId, useRef, useState } from 'react'
import type { PlanActResult, PlanEnds, PlanName } from '@protocol'
import { useQueryClient } from '@tanstack/react-query'
import { call, useRpc } from '@/lib/rpc'
import { DROP, linesOf } from '@/lib/plans'
import { wordsOf } from '@/ops/refusal'
import { usePlan, usePlanSaid } from './usePlan'

const names = (l: readonly PlanName[]) => <ul className="pl-names">{l.map((n) => <li key={n.id}>{n.title}</li>)}</ul>

export function CloseProject({ id, onClose }: { id: string; onClose: () => void }) {
  const { act, busy } = usePlan()
  const { data, error, refetch } = useRpc<PlanActResult>('project.act', { act: { do: 'close', id, how: 'done' }, look: true }, 0, { staleTime: 0, gcTime: 0 })
  const [open, setOpen] = useState<'inbox' | 'drop' | null>(null)
  const [why, setWhy] = useState('')
  const field = useId()
  if (error) return <div className="pl-sheet"><p>What is in it could not be read: {wordsOf(error)}</p></div>
  const e: PlanEnds | undefined = data?.ends ?? undefined
  if (!e) return <div className="pl-sheet"><p>Reading what is in it…</p></div>
  const n = e.tasks.length
  const end = async (how: 'done' | 'dropped') => {
    const r = await act({ do: 'close', id, how, ...(n ? { open: open ?? 'drop' } : {}), ...(why.trim() ? { reason: why.trim() } : {}), seen: e.seen } as never)
    if (r) onClose(); else void refetch()
  }
  return (
    <div className="pl-sheet" data-testid="close-project">
      {n > 0 && (
        <fieldset className="pl-goes">
          <legend>{n === 1 ? 'One task is still open' : `${n} tasks are still open`}</legend>
          {names(e.tasks)}
          <label><input type="radio" name={field} checked={open === 'inbox'} onChange={() => setOpen('inbox')} /> {n === 1 ? 'It goes' : 'They go'} to the Inbox</label>
          <label><input type="radio" name={field} checked={open === 'drop'} onChange={() => setOpen('drop')} /> {n === 1 ? 'It' : 'They'} {DROP.past}</label>
        </fieldset>
      )}
      {e.milestones.length > 0 && <><p>{e.milestones.length === 1 ? 'A milestone was' : 'Milestones were'} not reached, and end{e.milestones.length === 1 && 's'} as {DROP.state}:</p>{names(e.milestones)}</>}
      {(e.review || e.reminders > 0) && <p>{[e.review && 'Its weekly review stops', e.reminders > 0 && `${e.reminders} ${e.reminders === 1 ? 'reminder stops' : 'reminders stop'}`].filter(Boolean).join('. ')}.</p>}
      {n + e.milestones.length === 0 && <p>Nothing in it is open.</p>}
      <input className="pl-field" value={why} maxLength={200} onChange={(x) => setWhy(x.target.value)} placeholder="Why, in a line (if you like)" aria-label="Why" />
      <div className="pl-row">
        <button type="button" className="pl-btn" data-lead="" disabled={busy || (n > 0 && !open)} onClick={() => void end('done')}>Close as done</button>
        <button type="button" className="pl-btn" disabled={busy || (n > 0 && !open)} onClick={() => void end('dropped')}>Close as {DROP.state}</button>
        <button type="button" className="pl-btn" onClick={onClose}>Leave it</button>
      </div>
      {n > 0 && !open && <p className="pl-hint">Say first where the open {n === 1 ? 'task goes' : 'tasks go'}.</p>}
    </div>
  )
}

export function NewProject({ onMade, onClose }: { onMade: (id: string) => void; onClose: () => void }) {
  const qc = useQueryClient()
  const say = usePlanSaid((s) => s.say)
  const [d, setD] = useState({ title: '', objective: '', acceptance: '', due: '' })
  const [busy, setBusy] = useState(false)
  const key = useRef(crypto.randomUUID())
  const id = useId()
  const set = (k: keyof typeof d) => (e: { target: { value: string } }) => setD({ ...d, [k]: e.target.value })
  const make = async () => {
    if (!d.title.trim() || busy) return
    setBusy(true)
    try {
      const r = await call<PlanActResult>('project.act', { act: { do: 'new', title: d.title.trim(), ...(d.objective.trim() ? { objective: d.objective.trim() } : {}), acceptance: linesOf(d.acceptance), ...(d.due ? { due: d.due } : {}) }, key: key.current })
      await qc.invalidateQueries({ queryKey: ['project.list'] })
      say({ ok: true, words: r.said, undo: r.undo, ids: r.changed.map((t) => t.id), at: Date.now() })
      const made = r.changed[0]?.id
      if (made) onMade(made); else onClose()
    } catch (e) { say({ ok: false, words: wordsOf(e), ids: ['new'], at: Date.now() }) } finally { setBusy(false) }
  }
  return (
    <form className="pl-form pl-new" data-testid="new-project" onKeyDown={(e) => { if (e.key === 'Escape') { e.stopPropagation(); onClose() } }} onSubmit={(e) => { e.preventDefault(); void make() }}>
      <fieldset disabled={busy} className="contents">
      <label htmlFor={`${id}t`}>Its name</label><input id={`${id}t`} autoFocus className="pl-field" value={d.title} maxLength={200} onChange={set('title')} />
      <label htmlFor={`${id}w`}>What it is for</label><textarea id={`${id}w`} className="pl-field" rows={3} value={d.objective} onChange={set('objective')} />
      <label htmlFor={`${id}a`}>What done means <span>a line each</span></label><textarea id={`${id}a`} className="pl-field" rows={2} value={d.acceptance} onChange={set('acceptance')} />
      <label htmlFor={`${id}d`}>When it should be done</label><input id={`${id}d`} type="date" className="pl-field" value={d.due} onChange={set('due')} />
      <p className="pl-hint">It costs nothing and starts nothing.</p>
      <div className="pl-row"><button type="submit" className="pl-btn" data-lead="" disabled={busy || !d.title.trim()}>Make it</button><button type="button" className="pl-btn" onClick={onClose}>Leave it</button></div>
      </fieldset>
    </form>
  )
}
