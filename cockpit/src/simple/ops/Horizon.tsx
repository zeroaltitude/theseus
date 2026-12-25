// A long-horizon task's plan, its next steps and what it is waiting on, with a task's Done and one line to add another
// (`../../plan`, as on Work). It is the Inspector's own section for a project, so the simple Ops page and the
// Ship's Operations page draw the one component and cannot differ. It reads `project.show` once and again when the
// push says a task changed (never on a timer); an act is off under the time machine, as every act is.
import { useEffect, type ReactNode } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import type { ProjectShowResult, TaskRecord } from '@protocol'
import { usePush, useRpc } from '@/lib/rpc'
import { cn } from '@/lib/format'
import { when } from '@/lib/figures'
import { HelpButton } from '@/components/Help'
import { AddLine, Said } from '@/plan/Acts'
import { usePlan } from '@/plan/usePlan'
import { Grip, useLine, useStill } from '@/plan/Drag'
import { Section } from '@/ops/InspectorSections'
import { horizonOf, type HorizonStep } from './horizon'

export function Horizon({ project, now, onPick }: { project: string; now: number; onPick?: (id: string) => void }) {
  const qc = useQueryClient()
  const { act, busy, past } = usePlan()
  const { data: read, error } = useRpc<ProjectShowResult>('project.show', { id: project }, 0)
  const data = useStill(read)
  const last = usePush((s) => s.events[s.events.length - 1])
  useEffect(() => {
    if (last && ['task.changed', 'work.changed'].includes(last.method)) void qc.invalidateQueries({ queryKey: ['project.show'] })
  }, [last, qc])
  if (error) return <div className="text-[12px] text-ink-faint">The project could not be read: {String((error as Error).message ?? error)}</div>
  if (!data) return <div className="text-[12px] text-ink-faint">Reading the project…</div>
  const h = horizonOf(data.project, data.records, now)

  const byId = new Map(data.records.map((r) => [r.id, r]))
  const close = (s: HorizonStep) => { const r = byId.get(s.id); if (r) void act({ do: 'done', ids: [s.id] }, [r]) }

  return (
    <Section title="Horizon" hint={<span className="inline-flex items-center gap-2"><span>{h.total > 0 ? `${h.done} of ${h.total} done` : 'nothing counted yet'}</span><HelpButton id="simple.ops.horizon" title="Horizon" /></span>}>
      <div className="flex flex-col gap-3" data-testid="horizon">
        <Group title="Plan" empty="No milestones are set. The plan is the steps below." byId={byId} steps={h.plan} now={now} onPick={onPick} />
        <Group title="Doing now" empty="Nothing is being worked." byId={byId} steps={h.doing} now={now} onPick={onPick} close={past ? undefined : close} busy={busy} />
        <Group title="Next steps" empty="No step is waiting to start." byId={byId} steps={h.next} now={now} onPick={onPick} close={past ? undefined : close} busy={busy} />
        <div>
          <div className="simple-eyebrow mb-1">Waiting on</div>
          {h.waiting.length === 0
            ? <p className="text-[12px] text-ink-faint">Nothing. No step waits on a person, on another step, or on a date that has passed.</p>
            : <ul className="flex flex-col gap-0.5 text-[12px]">{h.waiting.map((w) => (
              <li key={w.id} className="flex items-baseline gap-2"><span aria-hidden className="text-wait">●</span>
                {onPick ? <button type="button" onClick={() => onPick(w.id)} className="text-left text-ink hover:underline">{w.title}</button> : <span className="text-ink">{w.title}</span>}
                <span className="text-ink-faint">{w.why}</span></li>
            ))}</ul>}
        </div>
        <AddLine to={h.id} label="A new task for this project" placeholder="Add a task, in one line" />
        <Said ids={data.records.filter((r) => r.id !== h.id).map((r) => r.id)} />
      </div>
    </Section>
  )
}

/** A step can be taken and dropped on; a milestone takes a task. */
function Step({ r, byId, children }: { r?: TaskRecord; byId: ReadonlyMap<string, TaskRecord>; children: ReactNode }) {
  const line = useLine(r, byId)
  const same = 'data-line' in line
  return <li className="flex items-baseline gap-2" {...(r?.kind ? {} : line)} data-into={same && r?.kind === 'milestone' ? r.id : undefined} data-stone="">{children}{same && !r?.kind && <Grip />}</li>
}

function Group({ title, empty, byId, steps, now, onPick, close, busy }: {
  title: string; empty: string; byId: ReadonlyMap<string, TaskRecord>; steps: readonly HorizonStep[]; now: number; onPick?: (id: string) => void
  close?: (s: HorizonStep) => void; busy?: boolean
}) {
  return (
    <div>
      <div className="simple-eyebrow mb-1">{title}{steps.length > 0 && <span className="ml-1.5 text-ink-faint">{steps.length}</span>}</div>
      {steps.length === 0 ? <p className="text-[12px] text-ink-faint">{empty}</p> : (
        <ul className="flex flex-col gap-0.5 text-[12px]">
          {steps.map((s) => (
            <Step key={s.id} r={byId.get(s.id)} byId={byId}>
              {onPick ? <button type="button" onClick={() => onPick(s.id)} className={cn('min-w-0 flex-1 truncate text-left hover:underline', s.state === 'done' ? 'text-ink-faint' : 'text-ink')}>{s.title}</button> : <span className="min-w-0 flex-1 truncate text-ink">{s.title}</span>}
              <span className={cn('num shrink-0 text-[11px]', s.overdue ? 'text-wait' : 'text-ink-faint')}>{s.due != null ? `${s.overdue ? 'was due ' : 'due '}${when(s.due, now)} · ` : ''}{s.word}</span>
              {close && s.item && s.state !== 'proposed' && <button type="button" className="pl-link" disabled={busy} aria-label={`Mark “${s.title}” done`} onClick={() => close(s)}>Done</button>}
            </Step>
          ))}
        </ul>
      )}
    </div>
  )
}
