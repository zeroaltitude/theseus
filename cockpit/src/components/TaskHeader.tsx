// A task's page header (theseus-jm46q): on `/session/<task>` only, above the deck's own header. The task's title, its
// state, what it is doing, its cost, Stop, the way back to the conversation that started it, and the inspector for its
// latest turn. The state, doing and forecast are the work board's view of the task (`WorkView`).
import { useState } from 'react'
import { Link } from 'react-router'
import { ArrowLeft, OctagonX, Pause, Play, ScrollText } from 'lucide-react'
import type { SessionInfo, WorkView } from '@protocol'
import { call } from '@/lib/rpc'
import { short, usd } from '@/lib/format'
import { useTick } from '@/lib/hooks'
import { progressLine } from '@/lib/progressLine'
import { Btn, Pill, StatePill } from '@/components/ui'
import { joinable, type TaskContext } from '@/lib/taskpage'
import { named } from '@/lib/panel'

export function TaskHeader({ s, task, view, askedIn, parentTitle, lastTurn, tabs = [] }: { s: SessionInfo; task: TaskContext; view?: WorkView; /** the place it was asked for in */ askedIn?: string; parentTitle?: string; lastTurn?: string; tabs?: WorkView[] }) {
  const [busy, setBusy] = useState(false)
  const live = view ? joinable(view) : !task.ended
  const stop = async () => {
    if (!window.confirm(`Stop task ${short(s.session_id)}? Its jobs stop, and it reports that it was cancelled.`)) return
    setBusy(true)
    try { await call('task.cancel', { task: s.session_id }) } catch (e: any) { window.alert(e?.message ?? String(e)) } finally { setBusy(false) }
  }
  const f = view?.forecast
  const now = useTick(15_000)
  const line = view ? progressLine(view, now) : undefined
  const flip = async () => {
    setBusy(true)
    try { await call(view?.paused ? 'task.resume' : 'task.pause', { task: s.session_id }) } catch (e: any) { window.alert(e?.message ?? String(e)) } finally { setBusy(false) }
  }
  return (
    <div className="panel flex flex-wrap items-center gap-x-4 gap-y-1.5 px-4 py-2.5" data-testid="task-header">
      <Link to={`/session/${task.parent}`} className="inline-flex items-center gap-1.5 text-[12px] text-live hover:underline">
        <ArrowLeft size={13} /> {askedIn ? `asked in ${askedIn.replace(/^The /, 'the ')}` : `back to ${parentTitle || short(task.parent)}`}
      </Link>
      <span className="min-w-0 truncate text-[13px] font-medium text-ink">⚙ {task.title}</span>
      <StatePill state={view?.state ?? s.execution_state} />
      {view?.paused && (view.state !== 'needs_you' || view.question) && <Pill tone="wait" title="held by the owner: resume lets it go on">⏸ paused</Pill>}
      {line && <span className="num text-[11.5px] text-ink" data-testid="progress-line">{line}</span>}
      {view?.doing && <span className="num truncate text-[11.5px] text-ink-dim">{view.doing.label}</span>}
      <span className="num text-[11.5px] text-money">{usd(s.cost_usd)}{s.limit_usd != null ? ` / ${usd(s.limit_usd)}` : ''}</span>
      {f && <Pill tone={f.past ? 'wait' : 'idle'} title={`from ${f.n} finished tasks`}>usually ~{Math.round(f.min_p50)} min · {usd(f.usd_p50)}{f.past ? ' · past its usual' : ''}</Pill>}
      {tabs.length > 1 && <PanelTabs tabs={tabs} here={s.session_id} />}
      <div className="ml-auto flex items-center gap-2">
        {lastTurn && <Link to={`/session/${s.session_id}/turn/${lastTurn}`} className="inline-flex items-center gap-1 rounded-md px-2 py-1 text-[12px] text-ink-dim ring-1 ring-line hover:text-ink"><ScrollText size={12} /> inspector</Link>}
        {live && view && <Btn tone="wait" busy={busy} onClick={flip} title={view.paused ? 'Let it go on' : 'Hold it: it takes no new step until resumed'}>{view.paused ? <><Play size={13} /> Resume</> : <><Pause size={13} /> Pause</>}</Btn>}
        {live && <Btn tone="fault" busy={busy} onClick={stop} title="Cancel this task; it reports that it was cancelled"><OctagonX size={13} /> Stop</Btn>}
      </div>
    </div>
  )
}

/** A panel's roles, one tab each (issue 148): each tab is that role's own task page, with its live stream; the one
 *  shown is marked. Messages between roles show in both: the sender's `task_message` call, the receiver's message. */
function PanelTabs({ tabs, here }: { tabs: WorkView[]; here: string }) {
  const panel = tabs[0] && named(tabs[0]).panel
  return (
    <div className="flex w-full flex-wrap items-center gap-1.5 text-[12px]" data-testid="panel-tabs">
      <span className="text-ink-dim">⧉ {panel}</span>
      {tabs.map((t) => {
        const on = t.session_id === here
        return (
          <Link key={t.id} to={`/session/${t.session_id}`} className={`inline-flex items-center gap-1 rounded-md px-2 py-0.5 ring-1 ${on ? 'text-ink ring-live' : 'text-ink-dim ring-line hover:text-ink'}`}>
            {named(t).lead} <StatePill state={t.state} />
          </Link>
        )
      })}
    </div>
  )
}
