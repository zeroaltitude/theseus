// The Inbox (GitHub issue 157, step 2): the tasks that are in no project. He looks at it and knows what it is: one
// sentence, then what is open, each with its kind, its state in a word, where it came from and how old it is. What ended
// lies in drawers with their counts, shut. A run is not a task and is not here.
import { useEffect, useState } from 'react'
import { ChevronRight, Inbox as InboxIcon } from 'lucide-react'
import type { ProjectInfo, TaskRecord } from '@protocol'
import { cn, monthDay } from '@/lib/format'
import { ago } from '@/lib/figures'
import { KindTile, kindOf } from '@/components/KindTile'
import { ageWords, DROP, INBOX } from '@/lib/plans'
import { AddLine, Bulk, Said, Whose } from '@/plan/Acts'
import { Quick } from '@/plan/Quick'
import { Assumes } from '@/plan/Help'
import { usePlan, usePlanSaid } from '@/plan/usePlan'
import { Grip, useLine } from '@/plan/Drag'
import { besideOf, dayWords, isOver, nameOf, type Entry, type InboxOf } from './model'
import { Shell } from './Lists'
import { At, Empty, More, Soon, Top, When } from './parts'

export interface Choosing { chosen: ReadonlySet<string>; on: boolean; flip: (id: string) => void; start: () => void; clear: () => void }

/** The way to choose several: the tile of a task turns into a box under the pointer, by keyboard, or for all of them at once. */
export function Tick({ e, c }: { e: Entry; c: Choosing }) {
  const { past } = usePlan()
  if (past || !e.record || e.task || isOver(e.stand)) return null
  return <input type="checkbox" className="wk-tick" data-on={c.on ? '' : undefined} checked={c.chosen.has(e.id)} onChange={() => c.flip(e.id)} aria-label={`Choose ${nameOf(e)}`} />
}

/** The button that shows every box, and puts them away. */
export const ChooseToggle = ({ c }: { c: Choosing }) => <button type="button" className="wk-toggle" aria-pressed={c.on} onClick={() => (c.on ? c.clear() : c.start())}>{c.on ? 'Choose none' : 'Choose several'}</button>

export function Inbox({ of, drawer, asked, projects, records, now, sel, onPick, onBack, c }: { of: InboxOf; /** the drawer an address opens it with */ drawer?: string | null; /** how often a place was pressed: each press opens it, also one he has shut since */ asked: number; projects: readonly ProjectInfo[]; records: readonly TaskRecord[]; now: number; sel: string | null; onPick: (id: string) => void; onBack: () => void; c: Choosing }) {
  const [open, setOpen] = useState<ReadonlySet<string>>(new Set(drawer ? [drawer] : []))
  useEffect(() => { if (drawer) setOpen((o) => new Set(o).add(drawer)) }, [drawer, asked])
  const flip = (d: string) => setOpen((o) => { const n = new Set(o); if (!n.delete(d)) n.add(d); return n })
  const n = of.n
  const chosen = records.filter((r) => c.chosen.has(r.id))
  const drawers = [{ id: 'done', label: 'Done', list: of.done }, { id: 'dropped', label: DROP.name, list: of.dropped }].filter((d) => d.list.length > 0)
  return (
    <Shell inbox onBack={onBack} icon={<InboxIcon size={14} />} title="Inbox" n={n} extra={n > 1 && <ChooseToggle c={c} />} foot={<Bulk chosen={chosen} projects={projects} records={records} onClear={c.clear} />}>
      <p className="wk-lead">Tasks written down for later that are in no project. Nothing happens to them until somebody takes one.</p>
      <AddLine to="inbox" label="Add a task" />
      <Said except={[sel]} className="wk-said" />
      {!of.rows.length && <Empty icon={InboxIcon}>Nothing is waiting here.</Empty>}
      <div className="wk-lines" data-ordered="">{of.rows.map(({ e, depth, away }) => <TaskLine key={e.id} e={e} depth={depth} now={now} current={sel === e.id} onPick={onPick} c={away ? undefined : c} />)}</div>
      <Assumes />
      {drawers.length > 0 && (
        <section className="wk-drawers" aria-label="What ended">
          <div className="wk-drawer-row">{drawers.map((d) => <button key={d.id} type="button" className="wk-drawer" aria-expanded={open.has(d.id)} onClick={() => flip(d.id)}><ChevronRight size={13} aria-hidden className="wk-chev" />{d.label} <span className="num">{d.list.length}</span></button>)}</div>
          {drawers.filter((d) => open.has(d.id)).map((d) => (
            <div key={d.id} className="wk-lines" aria-label={d.label}><More list={d.list} first={20} what="more" draw={(e) => <TaskLine key={e.id} e={e} now={now} current={sel === e.id} onPick={onPick} />} /></div>
          ))}
        </section>
      )}
    </Shell>
  )
}

/** A task on one line: what, how it stands, where it came from, how old. What an act of this visit did to it is said here. */
export function TaskLine({ e, says, depth = 0, now, current, onPick, c }: { e: Entry; /** what stands in the place of how it stands: on a day, what Theseus does about it */ says?: string; depth?: number; now: number; current: boolean; onPick: (id: string) => void; c?: Choosing }) {
  const did = usePlanSaid((s) => s.touched[e.id])
  const due = e.record?.due_at_ms
  const line = useLine(e.task ? undefined : e.record)
  // What Theseus does about it, unless that is only how it stands, which its pill says.
  const told = says && says !== e.stage?.line ? says : besideOf(e)
  return (
    <div className="wk-task" {...line} style={{ '--d': depth } as React.CSSProperties} data-did={did ? '' : undefined} data-stand={e.stand}>
      {c && <Tick e={e} c={c} />}
      <button type="button" className="simple-row wk-line" data-id={e.id} data-stand={e.stand} data-over={isOver(e.stand) ? '' : undefined} {...kindOf(e.kind)} aria-current={current ? 'true' : undefined} onClick={() => onPick(e.id)}>
        <KindTile kind={e.kind} />
        <span className="min-w-0 flex-1">
          <Top of={e}>{nameOf(e)}</Top>
          <span className="simple-row-sub wk-line-f">
            {told && <span>{told}</span>}
            <Soon e={e} now={now} said={!!says} />
            {e.place && e.place.id !== INBOX && depth === 0 && <At place={e.place} of={e.id} />}
            {e.had ? <span>{e.had.by} had it, {ago(e.had.at, now)}</span> : e.from && !says && <span>{e.from}</span>}
            {says ? null : isOver(e.stand) ? !did && <When e={e} now={now} /> : e.startedMs != null && <span title={`written down ${monthDay(e.startedMs)}`}>{ageWords(e.startedMs, now)}</span>}
            {due != null && !says && e.stage?.stage !== 'scheduled' && <span className={cn(e.late && 'text-wait')}>due {monthDay(due)}, {dayWords(due, now)}</span>}
          </span>
        </span>
      </button>
      {e.stage && !isOver(e.stand) && <Grip />}
      {e.stage?.unsaid && e.record ? <Whose of={[e.record]} small /> : <Quick r={e.record} stage={e.stage} more={e.more} />}
    </div>
  )
}
