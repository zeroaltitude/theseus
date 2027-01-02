// One project, whole: its goal, three facts, then its course. The course is the outline itself: a line down the left
// runs through the milestones in the order of their dates, today is a mark on it, and under each milestone hangs its
// work. So what is late, what is next and what is behind are read from one drawing, at any width.
import { useContext, useEffect, useMemo, useRef, useState } from 'react'
import { ArrowLeft, ChevronRight, FolderInput, FolderKanban, Undo2 } from 'lucide-react'
import { Link } from 'react-router'
import type { ProjectInfo, ProjectShowResult, TaskRecord } from '@protocol'
import { cn, monthDay, usd } from '@/lib/format'
import { lead, standing } from '@/lib/panel'
import { KindTile, kindOf } from '@/components/KindTile'
import { Panel } from '@/components/ui'
import { AddLine, Bulk, Said, TaskActs } from '@/plan/Acts'
import { Quick } from '@/plan/Quick'
import { INBOX, type Rank } from '@/lib/plans'
import { usePlan, usePlanSaid, type SaidOf } from '@/plan/usePlan'
import { Grip, useLine } from '@/plan/Drag'
import { FullWidth } from '../frame/Columns'
import { CHANGE, besideOf, costNotes, costOf, dayWords, isOver, nameOf, nextOf, starterLine, STARTER_WORDS, type Book, type Entry, type Starter } from './model'
import { outlineOf, type Group, type Row, type Tie } from './outline'
import { opsHref } from './ops'
import { Discussions } from './Discussions'
import { ChooseToggle, Tick, type Choosing } from './Inbox'
import { At, Empty, GoTo, Money, Soon, State, When } from './parts'

/** The groups a person folded or opened against the default (a milestone that is over starts folded), and those whose
 *  finished work is shown. */
export interface Folds { turned: ReadonlySet<string>; over: ReadonlySet<string>; flip: (what: 'turned' | 'over', id: string) => void }
export const opensAt = (g: { id: string; over: boolean }, f: Folds): boolean => g.over === f.turned.has(g.id)

export function Outline({ rank, led, show, book, projects, records, c, now, sel, beside, folds, onPick, onBack }: { /** the daemon's order */ rank: Rank; /** ended tasks he was led to: they are told among the finished ones, not where they stood */ led: ReadonlySet<string>; projects: readonly ProjectInfo[]; records: readonly TaskRecord[]; c: Choosing; show: ProjectShowResult; book: Book; now: number; sel: string | null; beside: string | null; folds: Folds; onPick: (id: string) => void; onBack: () => void }) {
  const p = show.project
  const touched = usePlanSaid((s) => s.touched)
  const last = usePlanSaid((s) => s.last)
  const groups = useMemo(() => outlineOf(show, book, now, (id) => id in touched && !led.has(id), rank), [show, book, now, touched, led, rank])
  // Where each line stood: one that an act of this visit has taken out of the project leaves word in its place.
  const stood = useRef(new Map<string, { g: string; i: number }>())
  const here = useMemo(() => new Map(groups.flatMap((g) => [...g.rows, ...g.finished].flatMap((r, i) => (r.kind === 'entry' ? [[r.entry.id, { g: g.id, i }] as const] : [])))), [groups])
  useEffect(() => { for (const [id, at] of here) stood.current.set(id, at) }, [here])
  const gone: GoneOf[] = Object.entries(touched).flatMap(([id, did]) => { const at = stood.current.get(id); const e = book.byRecord.get(id); return did.ok && at && !here.has(id) && e?.place ? [{ id, ...at, e, did }] : [] })
  const record = show.records.find((r) => r.id === p.id)
  const over = ['done', 'failed', 'abandoned'].includes(p.state)
  const chosen = records.filter((r) => c.chosen.has(r.id))
  const [by, setBy] = useState<ReadonlySet<Starter>>(new Set())
  const starters = useMemo(() => {
    const n = new Map<Starter, number>()
    for (const r of groups.flatMap((g) => [...g.rows, ...g.finished])) for (const e of entriesIn(r)) if (e.task) n.set(e.starter, (n.get(e.starter) ?? 0) + 1)
    return (Object.keys(STARTER_WORDS) as Starter[]).filter((s) => n.has(s)).map((s) => [s, n.get(s)!] as const)
  }, [groups])
  const keep = (r: Row) => by.size === 0 || entriesIn(r).some((e) => by.has(e.starter))
  const next = nextOf(show.records, now)
  const cost = costOf(show, book)
  const own = book.byId.get(p.id)
  const g = p.progress
  // Where today falls on the course: before the first milestone whose date is still to come.
  const dated = groups.filter((x) => x.dueMs != null)
  const today = dated.find((x) => x.dueMs! >= now)?.id ?? (dated.length ? 'end' : null)
  const lastDated = dated[dated.length - 1]?.id
  return (
    <Panel help="simple.work.project" className="sf-fill" icon={<><button type="button" className="sf-back" onClick={onBack} aria-label="Back to the projects"><ArrowLeft size={15} aria-hidden /></button><KindTile kind="project" say={false} className="sf-hasback" /></>} title="Project" actions={<>{!over && g0(groups) > 1 && <ChooseToggle c={c} />}<FullWidth id="main" /></>} bodyClassName="sf-scroll wk-main">
      <header className="wk-head" {...kindOf('project')}>
        <h2 className="wk-title">{p.title}</h2>
        {own && (own.stand === 'needs' || own.waits) && own.waits === CHANGE && <p className="wk-ownask"><State stand="needs" /> {own.line ?? own.waits}. <Link to={opsHref(p.id)}>Answer it on Ops</Link></p>}
        {p.objective && <p className="wk-goal">{p.objective}</p>}
        {!over && p.next_task && <p className="wk-nextup"><b>Next</b> <button type="button" className="pl-link" onClick={() => onPick(p.next_task!.id)}>{p.next_task.title}</button></p>}
        <dl className="wk-facts3">
          <div><dt>Next date</dt>
            <dd className={cn(next?.past && 'text-wait')}>{next ? monthDay(next.at) : p.state === 'done' ? 'None left' : 'None set'}</dd>
            <dd className="wk-fact-s">{next ? `${next.title}, ${dayWords(next.at, now)}` : 'no open milestone has a date'}</dd></div>
          <div><dt>Done</dt>
            <dd><span className="num">{g.steps_done}</span> of <span className="num">{g.steps_total}</span></dd>
            <dd className="wk-fact-s" title="every task and subtask of the project; its runs are no tasks">tasks; {g.milestones_total ? `${g.milestones_done} of ${g.milestones_total} milestones` : 'no milestones'}{g.overdue > 0 && <span className="text-wait">, {g.overdue} past its date</span>}</dd></div>
          <div><dt title={COST_WHOLE}>Cost on record</dt>
            <dd title={COST_WHOLE}>{record?.cost_usd != null ? <span className="num">{usd(record.cost_usd, 2)}</span> : cost.listed === 0 ? 'No runs yet' : cost.usd == null ? 'Not known' : <span className="num">{usd(cost.usd, 2)}</span>}</dd>
            <dd className="wk-fact-s">{record?.cost_usd != null ? [record.cost_discussions_usd == null ? 'its tasks' : `${usd(record.cost_tasks_usd ?? 0, 2)} its tasks, ${usd(record.cost_discussions_usd, 2)} discussions`, cost.reviewUsd > 0 && `${usd(cost.reviewUsd, 2)} of it weekly reviews`].filter(Boolean).join('; ') : cost.usd == null ? `no sum: ${cost.missing} of ${cost.listed} listed ${cost.listed === 1 ? 'run' : 'runs'} ${cost.missing === 1 ? 'has' : 'have'} no cost on record` : [cost.listed > 0 && `${cost.counted} listed ${cost.counted === 1 ? 'run' : 'runs'}`, cost.reviewUsd > 0 && `${usd(cost.reviewUsd, 2)} of it weekly reviews`, ...costNotes(cost)].filter(Boolean).join('; ')}</dd></div>
        </dl>
        {record?.cost_discussions_usd != null && <Discussions project={record.id} now={now} />}
        {record && <TaskActs r={record} projects={projects} records={records} className="wk-head-acts" />}
        {p.acceptance.length > 0 && <details className="wk-accept"><summary>What done means</summary><ul>{p.acceptance.map((a, i) => <li key={i}>{a}</li>)}</ul></details>}
      </header>
      {starters.length > 1 && (
        <div className="wk-tools" role="group" aria-label="Show only what was asked for by">
          <span className="simple-eyebrow">Asked for by</span>
          {starters.map(([s, n]) => <button key={s} type="button" className="wk-chip" aria-pressed={by.has(s)} title={s === 'theseus' ? 'marked as started by Theseus' : s === 'unknown' ? 'older records carry no mark, so this can include Theseus’s own' : undefined}
            onClick={() => setBy((b) => { const x = new Set(b); if (!x.delete(s)) x.add(s); return x })}>{STARTER_WORDS[s]} <span className="num">{n}</span></button>)}
        </div>
      )}
      {!over && <AddLine to={p.id} label={`Add a task to ${p.title}`} placeholder="Add a task" />}
      {!gone.some((x) => x.did === last) && <Said except={[sel, p.id]} className="wk-said" />}
      <div className="wk-course" data-ordered="">
        {gone.filter((x) => !groups.some((g) => g.id === x.g)).map((x) => <Gone key={x.id} x={x} />)}
        {groups.map((x) => (
          <div key={x.id} className="contents">
            {today === x.id && <Today now={now} />}
            <GroupView gone={gone.filter((y) => y.g === x.id)} g={{ ...x, rows: x.rows.filter(keep), finished: x.finished.filter(keep) }} next={next?.at === x.dueMs && next?.title === x.title} now={now} sel={sel} beside={beside} folds={folds} onPick={onPick} filtered={by.size > 0} c={c} />
            {today === 'end' && lastDated === x.id && <Today now={now} />}
          </div>
        ))}
        {!groups.length && <Empty icon={FolderKanban}>Nothing is in this project yet.</Empty>}
        {(show.tasks_more ?? 0) > 0 && <p className="wk-quiet wk-inset">{show.tasks_more} older {show.tasks_more === 1 ? 'run' : 'runs'} of this project {show.tasks_more === 1 ? 'is' : 'are'} not listed here. The search finds them.</p>}
      </div>
      <Bulk chosen={chosen} projects={projects} records={records} onClear={c.clear} />
    </Panel>
  )
}

const COST_WHOLE = 'What its record keeps: every run of its tasks and every discussion about it, each counted once. A task that a discussion started counts as a task. Until that is there, what the runs listed here cost.'

/** How many open tasks there are to choose from. */
const g0 = (groups: readonly Group[]): number => groups.flatMap((g) => g.rows).filter((r) => r.kind === 'entry' && r.entry.record && !r.entry.task && !isOver(r.entry.stand)).length

interface GoneOf { id: string; g: string; i: number; e: Entry; did: SaidOf }
/** In the place of a task that was moved out of what is looked at: where it went, the way there, and the way back. */
function Gone({ x }: { x: GoneOf }) {
  const { undo, busy, past } = usePlan()
  const go = useContext(GoTo)
  return (
    <div className="wk-gone" role="status" data-gone={x.id}>
      <FolderInput size={14} aria-hidden /><span>“{nameOf(x.e)}” is now {x.e.place!.id === INBOX && 'in the '}<At place={x.e.place!} of={x.id} /></span>
      {go && <button type="button" className="pl-link" onClick={() => go({ id: x.id, words: x.e.place!.words })}>Show it</button>}
      {x.did.undo && !past && <button type="button" className="pl-link" disabled={busy} onClick={() => void undo(x.did.undo!)}><Undo2 size={12} aria-hidden /> Undo</button>}
    </div>
  )
}

const entriesIn = (r: Row): Entry[] => (r.kind === 'entry' ? [r.entry] : r.kind === 'runs' ? r.runs : r.panel.roles.flatMap((x) => [x.newest.entry, ...x.earlier.map((t) => t.entry)]))

const Today = ({ now }: { now: number }) => <div className="wk-today" role="separator" aria-label={`today, ${monthDay(now)}`}><span>Today, {monthDay(now)}</span></div>

function GroupView({ g, gone, next, now, sel, beside, folds, onPick, filtered, c }: { c: Choosing; g: Group; gone: readonly GoneOf[]; next: boolean; now: number; sel: string | null; beside: string | null; folds: Folds; onPick: (id: string) => void; filtered: boolean }) {
  const holds = (r: Row) => entriesIn(r).some((e) => e.id === sel)
  const open = opensAt(g, folds) || [...g.rows, ...g.finished].some(holds)
  const over = folds.over.has(g.id) || g.finished.some(holds) || (g.rows.length === 0 && g.finished.length <= 3)
  const at = g.record ? (g.done ? 'done' : g.over ? 'over' : g.late ? 'late' : next ? 'next' : 'later') : 'none'
  const rows = (list: Row[]) => list.map((r) => (r.kind === 'entry' ? <EntryRow key={r.key} r={r} now={now} sel={sel} beside={beside} onPick={onPick} c={c} /> : r.kind === 'runs' ? <RunsRow key={r.key} r={r} now={now} sel={sel} beside={beside} onPick={onPick} c={c} /> : <PanelRows key={r.key} r={r} sel={sel} beside={beside} onPick={onPick} />))
  return (
    <section className="wk-group" data-at={at} aria-label={g.title}>
      <div className="wk-group-h" data-into={g.record && !g.over ? g.id : undefined} data-stone="">
        <i className="wk-station" aria-hidden />
        {g.record
          ? <button type="button" className="wk-group-t" data-id={g.id} aria-current={sel === g.id ? 'true' : undefined} onClick={() => onPick(g.id)} title="Open the milestone"><KindTile kind="milestone" /><span>{g.title}</span></button>
          : <span className="wk-group-t"><span>{g.title}</span></span>}
        {g.items > 0 && <span className="num wk-n">{g.itemsDone}/{g.items}</span>}
        {g.stand && ['needs', 'failed', 'stopped', 'working', 'blocked'].includes(g.stand) && <State stand={g.stand} />}
        {g.dueMs != null && <span className="wk-group-d">{monthDay(g.dueMs)}<span className="wk-group-in">{g.done ? 'done' : g.over ? '' : dayWords(g.dueMs, now)}</span></span>}
        <button type="button" className="wk-group-f" aria-expanded={open} aria-label={`${open ? 'Fold' : 'Open'} ${g.title}`} onClick={() => folds.flip('turned', g.id)}><ChevronRight size={14} aria-hidden className="wk-chev" /></button>
      </div>
      {!open && gone.map((x) => <Gone key={x.id} x={x} />)}
      {open && (
        <div className="wk-rows">
          {[...gone].sort((a, b) => a.i - b.i).reduce((l, x, k) => { l.splice(Math.min(x.i + k, l.length), 0, <Gone key={`gone:${x.id}`} x={x} />); return l }, rows(g.rows))}
          {!g.rows.length && !g.finished.length && <p className="wk-quiet">{filtered ? 'Nothing here was started by those you chose.' : g.over ? 'It is over, and no tasks are kept under it.' : 'No tasks under it yet.'}</p>}
          {g.finished.length > 0 && !over && <button type="button" className="wk-more" onClick={() => folds.flip('over', g.id)}>{g.finished.length} finished</button>}
          {over && rows(g.finished)}
          {over && folds.over.has(g.id) && <button type="button" className="wk-more" onClick={() => folds.flip('over', g.id)}>Hide the finished</button>}
        </div>
      )}
    </section>
  )
}

/** The lines that tie a row to what it is under. */
const Ties = ({ of }: { of?: Tie[] }) => (of ? <span className="wk-ties" aria-hidden>{of.map((t, i) => <i key={i} data-tie={t} />)}</span> : null)

function EntryRow({ r, now, sel, beside, onPick, c }: { c: Choosing; r: Extract<Row, { kind: 'entry' }>; now: number; sel: string | null; beside: string | null; onPick: (id: string) => void }) {
  const e = r.entry
  const moved = usePlanSaid((s) => !!s.touched[e.id]?.moved)
  const say = r.after.length && !isOver(e.stand) ? `after ${r.after.map((a) => `“${a.title}”`).join(', ')}` : isOver(e.stand) && e.stand !== 'failed' ? undefined : e.line
  const line = useLine(e.task ? undefined : e.record)
  return (
    <div className="wk-tied" {...line} style={{ '--d': r.depth } as React.CSSProperties} data-moved={moved ? '' : undefined}>
      <Ties of={r.ties} />
      <Tick e={e} c={c} />
      <button type="button" className="wk-row" data-id={e.id} data-stand={e.stand} data-over={isOver(e.stand) ? '' : undefined} aria-current={sel === e.id ? 'true' : undefined} data-beside={beside === e.id ? '' : undefined}
        {...kindOf(e.kind)} onClick={() => onPick(e.id)} title={e.task ? starterLine(e) : undefined}>
        <KindTile kind={e.kind} />
        <span className="wk-row-t"><span>{nameOf(e)}</span><span className="wk-row-s"><State of={e} className="wk-st-in" />{[besideOf(e), say].filter(Boolean).join(' · ')} <Soon e={e} now={now} />{e.record?.due_at_ms != null && !e.task && !isOver(e.stand) && e.stage?.stage !== 'scheduled' && <span className={cn(e.late && 'text-wait')}> due {monthDay(e.record.due_at_ms)}</span>}{e.waits && e.waits !== say && e.stand !== 'needs' && e.stand !== 'blocked' && <span className="text-wait"> {e.waits}</span>}</span></span>
        <State of={e} className="wk-row-w" />
        <span className="wk-row-d"><When e={e} now={now} /></span>
        <span className="wk-row-c"><Money v={e.costUsd} /></span>
      </button>
      {e.stage && !isOver(e.stand) && <Grip />}
      {e.stand !== 'needs' && !e.waits && <Quick r={e.record} stage={e.stage} more={e.more} />}
    </div>
  )
}

/** The ended runs of a task, behind one line: what came of them is there when it is asked for. */
function RunsRow({ r, ...p }: { r: Extract<Row, { kind: 'runs' }>; now: number; sel: string | null; beside: string | null; onPick: (id: string) => void; c: Choosing }) {
  const [open, setOpen] = useState(false)
  const shown = open || r.runs.some((e) => e.id === p.sel)
  return (
    <>
      <div className="wk-tied" style={{ '--d': r.depth } as React.CSSProperties}><Ties of={r.ties} /><button type="button" className="wk-runs" aria-expanded={shown} onClick={() => setOpen(!open)}><ChevronRight size={12} aria-hidden className="wk-chev" />{r.runs.length} {r.runs.length === 1 ? 'run' : 'runs'}</button></div>
      {shown && r.runs.map((e) => <EntryRow key={e.id} r={{ kind: 'entry', key: e.id, depth: r.depth, entry: e, after: [] }} {...p} />)}
    </>
  )
}

/** A panel as one thing: its heading, then its roles in the order they run, the newest round of each. */
export function PanelRows({ r, sel, beside, onPick }: { r: Extract<Row, { kind: 'panel' }>; sel: string | null; beside: string | null; onPick: (id: string) => void }) {
  const p = r.panel
  const all = p.roles.flatMap((x) => [x.newest, ...x.earlier])
  const out = all.filter((t) => r.outside.has(t.id)).length
  const here = (list: typeof all) => list.filter((t) => !r.outside.has(t.id)).reduce((n, t) => n + (t.spentUsd ?? 0), 0)
  return (
    <div className="wk-tied" style={{ '--d': r.depth } as React.CSSProperties}>
      <Ties of={r.ties} />
      <div className="wk-panel" data-state={p.state} {...kindOf('panel')}>
        <div className="wk-panel-h"><KindTile kind="panel" /><span className="wk-row-t"><span>{p.title}</span><span className={cn('wk-row-s', p.state === 'needs_you' && 'text-wait')}>{standing(p)}{out > 0 && <> · {out} of its {all.length} runs {out === 1 ? 'is' : 'are'} not listed in this project, and not in this sum</>}</span></span><span className="wk-row-c"><Money v={out > 0 ? here(all) : p.spentUsd} /></span></div>
        {p.roles.map((x) => {
          const e = x.newest.entry
          return (
            <button key={x.role} type="button" className="wk-row wk-role" data-id={e.id} data-stand={e.stand} aria-current={sel === e.id || x.earlier.some((t) => t.id === sel) ? 'true' : undefined} data-beside={beside === e.id ? '' : undefined} {...kindOf('role')} onClick={() => onPick(e.id)}>
              <KindTile kind="role" />
              <span className="wk-row-t"><span>{lead(x.role, x.newest.panel?.round ?? 1)}</span><span className="wk-row-s"><State of={e} className="wk-st-in" />{e.line}</span></span>
              <State of={e} className="wk-row-w" />
              <span className="wk-row-c">{[x.newest, ...x.earlier].every((t) => r.outside.has(t.id)) ? 'elsewhere' : <Money v={here([x.newest, ...x.earlier])} />}</span>
            </button>
          )
        })}
      </div>
    </div>
  )
}
