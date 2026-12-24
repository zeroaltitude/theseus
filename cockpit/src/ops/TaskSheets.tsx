// The task verbs that need a choice, as sheets (theseus-jid7t.6): re-home (asks: it moves where the task's report goes;
// its budget stays carved from its original parent, as the daemon's answer says), and reschedule a deferred start (one
// call, with the toast's Undo).
import { useState } from 'react'
import type { SessionInfo, TaskBudgetResult, TaskRescheduleResult, TaskRehomeResult } from '@protocol'
import { useRpc } from '@/lib/rpc'
import { clock, short, usd } from '@/lib/format'
import { budgetAsked } from './forms-budget'
import { useOpsAct } from './act'
import { FIELD, Sheet } from './Sheet'
import { budgetWords } from './rehome'
import { useOpsUi } from './ui'

export function RehomeSheet({ task, title, home, onClose }: { task: string; title: string; home?: string; onClose: () => void }) {
  const { post, busy } = useOpsAct()
  const say = useOpsUi((s) => s.say)
  const { data } = useRpc<{ sessions: SessionInfo[] }>('session.list', undefined, 5000)
  const [to, setTo] = useState('')
  const open = (data?.sessions ?? []).filter((s) => s.kind === 'conversation' && !s.retired && s.shelf !== 'agents' && s.session_id !== home)
  const parent = (data?.sessions ?? []).find((s) => s.session_id === home)
  const go = async () => {
    try {
      const r = await post<TaskRehomeResult>('rehome', 'task.rehome', { task, home: to })
      say(r.note || 'moved'); onClose()
    } catch (e: any) { say(e?.message ?? String(e)) }
  }
  return (
    <Sheet title={`Re-home ${title}`} note={`Its report goes to the new home from now on. ${budgetWords(parent ? parent.title || parent.label || short(parent.session_id) : undefined)}`} verb="rehome" submit="Re-home it" busy={!!busy} disabled={!to} onClose={onClose} onSubmit={() => void go()}>
      <select autoFocus value={to} onChange={(e) => setTo(e.target.value)} aria-label="New home" className={FIELD}>
        <option value="">Choose a conversation</option>
        {open.map((s) => <option key={s.session_id} value={s.session_id}>{s.title || s.label || short(s.session_id)}</option>)}
      </select>
    </Sheet>
  )
}

export function RescheduleSheet({ task, title, startsAt, onClose }: { task: string; title: string; startsAt?: number; onClose: () => void }) {
  const { post, busy } = useOpsAct()
  const say = useOpsUi((s) => s.say)
  const [when, setWhen] = useState('')
  const go = async () => {
    try {
      const r = await post<TaskRescheduleResult>('reschedule', 'task.reschedule', { task, start_when: when.trim() })
      say(`${title} starts ${clock(r.starts_at_ms)}`, () => void post<TaskRescheduleResult>('reschedule', 'task.reschedule', { task, start_at_ms: r.previous }).then((u) => say(`back to ${clock(u.starts_at_ms)}`)).catch((e) => say(e?.message ?? String(e))))
      onClose()
    } catch (e: any) { say(e?.message ?? String(e)) }
  }
  return (
    <Sheet title={`Reschedule ${title}`} note={startsAt ? `It is set to start ${clock(startsAt)}.` : undefined} verb="reschedule" submit="Reschedule" busy={!!busy} disabled={!when.trim()} onClose={onClose} onSubmit={() => void go()}>
      <input autoFocus value={when} onChange={(e) => setWhen(e.target.value)} placeholder="2h, fri 9:00, tomorrow 9:00" aria-label="Start time" className={FIELD} />
    </Sheet>
  )
}

/** A running task's budget, changed (issue 40): the whole of it, what it has spent counted in. The daemon judges it as the
 *  owner's act, and the toast's Undo gives the old one back. */
export function BudgetSheet({ task, title, spent, limit, onClose }: { task: string; title: string; spent: number; limit: number; onClose: () => void }) {
  const { post, busy } = useOpsAct()
  const say = useOpsUi((s) => s.say)
  const [text, setText] = useState('')
  const [no, setNo] = useState<string | null>(null)
  const asked = budgetAsked(text, spent, limit)
  const go = async () => {
    if (!asked.usd) return
    try {
      const r = await post<TaskBudgetResult>('budget', 'task.budget', { task, limit_usd: asked.usd })
      const back = r.changed ? () => void post<TaskBudgetResult>('budget', 'task.budget', { task, limit_usd: r.from_usd }).then((u) => say(`its budget is ${usd(u.to_usd)} again`)).catch((e) => say(e?.message ?? String(e))) : undefined
      say(`${title}: ${usd(r.from_usd)} → ${usd(r.to_usd)}; ${r.note}`, back)
      onClose()
    } catch (e: any) { setNo(e?.message ?? String(e)) }
  }
  return (
    <Sheet title={`The budget of ${title}`} note={`It has spent ${usd(spent)} of ${usd(limit)}.`} verb="budget" submit="Change it" busy={!!busy} disabled={!asked.usd} onClose={onClose} onSubmit={() => void go()}>
      <div className="flex flex-wrap items-center gap-1.5">
        <span aria-hidden className="text-ink-faint">$</span>
        <input autoFocus inputMode="decimal" value={text} onChange={(e) => { setText(e.target.value); setNo(null) }} placeholder={String(limit * 2)} aria-label="The whole budget, in dollars" className={FIELD} />
        {[1.5, 2, 3].map((x) => <button key={x} type="button" onClick={() => { setText(String(Math.round(limit * x * 100) / 100)); setNo(null) }} className="num rounded-full px-2 py-0.5 text-[11.5px] text-ink ring-1 ring-line hover:bg-white/[0.06]">{usd(Math.round(limit * x * 100) / 100)}</button>)}
      </div>
      {(no ?? asked.words) && <p role={no ? 'alert' : undefined} className={no ? 'text-[12px] text-fault' : 'text-[12px] text-ink-dim'}>{no ?? asked.words}</p>}
    </Sheet>
  )
}
