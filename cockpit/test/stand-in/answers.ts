// What the stand-in answers: the made-up world of `data.ts` in the protocol's own shapes, for the reads the simple
// pages make. Reads only: nothing here changes, so a page that asks for anything else is told so.
import { refuse, type Answers } from './server.ts'
import type { Made } from './data.ts'
import { healthOf, ledgerOf, ontology, talkOf } from './record.ts'

export function answersOf(w: Made, now = Date.now()): Answers {
  const rows = ledgerOf(w.sessions, now)
  const executions = w.sessions.map((s) => ({ execution_id: s.execution_id, session_id: s.session_id, kind: s.kind, state: s.execution_state, turns: s.turns, interrupted: 0, outstanding: 0, queued_results: 0, budget: { limit_usd: 25, spent_usd: s.cost_usd, reserved_usd: 0, held_unknown_usd: 0, available_usd: 25 - s.cost_usd, resets: 0 }, created_at_ms: s.created_at_unix_ms, updated_at_ms: s.last_active_ms }))
  const zero = { position: 1, seq: 1 }
  return (method, p) => {
    switch (method) {
      case 'project.list': return { projects: p.all ? w.projects : w.projects.filter((x) => !['done', 'abandoned', 'failed'].includes(x.state)) }
      case 'project.show': return w.shows[String(p.id)] ?? refuse()
      case 'task.list': return { tasks: w.tasks, records: w.records, apart: w.apart }
      case 'work.watch': return { position: 5000, views: w.views, total: w.views.length }
      case 'work.unwatch': case 'session.watch': case 'session.unwatch': case 'narrative.unwatch': return {}
      case 'executions.watch': return { ...zero, executions }
      case 'execution.list': return { executions }
      case 'narrative.watch': return { lines: [] }
      case 'confirm.list': return { confirms: [] }
      case 'session.list': return { sessions: Array.isArray(p.ids) ? w.sessions.filter((s) => (p.ids as string[]).includes(s.session_id)) : w.sessions }
      case 'health': return healthOf(now, rows.length, w.sessions)
      case 'ledger.tail': {
        const own = p.session_id ? rows.filter((r) => r.session_id === p.session_id) : rows
        const n = Number(p.n ?? 100)
        if (p.after == null) return { rows: own.slice(-n), total: own.length }
        const later = own.filter((r) => r.position > Number(p.after))
        return { rows: later.slice(0, n), total: own.length, ...(later.length > n ? { next: later[n - 1].position } : {}) }
      }
      case 'session.history': {
        const session = w.sessions.find((s) => s.session_id === p.session_id)
        return session ? { session: { ...session, usage: { input_tokens: 210_000, output_tokens: 44_000, cache_read_input_tokens: 2_900_000, cache_creation_input_tokens: 260_000 } }, nodes: talkOf(session.session_id, rows, now), pending_confirms: [] } : refuse()
      }
      case 'compilation.list': return { compilations: [] }
      case 'profile.list': return { live: 'deep', profiles: [{ name: 'deep', model: 'claude-opus-5-6', provider: 'anthropic', live: true, available: true }, { name: 'quick', model: 'claude-sonnet-5-6', provider: 'anthropic', live: false, available: true }] }
      case 'mcp.prompts': return { prompts: [] }
      case 'ontology.list': return ontology()
      case 'import.list': return { tags: [] }
      case 'import.sessions': return { all: 0, total: 0, episodes: [] }
      case 'memory.search': return { outcome: 'ran', admitted: [{ node_id: 'nod_1', chunk: 0, session_id: 'ses_talk1', text: 'The page hangs where the wind reaches it: two staples do not hold, four do.' }, { node_id: 'nod_2', chunk: 0, session_id: 'ses_talk2', text: 'High water is what people ask for first; how high comes second, and only in spring.' }] }
      default: return refuse()
    }
  }
}
