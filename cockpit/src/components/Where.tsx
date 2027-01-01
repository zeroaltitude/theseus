// "Where": one choice for the pages that show one place's or one task's things (Policy, Judgment). The places he talks in
// first, then the tasks out now; what an address names is offered too, by its name.
import type { SessionListResult } from '@protocol'
import { useRpc } from '@/lib/rpc'
import { short } from '@/lib/format'
import { usePlaces } from '@/ops/usePlaces'

const OUT = new Set(['running', 'queued', 'waiting'])

export function Where({ id, value, all, onPick, className }: { id?: string; value: string; /** what nothing chosen means */ all: string; onPick: (session: string | null) => void; className?: string }) {
  const places = usePlaces().data?.places ?? []
  const { data } = useRpc<SessionListResult>('session.list', undefined, 0)
  const tasks = (data?.sessions ?? []).filter((s) => s.kind === 'task' && OUT.has(s.execution_state ?? ''))
  const other = value && !places.some((p) => p.session === value) && !tasks.some((t) => t.session_id === value)
  const known = data?.sessions.find((s) => s.session_id === value)
  return (
    <select id={id} aria-label="Where" value={value} onChange={(e) => onPick(e.target.value || null)} className={className}>
      <option value="">{all}</option>
      {other && <option value={value}>{known?.title || known?.label || short(value)}</option>}
      {places.length > 0 && <optgroup label="Places">{places.map((p) => <option key={p.place} value={p.session}>{p.name}</option>)}</optgroup>}
      {tasks.length > 0 && <optgroup label="Tasks out now">{tasks.map((t) => <option key={t.session_id} value={t.session_id}>{t.title || short(t.session_id)}</option>)}</optgroup>}
    </select>
  )
}
