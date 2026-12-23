// What the stand-in answers: the made-up world of `data.ts` in the protocol's own shapes, for the reads the simple
// pages make. Reads only: nothing here changes, so a page that asks for anything else is told so.
import { refuse, type Answers } from './server.ts'
import type { Made } from './data.ts'

export function answersOf(w: Made, now = Date.now()): Answers {
  const zero = { position: 1, seq: 1 }
  return (method, p) => {
    switch (method) {
      case 'project.list': return { projects: p.all ? w.projects : w.projects.filter((x) => !['done', 'abandoned', 'failed'].includes(x.state)) }
      case 'project.show': return w.shows[String(p.id)] ?? refuse()
      case 'task.list': return { tasks: w.tasks, records: w.records, apart: w.apart }
      case 'work.watch': return { position: 5000, views: w.views, total: w.views.length }
      case 'work.unwatch': case 'session.watch': case 'session.unwatch': case 'narrative.unwatch': return {}
      case 'executions.watch': return { ...zero, executions: [] }
      case 'narrative.watch': return { lines: [] }
      case 'confirm.list': return { confirms: [] }
      case 'session.list': return { sessions: w.sessions }
      case 'health': return { status: 'ok', version: '1.0.0', uptime_secs: 86_000, started_at_ms: now - 86_000_000 }
      default: return refuse()
    }
  }
}
