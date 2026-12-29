// The inspector (theseus-jid7t.3, .6): the selection's facts and verbs. A task's or conversation's card whole, with its
// questions answered in place (`ConfirmCard`), its verbs, its numbers, Live (its narrative, the model's words, its
// running job's output), its last turns with the composer, its Record and what stands for it; a job's command, eta and
// followed output; a queue item's full card.
import { KindWord } from '@/components/KindTile'
import { kindOfRow } from './kindof'
import { Link } from 'react-router'
import { Box, CircleStop, ExternalLink, Lock, MousePointerClick, OctagonX, Pause, Play } from 'lucide-react'
import type { CalendarEvent, CalendarWindow, ConfirmRequest, JobStopResult, NeedsReason, ProjectAttachmentsResult, ProjectAttachResult, ProjectListResult, TaskListResult, TaskRecord } from '@protocol'
import { useRpc } from '@/lib/rpc'
import { Fragment, useEffect, useState } from 'react'
import { ConfirmCard } from '@/components/ConfirmCard'
import { FilingOf } from '@/components/Filing'
import { fileCall, projectWords } from '@/lib/filed'
import { Pill, StatePill } from '@/components/ui'
import { cn, usd } from '@/lib/format'
import { rowGroups, type OpsRow } from './board'
import { reviewOf } from './review'
import { Told } from './TaskGroup'
import { cardFacts, lifeWords, reportFacts, type CardFacts } from './facts'
import { reportTextOf } from '@/lib/taskboard'
import type { QueueItem } from './queue'
import { Answers } from './Queue'
import { useOpsAct } from './act'
import { TWICE_MS } from './keys'
import { useOpsUi } from './ui'
import { ActBtn } from './ActBtn'
import { EventDetail } from './EventDetail'
import { Facts, RecordBlock, Section, StandingBlock } from './InspectorSections'
import { JoinPane } from './JoinPane'
import { Live } from './Live'
import { bodyOf, carriedWords, dismissOf, jobFacts, jobStoppable, NONE_KEYS, NONE_WORDS, recordFacts, isEndedRecord, runAgainOf, runningJob, stepView, taskFacts } from './sections'
import type { Bucket } from './address'
import { StickyChip } from './ModelMenu'
import { BudgetSheet, RehomeSheet, RescheduleSheet } from './TaskSheets'
import { targetOf, verbEntries } from './palette'
import { isRunning } from './state'
import { useRunEntry } from './useRunEntry'
import { Horizon } from '../simple/ops/Horizon'
import { ProjectTasks } from '../simple/ops/ProjectTasks'
import { TaskActs } from '../plan/Acts'
import { needOfItem, needOfRow, runOfItem, runOfRow } from './needs'
import { NeedsWhyOf } from './NeedsWhy'
import { Order } from '@/plan/Order'

const ALL = { all: true }
const NONE: ProjectListResult['projects'] = []

/** What the inspector needs of the page beyond the selection. */
export interface InspectorCx {
  records: readonly TaskRecord[]
  /** How each task of his stands, by the daemon's one answer. */
  stages?: TaskListResult['stages']
  /** Why each thing that waits for him does, and what is suggested. */
  needs?: TaskListResult['needs']
  rows: readonly OpsRow[]
  /** Open the model or mode menu on that session. */
  onMenu: (m: 'model' | 'mode', sid: string) => void
  /** The parent's row, when the selection reports to one (`p`). */
  onParent: (sessionId: string) => void
  /** Join a session by its id (the Join pane). */
  onJoin: (id: string) => void
  /** The id in the Join pane: its session's composer is there, so the inspector keeps no second one. */
  joined: string | null
}

export type Selection =
  | { kind: 'row'; row: OpsRow }
  | { kind: 'item'; item: QueueItem }
  | { kind: 'mark'; key: string }
  // ops-timeline (theseus-jid7t.5): a calendar event, drawn redacted when the page is.
  | { kind: 'event'; ev: CalendarEvent; cal: CalendarWindow; redact: boolean }
  // `counts` and `onFilter` make the empty panel's counts links; both absent, only its words.
  | { kind: 'none'; counts?: ReadonlyArray<{ b: Bucket; label: string; n: number }>; onFilter?: (b: Bucket) => void }

export function Inspector({ sel, confirms, past, now, cx }: { sel: Selection; confirms: readonly ConfirmRequest[]; past: number | null; now: number; cx: InspectorCx }) {
  if (sel.kind === 'item') return <ItemWhole i={sel.item} past={past} cx={cx} />
  if (sel.kind === 'row' && bodyOf(sel.row) === 'job') return <JobWhole r={sel.row} now={now} need={past === null ? needOfRow(cx.needs ?? {}, sel.row) : undefined} />
  if (sel.kind === 'row' && bodyOf(sel.row) === 'step') return <StepWhole r={sel.row} confirms={confirms.filter((c) => c.session_id === sel.row.sessionId)} past={past} now={now} cx={cx} />
  if (sel.kind === 'row') return <RowWhole r={sel.row} confirms={confirms.filter((c) => c.session_id === sel.row.sessionId)} past={past} now={now} cx={cx} />
  if (sel.kind === 'event') return <EventDetail ev={sel.ev} cal={sel.cal} redact={sel.redact} />
  if (sel.kind === 'mark') return <Hint>The selected mark’s panel, with its verbs, is under the week strip.</Hint>
  return <NoneWhole sel={sel} />
}

/** Nothing selected: what to do, the counts (each sets its filter), and the keys. */
function NoneWhole({ sel }: { sel: Extract<Selection, { kind: 'none' }> }) {
  return (
    <div className="flex flex-col gap-3 p-4 text-[12px] text-ink-faint" data-testid="inspector-none">
      <p className="flex items-center gap-2"><MousePointerClick size={16} className="shrink-0 text-gold" />{NONE_WORDS}</p>
      {sel.counts && sel.counts.length > 0 && (
        <Section title="Now">
          <ul className="flex flex-wrap gap-1.5">
            {sel.counts.map((c) => <li key={c.b}><button type="button" onClick={() => sel.onFilter?.(c.b)} className="num rounded-full px-2 py-0.5 text-ink ring-1 ring-line hover:bg-white/[0.06]" title={`show only ${c.label}`}>{c.n} {c.label}</button></li>)}
          </ul>
        </Section>
      )}
      <Section title="Keys"><dl className="grid grid-cols-[auto_1fr] gap-x-3 gap-y-0.5">{NONE_KEYS.map((k) => <Fragment key={k.keys}><dt><span className="kbd">{k.keys}</span></dt><dd>{k.words}</dd></Fragment>)}</dl></Section>
    </div>
  )
}

function Hint({ children }: { children: React.ReactNode }) {
  return <div className="flex flex-col items-center gap-2 px-4 py-10 text-center text-[12px] text-ink-faint">{children}</div>
}

function ItemWhole({ i, past, cx }: { i: QueueItem; past: number | null; cx: InspectorCx }) {
  return (
    <div className="p-2.5">
      <div className="mb-1 font-display text-[10.5px] font-bold uppercase tracking-[0.08em] text-gold">Needs you · {i.owner}</div>
      <div className="mb-2 text-[13px] text-ink">{i.title}</div>
      <ItemAnswers i={i} cx={cx} past={past} note={null} onNote={() => {}} />
    </div>
  )
}

/** Why an item waits and what is suggested, over its answers. A change to a task whose question has gone has none to give:
 *  the task's own buttons settle it. */
export function ItemAnswers({ i, cx, past, note, onNote }: { i: QueueItem; cx: Pick<InspectorCx, 'needs' | 'stages' | 'records'>; past: number | null; note: string | null; onNote: Parameters<typeof Answers>[0]['onNote'] }) {
  const need = past === null ? needOfItem(cx.needs ?? {}, i) : undefined
  const gone = need && i.proposal && !i.confirm ? i.proposal.record : undefined
  const projects = cx.records.filter((t) => t.kind === 'project' && !isEndedRecord(t.state))
  if (gone && !gone.session) return <TaskActs r={gone} stage={cx.stages?.[gone.id]} projects={projects} records={cx.records} need={need} />
  return (
    <div className="flex flex-col gap-2">
      {need && <NeedsWhyOf need={need} of={{ run: runOfItem(i), name: i.owner }} />}
      {!gone && <Answers i={i} whole note={note} onNote={onNote} past={past} said={need?.press?.act} />}
    </div>
  )
}

/** A finished task's whole report, open: what it said comes first, and its transcript is under it (issue 156). */
function WholeReport({ r }: { r: OpsRow }) {
  const read = useRpc<{ nodes: { kind: string; text?: string | null }[] }>('session.history', { session_id: r.id, n: 3 }, 0, { enabled: r.state === 'done' || r.state === 'complete' })
  const text = read.data && reportTextOf(read.data.nodes)
  if (!text) return null
  return <pre className="max-h-[60vh] overflow-auto whitespace-pre-wrap break-words rounded-md bg-black/25 p-2.5 font-sans text-[12.5px] leading-relaxed text-ink ring-1 ring-line" data-testid="whole-report">{text}</pre>
}

/** An ended task's report, labelled for what it is (`reportFacts`): `report (complete)` when the line is all of it, else
 *  its first line with the whole report one click away. The whole is read from the task's session, the last message it
 *  ended with, only for the selected card. */
function ReportField({ r, f }: { r: OpsRow; f: CardFacts }) {
  const line = r.task?.reportLine
  const read = useRpc<{ nodes: { kind: string; text?: string | null }[] }>('session.history', { session_id: r.id, n: 3 }, 0, { enabled: f.report !== undefined && line !== undefined })
  const [open, setOpen] = useState(false)
  if (f.report === undefined) return null
  const rf = reportFacts(line, read.data ? reportTextOf(read.data.nodes) ?? null : undefined)
  if (!rf) return <><dt className="text-ink-faint">report</dt><dd className="text-ink-dim">{f.report}</dd></>
  return (
    <>
      <dt className="text-ink-faint">{rf.label}</dt>
      <dd className="text-ink-dim">
        {rf.line}
        {rf.more && <button onClick={() => setOpen(!open)} aria-expanded={open} className="ml-2 text-live hover:underline">{open ? 'hide the full report' : 'full report'}</button>}
        {open && rf.full && <pre className="mt-1 max-h-72 overflow-auto whitespace-pre-wrap rounded-md bg-black/25 p-2 font-sans text-[11.5px] text-ink ring-1 ring-line" data-testid="full-report">{rf.full}</pre>}
      </dd>
    </>
  )
}

/** A board row whole: the card's every field, its questions answered in place, and its verbs. */
function RowWhole({ r, confirms, past, now, cx }: { r: OpsRow; confirms: readonly ConfirmRequest[]; past: number | null; now: number; cx: InspectorCx }) {
  const { busy, act, post, settle, on } = useOpsAct()
  const say = useOpsUi((x) => x.say)
  const runEntry = useRunEntry()
  const [sheet, setSheet] = useState<'rehome' | 'reschedule' | 'budget' | null>(null)
  const f = cardFacts(r, past ?? now)
  // Its money as the board has it now, else as the list last said it.
  const money = r.view?.cost ?? (r.task?.info ? { spent_usd: r.task.info.spent_usd, limit_usd: r.task.info.limit_usd } : undefined)
  const lifeEntries = verbEntries([targetOf(r)], { profiles: [], prices: new Map() }).filter((e) => ['retire', 'reopen'].includes(e.id) && !e.grey)
  const info = r.task?.info
  const running = isRunning(r.view?.state, r.session?.execution_state)
  // `execution.stop` is a conversation's; a task is stopped by `task.cancel`.
  const ended = r.bucket === 'ended'
  const done = reviewOf(r, rowGroups(cx.rows))
  const again = runAgainOf(r, cx.records)
  const projects = cx.records.filter((t) => t.kind === 'project' && !isEndedRecord(t.state))
  const { data: under } = useRpc<ProjectAttachmentsResult>('project.attachments', { session: r.sessionId }, 0, { enabled: r.kind === 'task' && !!r.sessionId && !ended && projects.length > 0 })
  const filed = under?.conversations[0]
  const need = past === null ? needOfRow(cx.needs ?? {}, r) : undefined
  const exe = r.kind === 'conversation' ? r.view?.id ?? r.session?.execution_id : undefined
  return (
    <div className="flex flex-col gap-2 p-2.5" data-testid="inspector-row">
      <div className="flex items-center gap-1.5">
        {f.paused ? <Pill tone="wait">{f.pill}</Pill> : <StatePill state={f.pill} />}
        <KindWord kind={kindOfRow(r, cx.rows)} className="!text-[12px]" />
        {r.data && r.data !== 'open' && <Pill tone="wait" title="content label; it does not restrict model origin"><Lock size={10} /> {r.data}</Pill>}
        {f.links.map((l, i) => {
          const cls = cn('flex items-center gap-1 text-[11.5px] text-live hover:underline', i === 0 && 'ml-auto')
          const title = i === 0 ? `o: ${l.title}` : l.title
          return l.external
            ? <a key={l.label} href={l.href} target="_blank" rel="noreferrer noopener" className={cls} title={title}>{l.label} <ExternalLink size={11} /></a>
            : <Link key={l.label} to={l.href} className={cls} title={title}>{l.label} <ExternalLink size={11} /></Link>
        })}
      </div>
      <div className={r.kind === 'conversation' ? 'font-display text-[15px] font-bold tracking-[0.02em] text-ink' : 'text-[14px] font-semibold text-ink'}>{f.title}</div>
      {need && <NeedsWhyOf need={need} of={{ run: runOfRow(r), record: r.record?.id, version: r.record?.version, name: `“${f.title}”` }} />}
      {f.told && <Told t={f.told} by={f.startedBy} />}
      {f.told && <WholeReport r={r} />}
      <dl className="grid grid-cols-[auto_1fr] gap-x-3 gap-y-0.5 text-[11.5px]">
        {f.model && <><dt className="text-ink-faint">model</dt><dd className="num text-model">◇ {f.model}{r.view?.moved_to ? ' (moved by a checkpoint)' : ''}{r.sessionId && <span className="ml-1.5"><StickyChip sessionId={r.sessionId} /></span>}</dd></>}
        {f.place && <><dt className="text-ink-faint">place</dt><dd className="num text-ink" title={f.placeTip}>{f.place}</dd></>}
        {f.progress && <><dt className="text-ink-faint">progress</dt><dd className="num text-ink">{f.progress}</dd></>}
        {f.doing && <><dt className="text-ink-faint">doing</dt><dd className="text-ink-dim">{f.doing}</dd></>}
        {f.due && <><dt className="text-ink-faint">due</dt><dd className="num text-think">{f.due}</dd></>}
        {f.waitsOn && <><dt className="text-ink-faint">waits</dt><dd className="text-ink-dim">{f.waitsOn}</dd></>}
        {!f.told && f.startedBy && <><dt className="text-ink-faint">who</dt><dd className="text-ink-dim">{f.startedBy}</dd></>}
        {!f.told && f.outcome && <><dt className="text-ink-faint">outcome</dt><dd className="text-fault">{f.outcome}</dd></>}
        {!f.told && <ReportField r={r} f={f} />}
        {info && money && <><dt className="text-ink-faint">spend</dt><dd className="num text-money">{usd(money.spent_usd)} of {usd(money.limit_usd)}</dd></>}
        <dt className="text-ink-faint">changed</dt><dd className="num text-ink-dim">{f.activity}</dd>
        <dt className="text-ink-faint">id</dt><dd className="num text-ink-faint" title={r.id}>{f.short}</dd>
      </dl>
      {r.sessionId && r.kind === 'conversation' && <FilingOf sessionId={r.sessionId} />}
      {f.question && <div className="rounded-md bg-black/25 px-2 py-1.5 text-[12px] text-ink ring-1 ring-wait/30">? {f.question}</div>}
      <div className="flex flex-wrap gap-1.5">
        {f.pause && <ActBtn verb="pause" on={on} tone="wait" busy={busy === r.id} onClick={() => act('pause', r.id, r.paused ? 'task.resume' : 'task.pause', { task: r.id })}>{r.paused ? <><Play size={11} /> P · Resume</> : <><Pause size={11} /> P · Pause</>}</ActBtn>}
        {running && exe && <ActBtn verb="stop" on={on} tone="wait" busy={busy === `${exe}:stop`} onClick={() => act('stop', `${exe}:stop`, 'execution.stop', { execution_id: exe }, 'Stop its running turn?')}><CircleStop size={11} /> s s · Stop the turn</ActBtn>}
        {running && exe && <ActBtn verb="stop_all" on={on} tone="fault" busy={busy === `${exe}:all`} onClick={() => act('stop_all', `${exe}:all`, 'execution.stop', { execution_id: exe, tasks: true }, 'Stop its turn, and cancel every task under it?')}><OctagonX size={11} /> S · Stop all</ActBtn>}
        {f.stop && <ActBtn verb="cancel" on={on} tone="fault" busy={busy === `${r.id}:cancel`} onClick={() => act('cancel', `${r.id}:cancel`, 'task.cancel', { task: r.id }, `Stop task ${f.short} (${f.title})? Its jobs stop, and it reports that it was cancelled.`)}><OctagonX size={11} /> c c · Cancel</ActBtn>}
        {need?.press?.act !== 'dismiss' && dismissOf(r) && <ActBtn verb="dismiss" on={on} tone="fault" busy={busy === `${r.id}:dismiss`} onClick={() => act('dismiss', `${r.id}:dismiss`, dismissOf(r)!.method, dismissOf(r)!.params)} title="you have seen it: it stops asking for you here, and its record stays">d · Dismiss</ActBtn>}
        {done && <ActBtn verb="reviewed" on={on} tone="ok" busy={busy === `${r.id}:reviewed`} onClick={() => act('reviewed', `${r.id}:reviewed`, done.method, done.params)} title="it leaves every list, here, in the terminal and on Discord; its record stays">v · Reviewed</ActBtn>}
        {r.sessionId && <ActBtn verb="join" on={on} tone="live" onClick={() => cx.onJoin(r.sessionId!)} title={ended ? 'i: write to the conversation that started it, about it' : 'i: talk to it in the Join pane'}>{r.kind === 'task' ? (ended ? 'i · Follow up' : 'i · Message it') : 'i · Join'}</ActBtn>}
        {again && <ActBtn verb="run_again" on={on} tone="live" busy={busy === `${r.id}:again`} onClick={() => act('run_again', `${r.id}:again`, 'task.start', again, `Run “${f.title}” again? A new task starts from the same brief, with a budget of its own.`)} title="a new task from the same brief">Run again…</ActBtn>}
        {r.kind === 'task' && r.sessionId && !ended && projects.length > 0 && (
          <select aria-label="File its new work under a project" disabled={!on('attach') || !filed} title={filed && `its own new work goes to: ${projectWords(filed.project).name}`} value="" onChange={(e) => { if (e.target.value && filed) void post<ProjectAttachResult>('attach', 'project.attach', fileCall(filed, e.target.value)).then((a) => say(a.said), (x: Error) => say(x.message)).finally(settle) }}
            className="max-w-full rounded-md bg-white/5 px-1.5 py-1 text-[11.5px] text-ink-dim ring-1 ring-line">
            <option value="">File its new work under…</option>
            {projects.map((p) => <option key={p.id} value={p.id}>{p.title}</option>)}
          </select>
        )}
        {r.sessionId && <ActBtn verb="model_menu" on={on} tone="model" onClick={() => cx.onMenu('model', r.sessionId!)} title="m: the model for this session"><Box size={11} /> m · Model</ActBtn>}
        {(r.kind === 'conversation' || r.kind === 'task') && r.sessionId && <ActBtn verb="mode_menu" on={on} tone="idle" onClick={() => cx.onMenu('mode', r.sessionId!)} title="M: Ask, Edits, Plan, Auto (a task has a mode of its own)">M · Mode</ActBtn>}
        {r.task?.info?.parent_session_id && <ActBtn verb="inspect" on={on} tone="idle" onClick={() => cx.onParent(r.task!.info!.parent_session_id)} title="p: its parent">p · Parent</ActBtn>}
        {r.kind === 'wake' && <ActBtn verb="cancel_wake" on={on} tone="fault" busy={busy === `${r.id}:x`} onClick={() => act('cancel_wake', `${r.id}:x`, 'wake.cancel', { wake: r.id }, `Cancel the wake “${f.title}”?`)}><OctagonX size={11} /> x · Cancel</ActBtn>}
        {lifeEntries.map((e) => <ActBtn key={e.id} verb="session_life" on={on} tone="idle" onClick={() => void runEntry(e)}>{e.label}</ActBtn>)}
        {r.kind === 'task' && r.task?.info && f.stop && <ActBtn verb="rehome" on={on} tone="think" onClick={() => setSheet('rehome')} title="move where its report goes (asks)">Re-home…</ActBtn>}
        {r.kind === 'task' && money && f.stop && <ActBtn verb="budget" on={on} tone="model" onClick={() => setSheet('budget')} title="give it more to spend, or less; what it has spent counts in it">Budget…</ActBtn>}
        {r.kind === 'task' && r.column === 'scheduled' && <ActBtn verb="reschedule" on={on} tone="think" onClick={() => setSheet('reschedule')} title="change when it starts">Reschedule…</ActBtn>}
      </div>
      {confirms.map((c) => <ConfirmCard key={c.correlation_id} c={c} here past={past ?? undefined} />)}
      {sheet === 'rehome' && <RehomeSheet task={r.id} title={f.title} home={r.task?.info?.parent_session_id} onClose={() => setSheet(null)} />}
      {sheet === 'budget' && money && <BudgetSheet task={r.id} title={f.title} spent={money.spent_usd} limit={money.limit_usd} onClose={() => setSheet(null)} />}
      {sheet === 'reschedule' && <RescheduleSheet task={r.id} title={f.title} startsAt={r.dueMs} onClose={() => setSheet(null)} />}
      {(r.kind === 'task' || r.kind === 'conversation') && <Sections r={r} cx={cx} now={now} />}
    </div>
  )
}

/** A step or a plan (a task record): its noun and state, where it hangs, what is in it, its words and history, and the
 *  task that carries it. What the owner does to it is what he does to it on Work, with the same buttons (issue 157). */
function StepWhole({ r, confirms, past, now, cx }: { r: OpsRow; confirms: readonly ConfirmRequest[]; past: number | null; now: number; cx: InspectorCx }) {
  const v = stepView(r, cx.rows, past ?? now)
  const rec = recordFacts(r.record ?? cx.records.find((t) => t.id === r.recordId), now)
  const { on } = useOpsAct()
  const select = cx.onParent // the page's `pick`: a plan's child, a breadcrumb or a dependency
  // A project is a long-horizon task: its plan, next steps and what it waits on, with the change the daemon offers (issue 17).
  const proj = r.record?.kind === 'project' ? r.record : cx.records.find((t) => t.id === r.recordId && t.kind === 'project')
  const mine = r.record ?? cx.records.find((t) => t.id === r.recordId)
  // As the daemon tells them: how far each is, and whether Theseus takes its next task by itself.
  const listed = useRpc<ProjectListResult>('project.list', ALL, 0, { enabled: !!mine && past === null }).data?.projects
  const projects = listed ?? NONE
  const life = lifeWords(r, now)
  const need = past === null ? needOfRow(cx.needs ?? {}, r) : undefined
  const acts = mine && past === null && <TaskActs r={mine} stage={cx.stages?.[mine.id]} projects={projects} records={cx.records} need={need} />
  return (
    <div className="flex flex-col gap-2 p-2.5" data-testid="inspector-step">
      <div className="flex items-center gap-1.5">
        <Pill tone={r.bucket === 'needs' ? 'wait' : undefined}><span aria-hidden>{v.glyph}</span> {v.stateWord}</Pill>
        <span className="num text-[10.5px] text-ink-faint">{v.noun} · {v.short}</span>
      </div>
      <div className="text-[14px] font-semibold text-ink">{r.title}</div>
      {need && acts}
      {life && <div className="num text-[11px] text-ink-faint" data-testid="inspector-life">{life}</div>}
      {v.crumbs.length > 0 && <nav aria-label="where it hangs" className="flex flex-wrap items-center gap-1 text-[11.5px] text-ink-faint">{v.crumbs.map((c, i) => <Fragment key={`${c.id ?? c.title}${i}`}>{i > 0 && <span>›</span>}{c.id ? <button type="button" onClick={() => select(c.id!)} className="text-live hover:underline">{c.title}</button> : <span>{c.title}</span>}</Fragment>)}</nav>}
      {!need && acts}
      {mine && past === null && <Order r={mine} records={cx.records} className="pl-row pl-rest pl-order" />}
      {v.progress && (
        <Section title={`${v.progress.n} of ${v.progress.m} closed`}>
          <ul className="flex flex-col gap-0.5 text-[12px]">{v.children.map((c) => <li key={c.id}><button type="button" onClick={() => select(c.id)} className={cn('flex w-full items-baseline gap-2 text-left hover:underline', c.closed ? 'text-ink-faint' : 'text-ink')}><span aria-hidden>{c.glyph}</span><span className="min-w-0 flex-1 truncate">{c.title}</span><span className="num text-[10.5px] text-ink-faint">{c.stateWord}</span></button></li>)}</ul>
        </Section>
      )}
      {proj && <Horizon project={proj.id} now={now} onPick={select} />}
      {proj && <ProjectTasks project={proj.id} now={now} onPick={select} />}
      {rec && <Section title="Record"><RecordBlock f={rec} /></Section>}
      {r.record?.deps.length ? <Section title="Waits on"><ul className="flex flex-wrap gap-1.5 text-[11.5px]">{r.record.deps.map((d) => <li key={d}><button type="button" onClick={() => select(d)} className="num text-live hover:underline">{d}</button></li>)}</ul></Section> : null}
      {v.history.length > 0 && <Section title="History" hint={v.ledger && <Link className="text-live" to={v.ledger}>its ledger rows</Link>}><Facts lines={v.history} /></Section>}
      {!v.task && confirms.map((c) => <ConfirmCard key={c.correlation_id} c={c} here past={past ?? undefined} />)}
      {v.task ? <RowWhole r={v.task} confirms={confirms.filter((c) => c.session_id === v.task!.sessionId)} past={past} now={now} cx={cx} />
        : <Section title="Carried by"><div className="flex flex-wrap items-center gap-2 text-[12px] text-ink">{carriedWords(v)}{v.carrier?.id && cx.rows.find((x) => x.id === v.carrier!.id)?.sessionId && <ActBtn verb="join" on={on} tone="live" onClick={() => cx.onJoin(cx.rows.find((x) => x.id === v.carrier!.id)!.sessionId!)} title="i: talk to it in the Join pane">i · Join</ActBtn>}</div></Section>}
    </div>
  )
}

/** A task's or conversation's sections: facts, Live, the last turns with the composer, Record, Standing. */
function Sections({ r, cx, now }: { r: OpsRow; cx: InspectorCx; now: number }) {
  const facts = taskFacts(r, now).filter((l) => l.label !== 'spend')
  const rec = recordFacts(cx.records.find((t) => t.session === r.sessionId), now)
  const job = runningJob(cx.rows, r.sessionId)
  return (
    <>
      <Section title="Live" hint={job ? `following ${job.title}` : undefined}><Live sessionId={r.sessionId} jobId={job?.id ?? null} /></Section>
      {facts.length > 0 && <Section title="Facts"><Facts lines={facts} /></Section>}
      {r.sessionId && cx.joined !== r.sessionId && <Section title="Transcript" hint={<Link className="text-live" to={`/session/${r.sessionId}`}>open the deck for more</Link>}><JoinPane key={r.sessionId} sessionId={r.sessionId} session={r.session} compact /></Section>}
      {rec && <Section title="Record"><RecordBlock f={rec} /></Section>}
      {r.sessionId && <Section title="Standing"><StandingBlock sessionId={r.sessionId} /></Section>}
    </>
  )
}

/** A job: its command, its time against its usual, its output followed live, and Stop. */
function JobWhole({ r, now, need }: { r: OpsRow; now: number; need?: NeedsReason }) {
  const { on, post, act, busy: acting } = useOpsAct()
  const dismiss = dismissOf(r)
  const say = useOpsUi((x) => x.say)
  // The `arm` posture: the first press arms the button, a second within `TWICE_MS` stops the job (the TUI's `s s`).
  const [armed, setArmed] = useState(false)
  const [busy, setBusy] = useState(false)
  useEffect(() => {
    if (!armed) return
    const t = setTimeout(() => setArmed(false), TWICE_MS)
    return () => clearTimeout(t)
  }, [armed])
  const stop = () => {
    if (!armed) { setArmed(true); return }
    setArmed(false)
    setBusy(true)
    post<JobStopResult>('job_stop', 'job.stop', { id: r.id })
      .then((a) => say(a.words))
      .catch((e) => say(e?.message ?? String(e)))
      .finally(() => setBusy(false))
  }
  return (
    <div className="flex flex-col gap-2 p-2.5" data-testid="inspector-job">
      <div className="flex items-center gap-1.5"><StatePill state={r.state ?? 'running'} /><span className="num text-[10.5px] text-ink-faint">job · {r.id.slice(-6)}</span></div>
      {need && <NeedsWhyOf need={need} of={{ run: r.id, name: r.title }} />}
      <Facts lines={jobFacts(r, now)} />
      {jobStoppable(r) && <div className="flex flex-wrap gap-1.5"><ActBtn verb="job_stop" on={on} tone="wait" busy={busy} onClick={stop} title="press twice to stop the job and its tree"><CircleStop size={11} /> {armed ? 'Press again to stop' : 'Stop'}</ActBtn></div>}
      {dismiss && need?.press?.act !== 'dismiss' && <div className="flex flex-wrap gap-1.5"><ActBtn verb="dismiss" on={on} tone="fault" busy={acting === `${r.id}:dismiss`} onClick={() => act('dismiss', `${r.id}:dismiss`, dismiss.method, dismiss.params)} title="you have seen it: it stops asking for you here, and its record stays">d · Dismiss</ActBtn></div>}
      <Section title="Output"><Live sessionId={r.sessionId} jobId={r.id} /></Section>
      {r.sessionId && <Link to={`/session/${r.sessionId}`} className="text-[11.5px] text-live hover:underline">its session’s deck</Link>}
    </div>
  )
}
