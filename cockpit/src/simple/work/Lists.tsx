// The Work page's second column when it is not a project: the finished work as cards that answer without being opened,
// what waits for the owner, what works, and what a search found (the Inbox is `Inbox.tsx`). And the last column of a very wide screen.
import { Fragment, useEffect, useRef, useState, type ReactNode } from 'react'
import { ArrowLeft, CircleCheck, Search, Undo2 } from 'lucide-react'
import type { PlanChange, PlanPlace, ProjectInfo } from '@protocol'
import { clock, cn, monthDay, span } from '@/lib/format'
import { lead, named, standing } from '@/lib/panel'
import { Link } from 'react-router'
import { KindTile, kindOf } from '@/components/KindTile'
import { Panel } from '@/components/ui'
import { Said } from '@/plan/Acts'
import { TaskLine } from './Inbox'
import { Asks } from '@/plan/Help'
import { usePlan } from '@/plan/usePlan'
import { changeSaid, seenCall, undoCall } from '@/lib/plans'
import { ago } from '@/lib/figures'
import { SHELF_NAME } from '@/lib/shelf'
import { FullWidth } from '../frame/Columns'
import { agentsWorking, besideOf, byDay, datesOf, dayWords, isOver, isReviewed, lastWeek, nameOf, restingRuns, starterLine, type Book, type Entry } from './model'
import type { Panel as PanelOf } from './outline'
import { VIEWS } from './Rail'
import { WaitLine } from './Waits'
import { owedOf, type Wait } from '@/ops/waits'
import { Answers, At, cardOf, Empty, Money, More, ProjectRing, RoundBars, State, Top, When } from './parts'

interface Common { book: Book; projects: readonly ProjectInfo[]; now: number; sel: string | null; onPick: (id: string) => void; onBack: () => void }
const where = (e: Entry, projects: readonly ProjectInfo[]): ReactNode => (e.place ? <At place={e.place} of={e.record?.id} /> : (projects.find((p) => p.id === e.project)?.title ?? (e.project ? 'a project' : e.starter === 'theseus' ? 'he found it himself' : e.kind === 'project' || e.talk ? undefined : 'in no project')))
/** The chosen one is this, or a role of the panel this stands for. */
const holds = (e: Entry, book: Book, sel: string | null) => sel != null && (e.id === sel || (book.panelOf.has(e.id) && book.panelOf.get(e.id) === book.panelOf.get(sel)))
const panelName = (e: Entry) => named({ title: e.title, panel: e.view?.panel ?? e.task?.panel }).panel

export function Shell({ inbox, today, onBack, icon, title, n, extra, foot, children }: { /** it is the Inbox, which has its own explanation */ inbox?: boolean; /** it is Today, which has its own too */ today?: boolean; onBack: () => void; icon: ReactNode; title: string; n: number; extra?: ReactNode; /** what stays in sight at the foot of the list */ foot?: ReactNode; children: ReactNode }) {
  const frame = {
    className: 'sf-fill', bodyClassName: 'sf-scroll wk-main', actions: <>{extra}<FullWidth id="main" /></>,
    icon: <><button type="button" className="sf-back" onClick={onBack} aria-label="Back to the projects"><ArrowLeft size={15} aria-hidden /></button><span className="sf-hasback">{icon}</span></>,
    title: <span className="flex items-baseline gap-2">{title}<span className="num text-[11.5px] font-medium text-ink-faint">{n}</span></span>,
  }
  if (inbox) return <Panel help="simple.work.inbox" {...frame}>{children}{foot}</Panel>
  if (today) return <Panel help="simple.work.today" {...frame}>{children}{foot}</Panel>
  return <Panel help="simple.work.list" {...frame}>{children}{foot}</Panel>
}

/** Finished work, by the day it ended or was last touched. What the daemon has marked reviewed can be left out; of the
 *  rest the page claims nothing. */
export function Finished({ all, hidden, week, onHide, book, projects, now, sel, onPick, onBack }: Common & { /** a panel once */ all: readonly Entry[]; /** without those marked reviewed */ hidden: boolean; onHide: (on: boolean) => void; /** opened from the number of what finished in seven days: all of those are drawn, marked reviewed or not */ week: boolean }) {
  const marked = all.filter((e) => isReviewed(e, book)).length
  const shown = hidden ? all.filter((e) => !isReviewed(e, book)) : all
  // What nobody landed stands first, until it is landed, looked at or dropped.
  const left = shown.filter((e) => e.pill === 'not_landed')
  const rest = shown.filter((e) => e.pill !== 'not_landed')
  const recent = lastWeek(rest, now).length
  const spans = byDay(rest, now)
  const cards = (list: readonly Entry[]) => <div className="wk-cards">{list.map((e) => <Card key={e.id} e={e} panel={book.panelOf.get(e.id)} at={where(e, projects)} now={now} current={holds(e, book, sel)} onPick={onPick} />)}</div>
  return (
    <Shell onBack={onBack} icon={<CircleCheck size={14} />} title="Finished" n={shown.length}
      extra={marked > 0 && <button type="button" className="wk-toggle" aria-pressed={!hidden} onClick={() => onHide(!hidden)} title="Marked on Ops, in the terminal or on Discord">{hidden ? `Show ${marked} marked reviewed` : 'Hide those marked reviewed'}</button>}>
      {!shown.length && <Empty icon={CircleCheck}>{all.length ? 'Everything finished is marked reviewed.' : 'Nothing has finished yet.'}</Empty>}
      {left.length > 0 && <section className="wk-span" aria-label="Not landed"><h3 className="simple-eyebrow">Not landed <span className="num">{left.length}</span></h3>{cards(left)}</section>}
      {(recent > 0 || (week && rest.length > 0)) && <h2 className="wk-when" data-count={recent}>Finished in the last 7 days <span className="num">{recent}</span></h2>}
      {week && recent === 0 && rest.length > 0 && <p className="wk-quiet !px-[18px]">Nothing finished in these days.</p>}
      {spans.map((s) => (
        <Fragment key={s.label}>
        {s.label === 'Before that' && <h2 className="wk-when" data-count={s.entries.length}>Before that <span className="num">{s.entries.length}</span></h2>}
        <section className="wk-span" aria-label={s.label}>
          {s.label !== 'Before that' && <h3 className="simple-eyebrow">{s.label} <span className="num">{s.entries.length}</span></h3>}
          {cards(s.entries)}
        </section>
        </Fragment>
      ))}
    </Shell>
  )
}

/** A finished piece of work; a panel is one card, told by its newest finished role, with a bar for each round of each. */
function Card({ e, panel, at, now, current, onPick }: { e: Entry; panel: PanelOf | undefined; at: ReactNode; now: number; current: boolean; onPick: (id: string) => void }) {
  const card = cardOf(e)
  return (
    <button type="button" className="wk-card" data-id={e.id} data-stand={e.stand} {...kindOf(panel ? 'panel' : e.kind)} aria-current={current ? 'true' : undefined} onClick={() => onPick(e.id)}>
      <span className="wk-card-t"><KindTile kind={panel ? 'panel' : e.kind} /><b>{panel ? panel.title : nameOf(e)}{panel && <span> · {nameOf(e)}</span>}</b></span>
      {panel && <span className="wk-card-p" title={standing(panel)}>{panel.roles.map((r) => <span key={r.role}>{lead(r.role, 1)}<i aria-hidden><RoundBars r={r} /></i></span>)}</span>}
      {card ? <Answers c={card} /> : <span className="wk-card-l">{e.line ?? (e.record && !e.task ? 'No run was kept for it.' : 'It left no report.')}</span>}
      <span className="wk-card-f"><State of={e} /><span className="wk-card-w truncate" title={starterLine(e)}>{at}</span><When e={e} now={now} /><Money v={panel ? panel.spentUsd : e.costUsd} /></span>
    </button>
  )
}

/** One line a piece of work, for the lists that lead on. */
export function Line({ e, whole, at, since, now, current, onPick }: { e: Entry; /** say when it began, not when it last changed */ since?: boolean; /** it stands for this panel, whole */ whole?: PanelOf; at?: ReactNode; now: number; current: boolean; onPick: (id: string) => void }) {
  const panel = panelName(e)
  return (
    <button type="button" className="simple-row wk-line" data-id={e.id} data-stand={e.stand} data-over={isOver(e.stand) ? '' : undefined} {...kindOf(whole ? 'panel' : e.kind)} aria-current={current ? 'true' : undefined} onClick={() => onPick(e.id)}>
      <KindTile kind={whole ? 'panel' : e.kind} />
      <span className="min-w-0 flex-1">
        <Top of={e}>{whole ? panel : nameOf(e)}{panel && <span className="font-normal text-ink-faint"> · {whole ? nameOf(e) : panel}</span>}</Top>
        {e.line && <span className="wk-line-s">{e.line}</span>}
        {e.waits && e.line !== e.waits && e.stand !== 'needs' && e.stand !== 'blocked' && <span className="wk-line-s text-wait">{e.waits}</span>}
        <span className="simple-row-sub wk-line-f">{besideOf(e) && <span>{besideOf(e)}</span>}<span>{since && !isOver(e.stand) && e.startedMs ? <time dateTime={new Date(e.startedMs).toISOString()}>since {now - e.startedMs > 86_400_000 ? monthDay(e.startedMs) : clock(e.startedMs).slice(0, 5)}, {span(now - e.startedMs)}</time> : <When e={e} now={now} />}</span>{at && <span>{at}</span>}</span>
      </span>
      <Money v={whole ? whole.spentUsd : e.costUsd} className="wk-row-c" />
    </button>
  )
}

/** How long what just ended stays on the Working page, with what it came to. */
const LINGER = 9000

/** What has just left the list by ending: a run that finishes is seen to finish. Of a panel, the
 *  role that ended, and only while no other role of it works: the panel itself may go on. */
function useEnded(list: readonly Entry[], book: Book): Entry[] {
  const [held, setHeld] = useState<readonly string[]>([])
  const was = useRef<readonly Entry[]>(list)
  const timers = useRef<Array<ReturnType<typeof setTimeout>>>([])
  const key = (e: Entry) => book.panelOf.get(e.id)?.id ?? e.id
  useEffect(() => {
    const here = new Set(list.map(key))
    const left = was.current.filter((e) => !here.has(key(e)) && isOver(book.byId.get(e.id)?.stand ?? 'open')).map((e) => e.id)
    was.current = list
    if (!left.length) return
    setHeld((h) => [...left, ...h.filter((x) => !left.includes(x))])
    // Each goes on its own time, whatever else changes meanwhile; a page that is left takes its timers with it.
    timers.current.push(setTimeout(() => setHeld((h) => h.filter((x) => !left.includes(x))), LINGER))
  }, [list, book]) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => { const all = timers.current; return () => all.forEach(clearTimeout) }, [])
  const here = new Set(list.map(key))
  return held.flatMap((id) => { const e = book.byId.get(id); return e && isOver(e.stand) && !here.has(key(e)) ? [e] : [] })
}

/** What works now: what it is, where, since when, what it does at this moment and what it has cost. A panel is one line,
 *  by the role at work. What ended a moment ago stands below, under its own words: it is not in the number. */
export function Working({ list, book, projects, now, sel, onPick, onBack }: Common & { list: readonly Entry[] }) {
  const ended = useEnded(list, book)
  const others = agentsWorking(book)
  const rest = restingRuns(book)
  // What is shown now and does not work, and what works with no person in it: each counted here, and listed on Ops.
  const more = [rest.scheduled && `${rest.scheduled} ${SHELF_NAME.scheduled.toLowerCase()}`, rest.paused && `${rest.paused} ${SHELF_NAME.paused.toLowerCase()}`].filter(Boolean).join(', ')
  const line = (e: Entry) => <Line key={e.id} e={e} whole={isOver(e.stand) ? undefined : book.panelOf.get(e.id)} at={where(e, projects)} since now={now} current={holds(e, book, sel)} onPick={onPick} />
  return (
    <Shell onBack={onBack} icon={<VIEWS.working.Icon size={14} />} title="Working" n={list.length}>
      {list.length ? <div className="wk-lines">{list.map(line)}</div> : ended.length ? <p className="wk-quiet !px-[18px] !pt-3">Nothing is working right now.</p> : <Empty icon={VIEWS.working.Icon}>Nothing is working right now.</Empty>}
      <div aria-live="polite">{ended.length > 0 && <><h2 className="wk-when">Just ended</h2><div className="wk-lines" data-ended="">{ended.map(line)}</div></>}</div>
      {more && <p className="wk-quiet !px-[18px] !pt-3"><Link to="/">{more}, on Ops</Link></p>}
      {others > 0 && <p className="wk-quiet !px-[18px] !pt-3"><Link to="/?show=agents">{others} more that no person takes part in, in {SHELF_NAME.agents} on Ops</Link></p>}
    </Shell>
  )
}

/** What waits for him: every one of the daemon's list and nothing else, the longest first. A task of his is answered on its line;
 *  a question opens beside, with its answers. */
export function Waiting({ list, book, now, sel, onPick, onBack }: { list: readonly Wait[]; book: Book; now: number; sel: string | null; onPick: (id: string) => void; onBack: () => void }) {
  const { label, Icon } = VIEWS.waiting
  return (
    <Shell onBack={onBack} icon={<Icon size={14} />} title={label} n={owedOf(list)}>
      {!list.length && <Empty icon={Icon}>Nothing waits for you.</Empty>}
      <Said except={[sel]} className="wk-said" />
      <div className="wk-lines">{list.map((w) => {
        const e = w.item || w.view ? undefined : book.byRecord.get(w.id)
        return e?.stage ? <TaskLine key={w.key} e={e} now={now} current={sel === w.key} onPick={onPick} /> : <WaitLine key={w.key} w={w} now={now} current={sel === w.key} onPick={onPick} />
      })}</div>
    </Shell>
  )
}

/** The task of a change that lies in the place `p`, for a press on it: the first, where there are several. */
const inPlace = (c: PlanChange, p: PlanPlace, book: Book): string | undefined =>
  p.drawer && c.lines.flatMap((l) => l.ids).find((id) => { const at = book.byRecord.get(id)?.place; return at?.id === p.id && at.drawer === p.drawer })

/** What Theseus changed with nobody there to tell: a line for each turn, with its Undo. It is not a queue: what he leaves
 *  as it is stays, and one press puts the lines away. */
export function Changes({ list, book, talks, now, onPick, onBack }: { list: readonly PlanChange[]; book: Book; talks: ReadonlyMap<string, string>; now: number; onPick: (id: string) => void; onBack: () => void }) {
  const { act, busy } = usePlan()
  const { label, Icon } = VIEWS.changed
  return (
    <Shell onBack={onBack} icon={<Icon size={14} />} title={label} n={list.length} extra={list.length > 0 && <button type="button" className="wk-toggle" disabled={busy} onClick={() => void act(seenCall(list))}>I have seen these</button>}>
      {list.length > 0 && <p className="wk-lead">Done while you were not there. It stays as it is unless you take it back.</p>}
      <Said className="wk-said" />
      {!list.length && <Empty icon={Icon}>Nothing has changed since you looked.</Empty>}
      <div className="wk-lines">
        {list.map((c) => (
          <div key={c.id} className="wk-task" data-change={c.id}>
            <button type="button" className="simple-row wk-line" data-id={c.lines[0]?.ids[0]} onClick={() => c.lines[0]?.ids[0] && onPick(c.lines[0].ids[0])}>
              <span className="min-w-0 flex-1">
                <span className="block text-ink">{changeSaid(c)}</span>
                <span className="simple-row-sub wk-line-f">{(c.places ?? []).slice(0, 3).map((p) => <At key={`${p.words} ${p.drawer ?? ''}`} place={p} of={inPlace(c, p, book)} />)}<span>by {c.by}{c.session && talks.has(c.session) && <> in {talks.get(c.session)}</>}</span><time dateTime={new Date(c.at_ms).toISOString()}>{ago(c.at_ms, now)}</time></span>
              </span>
            </button>
            <span className="pl-row" data-small=""><button type="button" className="pl-btn" disabled={busy} onClick={() => void act(undoCall(c))}><Undo2 size={13} aria-hidden /> Undo</button></span>
            <Asks of={c} />
          </div>
        ))}
      </div>
    </Shell>
  )
}

export function Found({ q, found, projects, now, sel, onPick, onBack, onProject }: Common & { q: string; found: { projects: ProjectInfo[]; entries: Entry[] }; onProject: (id: string) => void }) {
  const n = found.projects.length + found.entries.length
  return (
    <Shell onBack={onBack} icon={<Search size={14} />} title="Found" n={n}>
      {!n && <Empty icon={Search}>Nothing Theseus lists has all of these words: {q.trim()}</Empty>}
      <div className="wk-lines">
        {found.projects.map((p) => <button key={p.id} type="button" className="simple-row wk-line" onClick={() => onProject(p.id)}><ProjectRing done={p.progress.steps_done} total={p.progress.steps_total} over={p.state === 'done'} /><span className="min-w-0 flex-1"><span className="simple-row-title block">{p.title}</span><span className="wk-line-s">{p.objective || 'A project'}</span></span></button>)}
        <More list={found.entries} first={60} what="more found" draw={(e) => <Line key={e.id} e={e} at={where(e, projects)} now={now} current={sel === e.id} onPick={onPick} />} />
      </div>
    </Shell>
  )
}

/** The last column of a very wide screen: what works now, the next dates and what finished last, over every project. */
export function Feed({ today, book, working, finished, marked, projects, now, sel, onPick, onProject }: { /** what is left of today */ today?: ReactNode; book: Book; working: readonly Entry[]; /** absent where the page's own list is the finished work */ finished?: readonly Entry[]; /** how many of the finished are marked reviewed, and so left out */ marked: number; projects: readonly ProjectInfo[]; now: number; sel: string | null; onPick: (id: string) => void; onProject: (id: string) => void }) {
  const dates = datesOf(projects)
  const line = (e: Entry) => <Line key={e.id} e={e} whole={isOver(e.stand) ? book.panelOf.get(e.id) : undefined} at={where(e, projects)} now={now} current={sel === e.id} onPick={onPick} />
  return (
    <Panel help="simple.work.feed" title="Across every project" className="sf-fill" bodyClassName="sf-scroll wk-feed" actions={<FullWidth id="feed" />}>
      {today}
      <h3 className="simple-eyebrow">Working now <span className="num">{working.length}</span></h3>
      {working.length ? <div className="wk-lines"><More list={working} first={8} what="more" draw={line} /></div> : <p className="wk-quiet">Nothing is running.</p>}
      {dates.length > 0 && <>
        <h3 className="simple-eyebrow">Next dates</h3>
        <div className="wk-lines"><More list={dates} first={8} what="more" draw={(d) => (
          <button key={d.id} type="button" className="simple-row wk-date" onClick={() => onProject(d.id)}>
            <KindTile kind="milestone" /><time dateTime={new Date(d.at).toISOString()} data-late={d.at < now ? '' : undefined}>{monthDay(d.at)}</time>
            <span className="min-w-0 flex-1"><span className="simple-row-title block">{d.what ?? d.title}</span><span className="simple-row-sub block"><span className={cn(d.at < now && 'text-wait')}>{dayWords(d.at, now)}</span> · {d.title}</span></span>
          </button>
        )} /></div>
      </>}
      {finished && <>
        <h3 className="simple-eyebrow">Finished last</h3>
        {finished.length ? <div className="wk-lines"><More list={finished} first={20} what="more" draw={line} /></div> : <p className="wk-quiet">{marked ? `Everything finished is marked reviewed (${marked}).` : 'Nothing has finished yet.'}</p>}
      </>}
    </Panel>
  )
}
