// What the daemon would say of a made-up board: each view, session, task and planned record given its `shelf` (GitHub issue
// 166), so a fixture reads as the wire does. The rule is the daemon's (`theseus_protocol::work::shelf`, tested there row by
// row); this only stands in for it where there is no daemon, and no page may import it.
import type { SessionInfo, Shelf, TaskInfo, TaskRecord, WorkView } from '../src/protocol.gen/index.ts'

const ENDED: Readonly<Record<string, Shelf>> = { done: 'done', complete: 'done', failed: 'failed', budget_exhausted: 'failed', cancelled: 'dropped', expired: 'dropped', abandoned: 'dropped' }
const DAY = 86_400_000
const WORKS = new Set(['running', 'queued', 'waiting'])

const ofView = (v: WorkView, up: WorkView | undefined, last: number, now: number): Shelf | undefined => {
  if (v.attention?.level === 'needs_you') return 'needs_you'
  if (v.paused && !ENDED[v.state] && !v.dismissed) return 'paused'
  if (v.kind === 'system' || (v.kind === 'job' && (ENDED[v.state] || (up && WORKS.has(up.state))))) return undefined
  if (v.kind === 'wake' || v.kind === 'routine' || v.kind === 'watch') return ENDED[v.state] ? undefined : 'scheduled'
  if (v.started?.others) return 'agents'
  if (v.dismissed) return 'dismissed'
  if (v.panel && !v.panel.ended) return 'in_flight'
  if (ENDED[v.state]) return v.dismissed ? 'dismissed' : ENDED[v.state]
  if (v.kind === 'task' && v.next_at_ms && v.state !== 'running') return 'scheduled'
  if (WORKS.has(v.state)) return 'in_flight'
  return v.kind === 'conversation' ? (now - last < 3 * DAY ? 'conversation' : 'quiet') : undefined
}

interface Board { views: readonly WorkView[]; tasks: readonly TaskInfo[]; sessions: readonly SessionInfo[]; records: readonly TaskRecord[]; now: number }

export function shelved<T extends Board>(b: T): T & { shelves: Record<string, Shelf | undefined> } {
  const byId = new Map(b.views.map((v) => [v.id, v]))
  const bySession = new Map(b.views.filter((v) => v.kind === 'conversation' || v.kind === 'task').map((v) => [v.session_id, v]))
  const last = new Map(b.sessions.map((s) => [s.session_id, s.last_active_ms]))
  const views = b.views.map((v) => ({ ...v, shelf: v.shelf ?? ofView(v, v.parent ? byId.get(v.parent) : undefined, last.get(v.session_id ?? '') ?? b.now, b.now) }))
  const seen = new Map(views.filter((v) => v.kind === 'conversation' || v.kind === 'task').map((v) => [v.session_id, v.shelf]))
  const tasks = b.tasks.map((t) => ({
    ...t, shelf: t.shelf ?? seen.get(t.task_id) ?? (t.attention?.level === 'needs_you' ? 'needs_you' as const : t.started?.others ? 'agents' as const : t.state === 'failed' ? 'dismissed' as const : ENDED[t.state] ?? (t.starts_at_ms ? 'scheduled' as const : 'in_flight' as const)),
  }))
  const sessions = b.sessions.map((s) => ({
    ...s, shelf: s.shelf ?? seen.get(s.session_id) ?? (s.pending_confirms > 0 ? 'needs_you' as const : s.started?.others ? 'agents' as const : s.retired || b.now - s.last_active_ms >= 3 * DAY ? 'quiet' as const : 'conversation' as const),
  }))
  const recordOf = (r: TaskRecord): Shelf | undefined => {
    // One a run works on is the run's; so is a step a run wrote for itself.
    if (r.session || bySession.has(`ses_${r.id.slice(4)}`)) return undefined
    if (r.kind === 'project') return r.state === 'done' ? 'done' : 'open'
    if (r.proposal || r.state === 'waiting_human' || ((r.state === 'proposed' || r.state === 'failed') && r.origin.principal !== 'self')) return 'needs_you'
    if (r.state === 'blocked' || r.state === 'suspended') return 'paused'
    if (ENDED[r.state]) return ENDED[r.state]
    if (r.state === 'in_progress' && r.claim) return 'in_flight'
    return r.due_at_ms ? 'scheduled' : 'open'
  }
  const shelves = Object.fromEntries(b.records.map((r) => [r.id, recordOf(r)]))
  return { ...b, views, tasks, sessions, shelves }
}
