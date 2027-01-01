// The Work page's first column: the search, the ways to look across every project, the projects, and the
// places he and Theseus talk in. It lies on the page's own ground, with no card round it, so that what is open is what is bright.
import { useState, type Ref } from 'react'
import { CalendarDays, ChevronRight, CircleAlert, CircleCheck, CircleDot, GitMerge, Inbox, PencilLine, Plus, Search, X, type LucideIcon } from 'lucide-react'
import type { PlaceSaid, ProjectInfo, TaskListResult } from '@protocol'
import { cn, monthDay } from '@/lib/format'
import { HelpButton } from '@/components/Help'
import { Panel } from '@/components/ui'
import { DROP, INBOX } from '@/lib/plans'
import { dayWords } from './model'
import { Places } from './Places'
import { Count, ProjectRing } from './parts'

export type View = 'finished' | 'waiting' | 'today' | 'changed' | 'working' | 'changes' | 'inbox'
export const VIEWS: Readonly<Record<View, { label: string; Icon: LucideIcon; tone: string }>> = {
  waiting: { label: 'Waiting for you', Icon: CircleAlert, tone: 'wait' },
  today: { label: 'Today', Icon: CalendarDays, tone: 'live' },
  changed: { label: 'Changed since you looked', Icon: PencilLine, tone: 'think' },
  working: { label: 'Working', Icon: CircleDot, tone: 'live' },
  changes: { label: 'Changes in flight', Icon: GitMerge, tone: 'live' },
  inbox: { label: 'Inbox', Icon: Inbox, tone: 'think' },
  finished: { label: 'Finished', Icon: CircleCheck, tone: 'ok' },
}

/** At rest, by the daemon's one rule (issue 166): open, and nothing in it is going on, waits or is still to do. */
const atRest = (p: ProjectInfo, shelves: Shelves): boolean => shelves[p.id] === 'quiet'
export const isClosed = (p: ProjectInfo): boolean => ['done', 'failed', 'abandoned'].includes(p.state)

type Shelves = NonNullable<TaskListResult['shelves']>

export function Rail({ projects, shelves = {}, counts, project, view, q, onQ, onProject, onView, onNew, making, now, box, reading, talk, onTalk }: {
  projects: readonly ProjectInfo[]; /** where each is listed: the daemon's one rule */ shelves?: Shelves; counts: Readonly<Record<View, number>>; project: string | null; view: View | null; q: string; onQ: (q: string) => void
  onProject: (id: string) => void; onView: (v: View) => void; onNew: () => void; making: boolean; now: number; box: Ref<HTMLInputElement>; reading: boolean
  /** the place that is open */ talk: string | null; onTalk: (p: PlaceSaid) => void
}) {
  const open = projects.filter((p) => !isClosed(p) && !atRest(p, shelves))
  const rest = projects.filter((p) => !isClosed(p) && atRest(p, shelves))
  const closed = projects.filter(isClosed)
  const [shown, setShown] = useState(false)
  const all = shown || closed.some((p) => p.id === project)
  const [resting, setResting] = useState(false)
  const quiet = resting || rest.some((p) => p.id === project)
  return (
    <Panel help="simple.work.projects" className="sf-ground" bodyClassName="wk-rail sf-scroll">
      <label className="wk-search">
        <Search size={14} aria-hidden />
        <input ref={box} value={q} onChange={(e) => onQ(e.target.value)} placeholder="Find any work" aria-label="Search all work and projects" autoComplete="off" spellCheck={false} />
        {q ? <button type="button" className="sf-icon !h-6 !w-6" onClick={() => onQ('')} aria-label="Clear the search"><X size={13} aria-hidden /></button> : <kbd className="kbd sf-notphone">/</kbd>}
      </label>
      <nav aria-label="Across every project" className="wk-views">
        {(Object.keys(VIEWS) as View[]).filter((v) => v !== 'changed' || counts[v] > 0 || view === v).map((v) => {
          const { label, Icon, tone } = VIEWS[v]
          return (
            <button key={v} type="button" className="simple-row" data-into={v === 'inbox' ? INBOX : undefined} aria-current={!q && view === v ? 'true' : undefined} onClick={() => onView(v)}>
              <Icon size={15} aria-hidden style={{ color: `var(--color-${counts[v] ? tone : 'idle'})` }} />
              <span className="wk-view-name">{label}</span>
              <Count n={counts[v]} className={cn('wk-n', v === 'waiting' && counts[v] > 0 && 'wk-hot')} />
            </button>
          )
        })}
      </nav>
      <div className="wk-rail-h"><h2 className="simple-eyebrow">Projects</h2><button type="button" className="wk-new" aria-current={making ? 'true' : undefined} onClick={onNew}><Plus size={13} aria-hidden /> New project</button><span><HelpButton id="simple.work.projects" title="Projects" /></span></div>
      <div className="wk-projects">
        {open.map((p) => <ProjectRow key={p.id} p={p} now={now} current={!q && project === p.id} onPick={onProject} />)}
        {!open.length && <p className="wk-quiet">{reading ? 'Reading…' : rest.length ? 'Nothing goes on in a project.' : 'No project is open. Tasks that are in none are in the Inbox.'}</p>}
        {rest.length > 0 && <button type="button" className="wk-fold" aria-expanded={quiet} onClick={() => setResting(!resting)}><ChevronRight size={13} aria-hidden className="wk-chev" /> At rest <span className="num">{rest.length}</span></button>}
        {quiet && rest.map((p) => <ProjectRow key={p.id} p={p} now={now} current={!q && project === p.id} onPick={onProject} />)}
        {closed.length > 0 && <button type="button" className="wk-fold" aria-expanded={all} onClick={() => setShown(!shown)}><ChevronRight size={13} aria-hidden className="wk-chev" /> Closed <span className="num">{closed.length}</span></button>}
        {all && closed.map((p) => <ProjectRow key={p.id} p={p} now={now} current={!q && project === p.id} onPick={onProject} />)}
      </div>
      <section aria-labelledby="wk-places" className="wk-places">
        <div className="wk-rail-h"><h2 id="wk-places" className="simple-eyebrow">Places</h2><span><HelpButton id="simple.places" title="Places" /></span></div>
        <Places now={now} at={(p) => p.place === talk} onPick={onTalk} />
      </section>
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
    <button type="button" className="simple-row wk-project" data-over={over ? '' : undefined} data-into={over ? undefined : p.id} aria-current={current ? 'true' : undefined} onClick={() => onPick(p.id)} title={p.objective || undefined}>
      <ProjectRing done={done} total={total} over={p.state === 'done'} />
      <span className="min-w-0 flex-1">
        <span className="wk-project-t"><span>{p.title}</span>{running > 0 && <span className="wk-running" title={`${running} ${running === 1 ? 'run is' : 'runs are'} still going in it`}><i aria-hidden />{running}<span className="sr-only"> still going</span></span>}</span>
        <span className="wk-project-s">
          {over ? <span>{p.state === 'done' ? 'finished' : DROP.state}</span>
            : due != null ? <span className={cn('truncate', late && 'text-wait')}>{late ? `A date ${dayWords(due, now)}` : `Next date ${monthDay(due)}`}</span> : <span>No date set</span>}
          <Count n={`${done}/${total}`} className="ml-auto shrink-0" />
        </span>
        {!over && p.next_task && <span className="wk-project-n">Next: {p.next_task.title}</span>}
      </span>
    </button>
  )
}
