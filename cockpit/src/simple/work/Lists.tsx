// The Work page's second column when it is not a project: the finished work as cards that answer without being opened,
// what waits for the owner, the work in no project, and what a search found. And the last column of a very wide screen.
import { useMemo, type ReactNode } from 'react'
import { ArrowLeft, CircleCheck, Search } from 'lucide-react'
import type { ProjectInfo } from '@protocol'
import { cn, monthDay } from '@/lib/format'
import { lead, named, standing } from '@/lib/panel'
import { usePref } from '@/lib/usePref'
import { KindTile, kindOf } from '@/components/KindTile'
import { Panel } from '@/components/ui'
import { FullWidth } from '../frame/Columns'
import { byDay, CHANGE, datesOf, dayWords, isOver, isReviewed, nameOf, panelsOnce, starterLine, type Book, type Entry } from './model'
import type { Panel as PanelOf } from './outline'
import { VIEWS, type View } from './Rail'
import { Answers, cardOf, Empty, Money, More, ProjectRing, RoundBars, State, When } from './parts'

interface Common { book: Book; projects: readonly ProjectInfo[]; now: number; sel: string | null; onPick: (id: string) => void; onBack: () => void }
const where = (e: Entry, projects: readonly ProjectInfo[]) => projects.find((p) => p.id === e.project)?.title ?? (e.project ? 'a project' : 'in no project')
/** The chosen one is this, or a role of the panel this stands for. */
const holds = (e: Entry, book: Book, sel: string | null) => sel != null && (e.id === sel || (book.panelOf.has(e.id) && book.panelOf.get(e.id) === book.panelOf.get(sel)))
const panelName = (e: Entry) => named({ title: e.title, panel: e.view?.panel ?? e.task?.panel }).panel

function Shell({ onBack, icon, title, n, extra, children }: { onBack: () => void; icon: ReactNode; title: string; n: number; extra?: ReactNode; children: ReactNode }) {
  return (
    <Panel help="simple.work.list" className="sf-fill" bodyClassName="sf-scroll wk-main" actions={<>{extra}<FullWidth id="main" /></>}
      icon={<><button type="button" className="sf-back" onClick={onBack} aria-label="Back to the projects"><ArrowLeft size={15} aria-hidden /></button><span className="sf-hasback">{icon}</span></>}
      title={<span className="flex items-baseline gap-2">{title}<span className="num text-[11.5px] font-medium text-ink-faint">{n}</span></span>}>{children}</Panel>
  )
}

/** Finished work, by the day it ended or was last touched. What the daemon has marked reviewed can be left out; of the
 *  rest the page claims nothing. */
export function Finished({ list, book, projects, now, sel, onPick, onBack }: Common & { list: readonly Entry[] }) {
  const [hide, setHide] = usePref<'yes' | 'no'>('work.reviewed.hide', (r) => (r === 'no' ? 'no' : 'yes'))
  const all = useMemo(() => panelsOnce(list, book), [list, book])
  const marked = all.filter((e) => isReviewed(e, book)).length
  const shown = hide === 'yes' ? all.filter((e) => !isReviewed(e, book)) : all
  const spans = byDay(shown, now)
  return (
    <Shell onBack={onBack} icon={<CircleCheck size={14} />} title="Finished" n={shown.length}
      extra={marked > 0 && <button type="button" className="wk-toggle" aria-pressed={hide === 'no'} onClick={() => setHide(hide === 'yes' ? 'no' : 'yes')} title="Marked on Ops, in the terminal or on Discord">{hide === 'yes' ? `Show ${marked} marked reviewed` : 'Hide those marked reviewed'}</button>}>
      {!shown.length && <Empty icon={CircleCheck}>{list.length ? 'Everything finished is marked reviewed.' : 'Nothing has finished yet.'}</Empty>}
      {spans.map((s) => (
        <section key={s.label} className="wk-span" aria-label={s.label}>
          <h3 className="simple-eyebrow">{s.label} <span className="num">{s.entries.length}</span></h3>
          <div className="wk-cards"><More list={s.entries} first={24} what="more finished" draw={(e) => <Card key={e.id} e={e} panel={book.panelOf.get(e.id)} at={where(e, projects)} now={now} current={holds(e, book, sel)} onPick={onPick} />} /></div>
        </section>
      ))}
    </Shell>
  )
}

/** A finished piece of work; a panel is one card, told by its newest finished role, with a bar for each round of each. */
function Card({ e, panel, at, now, current, onPick }: { e: Entry; panel: PanelOf | undefined; at: string; now: number; current: boolean; onPick: (id: string) => void }) {
  const card = cardOf(e)
  return (
    <button type="button" className="wk-card" data-id={e.id} data-stand={e.stand} {...kindOf(panel ? 'panel' : e.kind)} aria-current={current ? 'true' : undefined} onClick={() => onPick(e.id)}>
      <span className="wk-card-t"><KindTile kind={panel ? 'panel' : e.kind} /><b>{panel ? panel.title : nameOf(e)}{panel && <span> · {nameOf(e)}</span>}</b></span>
      {panel && <span className="wk-card-p" title={standing(panel)}>{panel.roles.map((r) => <span key={r.role}>{lead(r.role, 1)}<i aria-hidden><RoundBars r={r} /></i></span>)}</span>}
      {card ? <Answers c={card} /> : <span className="wk-card-l">{e.line ?? (e.record && !e.task ? 'No run was kept for it.' : 'It left no report.')}</span>}
      <span className="wk-card-f"><State stand={e.stand} /><span className="wk-card-w truncate" title={`${at}, ${starterLine(e)}`}>{at}</span><When e={e} now={now} /><Money v={panel ? panel.spentUsd : e.costUsd} /></span>
    </button>
  )
}

/** One line a piece of work, for the lists that lead on. */
export function Line({ e, whole, at, now, current, onPick }: { e: Entry; /** it stands for this panel, whole */ whole?: PanelOf; at?: string; now: number; current: boolean; onPick: (id: string) => void }) {
  const panel = panelName(e)
  return (
    <button type="button" className="simple-row wk-line" data-id={e.id} data-stand={e.stand} data-over={isOver(e.stand) ? '' : undefined} {...kindOf(whole ? 'panel' : e.kind)} aria-current={current ? 'true' : undefined} onClick={() => onPick(e.id)}>
      <KindTile kind={whole ? 'panel' : e.kind} />
      <span className="min-w-0 flex-1">
        <span className="simple-row-title block">{whole ? panel : nameOf(e)}{panel && <span className="font-normal text-ink-faint"> · {whole ? nameOf(e) : panel}</span>}</span>
        {e.line && <span className="wk-line-s">{e.line}</span>}
        {e.change && e.line !== CHANGE && <span className="wk-line-s text-wait">{CHANGE}</span>}
        <span className="simple-row-sub wk-line-f"><State stand={e.stand} /><span><When e={e} now={now} />{at && `, ${at}`}</span></span>
      </span>
      <Money v={whole ? whole.spentUsd : e.costUsd} className="wk-row-c" />
    </button>
  )
}

export function Listed({ view, list, projects, now, sel, onPick, onBack }: Common & { view: Exclude<View, 'finished'>; list: readonly Entry[] }) {
  const { label, Icon } = VIEWS[view]
  return (
    <Shell onBack={onBack} icon={<Icon size={14} />} title={label} n={list.length}>
      {!list.length ? <Empty icon={Icon}>{view === 'waiting' ? 'Nothing waits for you.' : 'No work stands outside a project. Theseus’s own list for improving itself is kept apart, and a search finds it.'}</Empty>
        : <div className="wk-lines"><More list={list} first={60} what="more" draw={(e) => <Line key={e.id} e={e} at={view === 'waiting' ? where(e, projects) : undefined} now={now} current={sel === e.id} onPick={onPick} />} /></div>}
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
export function Feed({ book, working, finished, marked, projects, now, sel, onPick, onProject }: { book: Book; working: readonly Entry[]; /** absent where the page's own list is the finished work */ finished?: readonly Entry[]; /** how many of the finished are marked reviewed, and so left out */ marked: number; projects: readonly ProjectInfo[]; now: number; sel: string | null; onPick: (id: string) => void; onProject: (id: string) => void }) {
  const dates = datesOf(projects)
  const line = (e: Entry) => <Line key={e.id} e={e} whole={isOver(e.stand) ? book.panelOf.get(e.id) : undefined} at={where(e, projects)} now={now} current={sel === e.id} onPick={onPick} />
  return (
    <Panel help="simple.work.feed" title="Across every project" className="sf-fill" bodyClassName="sf-scroll wk-feed" actions={<FullWidth id="feed" />}>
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
