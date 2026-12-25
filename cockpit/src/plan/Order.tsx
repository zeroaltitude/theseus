// A task's place in his own order (GitHub issue 157), without dragging it: three buttons on its page, for a thumb and for
// one who does not drag. The keys do the same (Alt with the arrows and Home, `Drag.tsx`).
import { ArrowDown, ArrowUp, ArrowUpToLine } from 'lucide-react'
import type { TaskListResult, TaskRecord } from '@protocol'
import { useRpc } from '@/lib/rpc'
import { besides, canTake, stepAct, type Step } from './drag'
import { useStep } from './Drag'

const EVERY = {}
const STEPS: ReadonlyArray<{ id: Step; words: string; Icon: typeof ArrowUp }> = [
  { id: 'first', words: 'First', Icon: ArrowUpToLine }, { id: 'earlier', words: 'Earlier', Icon: ArrowUp }, { id: 'later', words: 'Later', Icon: ArrowDown },
]

export function Order({ r, records, className }: { r: TaskRecord; records: readonly TaskRecord[]; className?: string }) {
  const { data } = useRpc<TaskListResult>('task.list', EVERY, 0)
  const step = useStep()
  const by = new Map(records.map((x) => [x.id, x]))
  const his = data?.stages ?? EVERY
  const next = data?.next ?? []
  if (!canTake(r, his)) return null
  const list = besides(r, by, next, his)
  if (list.length < 2) return null
  return (
    <div className={className} role="group" aria-label="Its place in your order">
      <span className="pl-place">{list.findIndex((x) => x.id === r.id) + 1} of {list.length} here</span>
      {STEPS.map(({ id, words, Icon }) => { const a = stepAct(r, id, by, next, his); return <button key={id} type="button" className="pl-btn" disabled={!a} onClick={() => a && step(a)}><Icon size={13} aria-hidden /> {words}</button> })}
    </div>
  )
}
