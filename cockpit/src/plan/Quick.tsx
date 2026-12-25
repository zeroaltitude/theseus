// What he does to a task most, on its own line (GitHub issue 157): how soon, when, and Done. Under the pointer or by keyboard;
// on a touch screen it is all on the page the line opens. Each is one press and the act the page sends.
import { useState } from 'react'
import { CalendarClock, Check, ChevronsDown, ChevronsUp, Telescope } from 'lucide-react'
import type { PlanMore, TaskRecord, TaskStage } from '@protocol'
import { answersOf, helpAct, offersOf, takenBy } from '@/lib/plans'
import { WhenSheet } from './Acts'
import { useKnown } from './Drag'
import { useAllMore } from './More'
import { usePlan } from './usePlan'

export function Quick({ r, stage, more }: { r: TaskRecord | undefined; stage?: TaskStage; more?: PlanMore }) {
  const { act, busy, past } = usePlan()
  const [when, setWhen] = useState(false)
  const known = useKnown(), all = useAllMore()
  if (!r || past || !stage || !offersOf(r).includes('done')) return null
  // Theseus begins at that hour: its own, or one its project gives it by itself.
  const taken = r.owner === 'agent' && takenBy(r, all, [...(known?.values() ?? [])])
  const at = r.owner === 'theseus' ? 'When Theseus starts' : taken ? (more?.start_at_ms != null ? 'Not before' : 'Its date') : 'Remind me'
  const soon = (to: 'first' | 'later') => void act({ do: 'edit', id: r.id, patch: { priority: more?.priority === to ? 'none' : to } }, [r])
  return (
    <>
      <span className="pl-quick" role="group" aria-label={`“${r.title}”`} data-open={when ? '' : undefined}>
        <button type="button" className="pl-btn" aria-pressed={more?.priority === 'first'} aria-label="First: before the others" title="First: before the others" disabled={busy} onClick={() => soon('first')}><ChevronsUp size={14} aria-hidden /></button>
        <button type="button" className="pl-btn" aria-pressed={more?.priority === 'later'} aria-label="Later: after the others" title="Later: after the others" disabled={busy} onClick={() => soon('later')}><ChevronsDown size={14} aria-hidden /></button>
        <button type="button" className="pl-btn" aria-expanded={when} aria-label={at} title={at} disabled={busy} onClick={() => setWhen(!when)}><CalendarClock size={14} aria-hidden /></button>
        {answersOf(r, stage).includes('look') && <button type="button" className="pl-btn" aria-label="Look into it: Theseus only reads" title="Look into it: Theseus only reads" disabled={busy} onClick={() => void act(helpAct(r.id, 'look'), [r])}><Telescope size={14} aria-hidden /></button>}
        {answersOf(r, stage).includes('done') && <button type="button" className="pl-btn" aria-label={`Mark “${r.title}” done`} disabled={busy} onClick={() => void act({ do: 'done', ids: [r.id] }, [r])}><Check size={13} aria-hidden /> Done</button>}
      </span>
      {when && <div className="pl-under" onKeyDown={(e) => { if (e.key === 'Escape') { e.stopPropagation(); setWhen(false) } }}><WhenSheet r={r} taken={taken} more={more} busy={busy} send={(a) => { setWhen(false); void act(a, [r]) }} /></div>}
    </>
  )
}
