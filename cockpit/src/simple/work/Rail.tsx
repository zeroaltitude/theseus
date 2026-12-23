// The Work page's first column: the search, the ways to look across every project, the projects, and where each
// conversation's new work goes. It lies on the
// page's own ground, with no card round it, so that what is open is what is bright.
import { useState, type Ref } from 'react'
import { ChevronRight, CircleAlert, CircleCheck, CircleDashed, CircleDot, Search, X, type LucideIcon } from 'lucide-react'
import type { ProjectInfo } from '@protocol'
import { cn, monthDay } from '@/lib/format'
import { HelpButton } from '@/components/Help'
import { Panel } from '@/components/ui'
import { dayWords } from './model'
import { Filings } from './Filings'
import { ProjectRing } from './parts'

export type View = 'finished' | 'waiting' | 'working' | 'loose'
export const VIEWS: Readonly<Record<View, { label: string; Icon: LucideIcon; tone: string }>> = {
  waiting: { label: 'Waiting for you', Icon: CircleAlert, tone: 'wait' },
  working: { label: 'Working', Icon: CircleDot, tone: 'live' },
  finished: { label: 'Finished', Icon: CircleCheck, tone: 'ok' },
  loose: { label: 'In no project', Icon: CircleDashed, tone: 'idle' },
}

export const isClosed = (p: ProjectInfo): boolean => ['done', 'failed', 'abandoned'].includes(p.state)

export function Rail({ projects, counts, project, view, q, onQ, onProject, onView, now, box, reading }: {
  projects: readonly ProjectInfo[]; counts: Readonly<Record<View, number>>; project: string | null; view: View | null; q: string; onQ: (q: string) => void
  onProject: (id: string) => void; onView: (v: View) => void; now: number; box: Ref<HTMLInputElement>; reading: boolean
}) {
  const open = projects.filter((p) => !isClosed(p))
  const closed = projects.filter(isClosed)
  const [shown, setShown] = useState(false)
  const all = shown || closed.some((p) => p.id === project)
  return (
    <Panel help="simple.work.projects" className="sf-ground" bodyClassName="wk-rail sf-scroll">
      <label className="wk-search">
        <Search size={14} aria-hidden />
        <input ref={box} value={q} onChange={(e) => onQ(e.target.value)} placeholder="Find any work" aria-label="Search all work and projects" autoComplete="off" spellCheck={false} />
        {q ? <button type="button" className="sf-icon !h-6 !w-6" onClick={() => onQ('')} aria-label="Clear the search"><X size={13} aria-hidden /></button> : <kbd className="kbd sf-notphone">/</kbd>}
      </label>
      <nav aria-label="Across every project" className="wk-views">
        {(Object.keys(VIEWS) as View[]).map((v) => {
          const { label, Icon, tone } = VIEWS[v]
          return (
            <button key={v} type="button" className="simple-row" aria-current={!q && view === v ? 'true' : undefined} onClick={() => onView(v)}>
              <Icon size={15} aria-hidden style={{ color: `var(--color-${counts[v] ? tone : 'idle'})` }} />
              <span className="wk-view-name">{label}</span>
              <span className={cn('num wk-n', v === 'waiting' && counts[v] > 0 && 'wk-hot')}>{counts[v]}</span>
            </button>
          )
        })}
      </nav>
      <div className="wk-rail-h"><h2 className="simple-eyebrow">Projects</h2><span className="ml-auto"><HelpButton id="simple.work.projects" title="Projects" /></span></div>
      <div className="wk-projects">
        {open.map((p) => <ProjectRow key={p.id} p={p} now={now} current={!q && project === p.id} onPick={onProject} />)}
        {!open.length && <p className="wk-quiet">{reading ? 'Reading…' : 'No project is open. Work that belongs to none is under “In no project”.'}</p>}
        {closed.length > 0 && <button type="button" className="wk-fold" aria-expanded={all} onClick={() => setShown(!shown)}><ChevronRight size={13} aria-hidden className="wk-chev" /> Closed <span className="num">{closed.length}</span></button>}
        {all && closed.map((p) => <ProjectRow key={p.id} p={p} now={now} current={!q && project === p.id} onPick={onProject} />)}
      </div>
      <Filings now={now} />
    </Panel>
  )
}

/** A project in one breath: how far, its name, what works in it, and its next date. */
function ProjectRow({ p, now, current, onPick }: { p: ProjectInfo; now: number; current: boolean; onPick: (id: string) => void }) {
  const over = isClosed(p)
  const g = p.progress
  const [done, total] = g.steps_total > 0 ? [g.steps_done, g.steps_total] : [g.milestones_done, g.milestones_total]
  const due = g.next_due_ms
  const late = !over && due != null && due < now
  const running = p.tasks_running ?? 0
  return (
    <button type="button" className="simple-row wk-project" data-over={over ? '' : undefined} aria-current={current ? 'true' : undefined} onClick={() => onPick(p.id)} title={p.objective || undefined}>
      <ProjectRing done={done} total={total} over={p.state === 'done'} />
      <span className="min-w-0 flex-1">
        <span className="wk-project-t"><span>{p.title}</span>{running > 0 && <span className="wk-running" title={`${running} ${running === 1 ? 'run is' : 'runs are'} still going in it`}><i aria-hidden />{running}<span className="sr-only"> still going</span></span>}</span>
        <span className="wk-project-s">
          {over ? <span>{p.state === 'done' ? 'finished' : 'dropped'}</span>
            : due != null ? <span className={cn('truncate', late && 'text-wait')}>{late ? `A date ${dayWords(due, now)}` : `Next date ${monthDay(due)}`}</span> : <span>No date set</span>}
          <span className="num ml-auto shrink-0">{done}/{total}</span>
        </span>
      </span>
    </button>
  )
}
