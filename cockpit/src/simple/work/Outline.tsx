// One project, whole: its goal, three facts, then its course. The course is the outline itself: a line down the left
// runs through the milestones in the order of their dates, today is a mark on it, and under each milestone hangs its
// work. So what is late, what is next and what is behind are read from one drawing, at any width.
import { useMemo, useState } from 'react'
import { ArrowLeft, ChevronRight, Layers, FolderKanban } from 'lucide-react'
import type { ProjectShowResult } from '@protocol'
import { cn, monthDay, usd } from '@/lib/format'
import { lead, standing } from '@/lib/panel'
import { Panel } from '@/components/ui'
import { FullWidth } from '../frame/Columns'
import { costNotes, costOf, dayWords, isOver, nameOf, nextOf, STAND_WORDS, starterLine, STARTER_WORDS, type Book, type Entry, type Starter } from './model'
import { outlineOf, type Group, type Row } from './outline'
import { Empty, Mark, Money, toneOf, When } from './parts'

/** The groups a person folded or opened against the default (a milestone that is done starts folded), and those whose
 *  finished work is shown. */
export interface Folds { turned: ReadonlySet<string>; over: ReadonlySet<string>; flip: (what: 'turned' | 'over', id: string) => void }
export const opensAt = (g: { id: string; done: boolean }, f: Folds): boolean => g.done === f.turned.has(g.id)

export function Outline({ show, book, now, sel, beside, folds, onPick, onBack }: { show: ProjectShowResult; book: Book; now: number; sel: string | null; beside: string | null; folds: Folds; onPick: (id: string) => void; onBack: () => void }) {
  const p = show.project
  const groups = useMemo(() => outlineOf(show, book, now), [show, book, now])
  const [by, setBy] = useState<ReadonlySet<Starter>>(new Set())
  const starters = useMemo(() => {
    const n = new Map<Starter, number>()
    for (const r of groups.flatMap((g) => [...g.rows, ...g.over])) for (const e of entriesIn(r)) if (e.task) n.set(e.starter, (n.get(e.starter) ?? 0) + 1)
    return (Object.keys(STARTER_WORDS) as Starter[]).filter((s) => n.has(s)).map((s) => [s, n.get(s)!] as const)
  }, [groups])
  const keep = (r: Row) => by.size === 0 || entriesIn(r).some((e) => by.has(e.starter))
  const next = nextOf(show.records, now)
  const cost = costOf(show, book)
  const g = p.progress
  // Where today falls on the course: before the first milestone whose date is still to come.
  const dated = groups.filter((x) => x.dueMs != null)
  const today = dated.find((x) => x.dueMs! >= now)?.id ?? (dated.length ? 'end' : null)
  const lastDated = dated[dated.length - 1]?.id
  return (
    <Panel help="simple.work.project" className="sf-fill" icon={<><button type="button" className="sf-back" onClick={onBack} aria-label="Back to the projects"><ArrowLeft size={15} aria-hidden /></button><FolderKanban size={14} aria-hidden className="sf-hasback" /></>} title="Project" actions={<FullWidth id="main" />} bodyClassName="sf-scroll wk-main">
      <header className="wk-head">
        <h2 className="wk-title">{p.title}</h2>
        {p.objective && <p className="wk-goal">{p.objective}</p>}
        <dl className="wk-facts3">
          <div><dt>Next date</dt>
            <dd className={cn(next?.past && 'text-wait')}>{next ? monthDay(next.at) : p.state === 'done' ? 'None left' : 'None set'}</dd>
            <dd className="wk-fact-s">{next ? `${next.title}, ${dayWords(next.at, now)}` : 'no open milestone has a date'}</dd></div>
          <div><dt>Done</dt>
            <dd><span className="num">{g.steps_done}</span> of <span className="num">{g.steps_total}</span> {g.steps_total === 1 ? 'step' : 'steps'}</dd>
            <dd className="wk-fact-s">{g.milestones_total ? `${g.milestones_done} of ${g.milestones_total} milestones` : 'no milestones'}{g.overdue > 0 && <span className="text-wait">, {g.overdue} past its date</span>}</dd></div>
          <div><dt title="Each listed task’s own session, counted once, resets included. It is not the project’s whole cost.">Recorded session cost of listed tasks</dt>
            <dd>{cost.listed === 0 ? 'No tasks yet' : cost.usd == null ? 'Not known' : <span className="num">{usd(cost.usd, 2)}</span>}</dd>
            <dd className="wk-fact-s">{cost.usd == null ? 'the listed tasks have no cost on record' : [cost.listed > 0 && `${cost.counted} ${cost.counted === 1 ? 'task' : 'tasks'}`, cost.reviewUsd > 0 && `${usd(cost.reviewUsd, 2)} of it weekly reviews`, ...costNotes(cost)].filter(Boolean).join('; ')}</dd></div>
        </dl>
        {p.acceptance.length > 0 && <details className="wk-accept"><summary>What done means</summary><ul>{p.acceptance.map((a, i) => <li key={i}>{a}</li>)}</ul></details>}
      </header>
      {starters.length > 1 && (
        <div className="wk-tools" role="group" aria-label="Show only tasks started by">
          <span className="simple-eyebrow">Started by</span>
          {starters.map(([s, n]) => <button key={s} type="button" className="wk-chip" aria-pressed={by.has(s)} title={s === 'theseus' ? 'marked as started by Theseus' : s === 'unknown' ? 'older records carry no mark, so this can include Theseus’s own' : undefined}
            onClick={() => setBy((b) => { const x = new Set(b); if (!x.delete(s)) x.add(s); return x })}>{STARTER_WORDS[s]} <span className="num">{n}</span></button>)}
        </div>
      )}
      <div className="wk-course">
        {groups.map((x) => (
          <div key={x.id} className="contents">
            {today === x.id && <Today now={now} />}
            <GroupView g={{ ...x, rows: x.rows.filter(keep), over: x.over.filter(keep) }} next={next?.at === x.dueMs && next?.title === x.title} now={now} sel={sel} beside={beside} folds={folds} onPick={onPick} filtered={by.size > 0} />
            {today === 'end' && lastDated === x.id && <Today now={now} />}
          </div>
        ))}
        {!groups.length && <Empty icon={FolderKanban}>Nothing is in this project yet.</Empty>}
        {(show.tasks_more ?? 0) > 0 && <p className="wk-quiet wk-inset">{show.tasks_more} older {show.tasks_more === 1 ? 'task' : 'tasks'} of this project {show.tasks_more === 1 ? 'is' : 'are'} not listed here. The search finds them.</p>}
      </div>
    </Panel>
  )
}

const entriesIn = (r: Row): Entry[] => (r.kind === 'entry' ? [r.entry] : r.panel.roles.flatMap((x) => [x.newest.entry, ...x.earlier.map((t) => t.entry)]))

const Today = ({ now }: { now: number }) => <div className="wk-today" role="separator" aria-label={`today, ${monthDay(now)}`}><span>Today, {monthDay(now)}</span></div>

function GroupView({ g, next, now, sel, beside, folds, onPick, filtered }: { g: Group; next: boolean; now: number; sel: string | null; beside: string | null; folds: Folds; onPick: (id: string) => void; filtered: boolean }) {
  const holds = (r: Row) => entriesIn(r).some((e) => e.id === sel)
  const open = opensAt(g, folds) || [...g.rows, ...g.over].some(holds)
  const over = folds.over.has(g.id) || g.over.some(holds) || (g.rows.length === 0 && g.over.length <= 3)
  const at = g.record ? (g.done ? 'done' : g.late ? 'late' : next ? 'next' : 'later') : 'none'
  const rows = (list: Row[]) => list.map((r) => (r.kind === 'entry' ? <EntryRow key={r.key} r={r} now={now} sel={sel} beside={beside} onPick={onPick} /> : <PanelRows key={r.key} r={r} sel={sel} beside={beside} onPick={onPick} />))
  return (
    <section className="wk-group" data-at={at} aria-label={g.title}>
      <button type="button" className="wk-group-h" aria-expanded={open} onClick={() => folds.flip('turned', g.id)}>
        <i className="wk-station" aria-hidden />
        <span className="wk-group-t">{g.title}</span>
        {g.items > 0 && <span className="num wk-n">{g.itemsDone}/{g.items}</span>}
        {g.dueMs != null && <span className="wk-group-d">{monthDay(g.dueMs)}<span className="wk-group-in">{g.done ? 'done' : dayWords(g.dueMs, now)}</span></span>}
        <ChevronRight size={14} aria-hidden className="wk-chev" />
      </button>
      {open && (
        <div className="wk-rows">
          {rows(g.rows)}
          {!g.rows.length && !g.over.length && <p className="wk-quiet">{filtered ? 'Nothing here was started by those you chose.' : g.done ? 'It is done; no steps were kept under it.' : 'No steps under it yet.'}</p>}
          {g.over.length > 0 && !over && <button type="button" className="wk-more" onClick={() => folds.flip('over', g.id)}>{g.over.length} finished</button>}
          {over && rows(g.over)}
          {over && folds.over.has(g.id) && <button type="button" className="wk-more" onClick={() => folds.flip('over', g.id)}>Hide the finished</button>}
        </div>
      )}
    </section>
  )
}

function EntryRow({ r, now, sel, beside, onPick }: { r: Extract<Row, { kind: 'entry' }>; now: number; sel: string | null; beside: string | null; onPick: (id: string) => void }) {
  const e = r.entry
  const say = r.after.length && !isOver(e.stand) ? `after ${r.after.map((a) => `“${a.title}”`).join(', ')}` : isOver(e.stand) && e.stand !== 'failed' ? undefined : e.line
  return (
    <button type="button" className="wk-row" data-id={e.id} data-stand={e.stand} data-over={isOver(e.stand) ? '' : undefined} aria-current={sel === e.id ? 'true' : undefined} data-beside={beside === e.id ? '' : undefined}
      style={{ '--d': r.depth } as React.CSSProperties} onClick={() => onPick(e.id)} title={e.task ? starterLine(e) : undefined}>
      <Mark stand={e.stand} />
      <span className="wk-row-t"><span>{nameOf(e)}</span>{say && <span className="wk-row-s">{say}</span>}</span>
      <span className="wk-row-w" style={['needs', 'working', 'failed'].includes(e.stand) ? { color: toneOf(e.stand) } : undefined}>{STAND_WORDS[e.stand]}</span>
      <span className="wk-row-d"><When e={e} now={now} /></span>
      <span className="wk-row-c"><Money v={e.costUsd} /></span>
    </button>
  )
}

/** A panel as one thing: its heading, then its roles in the order they run, the newest round of each. */
export function PanelRows({ r, sel, beside, onPick }: { r: Extract<Row, { kind: 'panel' }>; sel: string | null; beside: string | null; onPick: (id: string) => void }) {
  const p = r.panel
  return (
    <div className="wk-panel" data-state={p.state} style={{ '--d': r.depth } as React.CSSProperties}>
      <div className="wk-panel-h"><Layers size={14} aria-hidden /><span className="wk-row-t"><span>{p.title}</span><span className={cn('wk-row-s', p.state === 'needs_you' && 'text-wait')}>{standing(p)}</span></span><span className="wk-row-c"><Money v={p.spentUsd} /></span></div>
      {p.roles.map((x) => {
        const e = x.newest.entry
        return (
          <button key={x.role} type="button" className="wk-row wk-role" data-id={e.id} data-stand={e.stand} aria-current={sel === e.id || x.earlier.some((t) => t.id === sel) ? 'true' : undefined} data-beside={beside === e.id ? '' : undefined} onClick={() => onPick(e.id)}>
            <Mark stand={e.stand} size={14} />
            <span className="wk-row-t"><span>{lead(x.role, x.newest.panel?.round ?? 1)}</span>{e.line && <span className="wk-row-s">{e.line}</span>}</span>
            <span className="wk-row-c"><Money v={[x.newest, ...x.earlier].reduce((n, t) => n + (t.spentUsd ?? 0), 0)} /></span>
          </button>
        )
      })}
    </div>
  )
}
