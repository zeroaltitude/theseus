// The Work page's second column when it is not a project: the finished work as cards that answer without being opened,
// what waits for the owner, the work in no project, and what a search found. And the last column of a very wide screen.
import type { ReactNode } from 'react'
import { ArrowLeft, CircleCheck, FolderKanban, Search } from 'lucide-react'
import type { ProjectInfo } from '@protocol'
import { usePref } from '@/lib/usePref'
import { Panel } from '@/components/ui'
import { FullWidth } from '../frame/Columns'
import { byDay, isOver, nameOf, STAND_WORDS, starterLine, type Book, type Entry } from './model'
import { VIEWS, type View } from './Rail'
import { Answers, cardOf, Empty, Mark, Money, More, Ring, When } from './parts'
import { named } from '@/lib/panel'

interface Common { book: Book; projects: readonly ProjectInfo[]; now: number; sel: string | null; onPick: (id: string) => void; onBack: () => void }
const where = (e: Entry, projects: readonly ProjectInfo[]) => projects.find((p) => p.id === e.project)?.title ?? (e.project ? 'a project' : 'in no project')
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
export function Finished({ list, projects, now, sel, onPick, onBack }: Common & { list: readonly Entry[] }) {
  const [hide, setHide] = usePref<'yes' | 'no'>('work.reviewed.hide', (r) => (r === 'no' ? 'no' : 'yes'))
  const marked = list.filter((e) => e.reviewedMs != null).length
  const shown = hide === 'yes' ? list.filter((e) => e.reviewedMs == null) : list
  const spans = byDay(shown, now)
  return (
    <Shell onBack={onBack} icon={<CircleCheck size={14} />} title="Finished" n={shown.length}
      extra={marked > 0 && <button type="button" className="wk-toggle" aria-pressed={hide === 'no'} onClick={() => setHide(hide === 'yes' ? 'no' : 'yes')} title="Marked on Ops, in the terminal or on Discord">{hide === 'yes' ? `Show ${marked} marked reviewed` : 'Hide those marked reviewed'}</button>}>
      {!shown.length && <Empty icon={CircleCheck}>{list.length ? 'Everything finished is marked reviewed.' : 'Nothing has finished yet.'}</Empty>}
      {spans.map((s) => (
        <section key={s.label} className="wk-span" aria-label={s.label}>
          <h3 className="simple-eyebrow">{s.label} <span className="num">{s.entries.length}</span></h3>
          <div className="wk-cards"><More list={s.entries} first={24} what="more finished" draw={(e) => <Card key={e.id} e={e} at={where(e, projects)} now={now} current={sel === e.id} onPick={onPick} />} /></div>
        </section>
      ))}
    </Shell>
  )
}

function Card({ e, at, now, current, onPick }: { e: Entry; at: string; now: number; current: boolean; onPick: (id: string) => void }) {
  const card = cardOf(e)
  const panel = panelName(e)
  return (
    <button type="button" className="wk-card" data-id={e.id} aria-current={current ? 'true' : undefined} onClick={() => onPick(e.id)}>
      <span className="wk-card-t"><Mark stand={e.stand} size={16} /><b>{nameOf(e)}{panel && <span> · {panel}</span>}</b></span>
      {card ? <Answers c={card} /> : <span className="wk-card-l">{e.line ?? (e.record && !e.task ? 'An item, with no task of its own.' : 'It left no report.')}</span>}
      <span className="wk-card-f"><span className="truncate" title={`${at}, ${starterLine(e)}`}>{at}</span><When e={e} now={now} /><Money v={e.costUsd} /></span>
    </button>
  )
}

/** One line a piece of work, for the lists that lead on. */
export function Line({ e, at, now, current, onPick }: { e: Entry; at?: string; now: number; current: boolean; onPick: (id: string) => void }) {
  const panel = panelName(e)
  return (
    <button type="button" className="simple-row wk-line" data-id={e.id} data-over={isOver(e.stand) ? '' : undefined} aria-current={current ? 'true' : undefined} onClick={() => onPick(e.id)}>
      <Mark stand={e.stand} />
      <span className="min-w-0 flex-1">
        <span className="simple-row-title block">{nameOf(e)}{panel && <span className="font-normal text-ink-faint"> · {panel}</span>}</span>
        {e.line && <span className="wk-line-s">{e.line}</span>}
        <span className="simple-row-sub wk-line-f">{[at, STAND_WORDS[e.stand].toLowerCase()].filter(Boolean).join(' · ')} · <When e={e} now={now} /></span>
      </span>
      <Money v={e.costUsd} className="wk-row-c" />
    </button>
  )
}

export function Listed({ view, list, projects, now, sel, onPick, onBack }: Common & { view: Exclude<View, 'finished'>; list: readonly Entry[] }) {
  const { label, Icon } = VIEWS[view]
  return (
    <Shell onBack={onBack} icon={<Icon size={14} />} title={label} n={list.length}>
      {!list.length ? <Empty icon={Icon}>{view === 'waiting' ? 'Nothing waits for you.' : 'Everything Theseus lists belongs to a project.'}</Empty>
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
        {found.projects.map((p) => <button key={p.id} type="button" className="simple-row wk-line" onClick={() => onProject(p.id)}><Ring done={p.progress.steps_done} total={p.progress.steps_total} size={18} over={p.state === 'done'} /><span className="min-w-0 flex-1"><span className="simple-row-title block">{p.title}</span><span className="wk-line-s">{p.objective || 'A project'}</span></span><FolderKanban size={14} aria-hidden className="text-ink-faint" /></button>)}
        <More list={found.entries} first={60} what="more found" draw={(e) => <Line key={e.id} e={e} at={where(e, projects)} now={now} current={sel === e.id} onPick={onPick} />} />
      </div>
    </Shell>
  )
}

/** The last column of a very wide screen: what works now and what finished last, over every project. */
export function Feed({ working, finished, projects, now, sel, onPick }: { working: readonly Entry[]; finished: readonly Entry[]; projects: readonly ProjectInfo[]; now: number; sel: string | null; onPick: (id: string) => void }) {
  return (
    <Panel help="simple.work.feed" title="Across every project" className="sf-fill" bodyClassName="sf-scroll wk-feed" actions={<FullWidth id="feed" />}>
      <h3 className="simple-eyebrow">Working now <span className="num">{working.length}</span></h3>
      {working.length ? <div className="wk-lines"><More list={working} first={12} what="more" draw={(e) => <Line key={e.id} e={e} at={where(e, projects)} now={now} current={sel === e.id} onPick={onPick} />} /></div> : <p className="wk-quiet">Nothing is running.</p>}
      <h3 className="simple-eyebrow">Finished last</h3>
      {finished.length ? <div className="wk-lines"><More list={finished} first={20} what="more" draw={(e) => <Line key={e.id} e={e} at={where(e, projects)} now={now} current={sel === e.id} onPick={onPick} />} /></div> : <p className="wk-quiet">Nothing has finished yet.</p>}
    </Panel>
  )
}
