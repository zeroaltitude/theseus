// What the stand-in answers: the made-up world of `data.ts` in the protocol's own shapes, for the reads the simple
// pages make. Two things change, as Theseus changes them: what he plans (`plans.ts`), and the project a conversation
// files its work under (issue 157). A page that asks for anything else is told so.
import { refuse, type Answers } from './server.ts'
import { placeOf } from '../../src/lib/plans.ts'
import { atWorkOf, planned } from './plans.ts'
import { todayOf } from './today.ts'
import type { Made } from './data.ts'
import type { NeedsReason, Shelf } from '../../src/protocol.gen/index.ts'
import { DRAWERS } from '../../src/protocol.gen/Shelves.ts'
import { fleetOf, nowOf } from './fleet.ts'
import { logOf, nodesOf } from './log.ts'
import { WHO, healthOf, ledgerOf, ontology, talkOf } from './record.ts'

/** The daemon's one list of what waits for him: every question that is open, every run that ended badly and every task of his that
 *  asks, and what the made-up world says beside them. */
export const needsOf = (w: Made): Record<string, NeedsReason> => ({
  ...Object.fromEntries([...w.views.filter((v) => v.kind === 'question').map((v) => [v.id, v.title] as const), ...(w.confirms ?? []).map((c) => [c.correlation_id, c.plain?.what ?? c.tool] as const)]
    .map(([id, what]) => [id, { what: `Theseus asks: ${what}`, why: 'The work rests until it is answered.', suggest: 'Read it, and choose.' }])),
  ...Object.fromEntries(w.views.filter((v) => v.kind === 'task' && v.shelf === 'needs_you' && ['failed', 'blocked'].includes(v.state)).map((v) => [v.id, { what: `It failed: ${v.title}`, why: v.attention.label, suggest: 'Dismiss it, or have it done again.' }])),
  ...Object.fromEntries(w.records.filter((r) => w.stages[r.id]?.asks && !w.stages[r.id].run && w.shelves?.[r.id] === 'needs_you').map((r) => [r.id, { what: `A task that stands still: ${r.title}`, why: w.stages[r.id].line, suggest: 'Say what becomes of it.' }])),
  ...w.needs,
})

export function answersOf(w: Made, now = Date.now()): Answers {
  const rows = ledgerOf(w.sessions, now)
  const executions = w.sessions.map((s) => ({ execution_id: s.execution_id, session_id: s.session_id, kind: s.kind, state: s.execution_state, turns: s.turns, interrupted: 0, outstanding: 0, queued_results: 0, budget: { limit_usd: 25, spent_usd: s.cost_usd, reserved_usd: 0, held_unknown_usd: 0, available_usd: 25 - s.cost_usd, resets: 0 }, created_at_ms: s.created_at_unix_ms, updated_at_ms: s.last_active_ms }))
  const act = planned(w, now)
  let kept: readonly Shelf[] = []
  const zero = { position: 1, seq: 1 }
  const under = new Map<string, string>([['ses_talk1', 'tsk_tide']])
  const attached = (id: string | undefined) => { const p = w.projects.find((x) => x.id === id); return id ? { id, title: p?.title ?? '', closed: !p || ['done', 'abandoned', 'failed'].includes(p.state) } : undefined }
  const filed = (s: Made['sessions'][number]) => ({ session: s.session_id, title: s.label ?? s.title ?? s.session_id, place: s.started_on === 'discord' ? 'DM @ana' : 'the terminal or the web', shared: false, project: attached(under.get(s.session_id)), last_active_ms: s.last_active_ms })
  return (method, p) => {
    switch (method) {
      case 'project.list': return { projects: p.all ? w.projects : w.projects.filter((x) => !['done', 'abandoned', 'failed'].includes(x.state)) }
      case 'project.show': return w.shows[String(p.id)] ?? refuse()
      case 'place.list': {
        const said = [
          ['discord:dm:1', 'DM @ana', 'ses_talk1', false, 'The table is printed. Shall I send it to the harbour office?'],
          ['web', 'The web', 'ses_talk2', true, 'Which lens is the lighter one, and what does each weigh with its frame on?'],
          ['discord:channel:7', '#harbour', 'ses_talk3', true, 'a picture'],
        ] as const
        return { places: said.map(([place, name, session, yours, line]) => ({ place, name, session, yours, line, at_ms: w.sessions.find((x) => x.session_id === session)?.last_active_ms ?? now })) }
      }
      case 'project.attachments': {
        const all = w.sessions.filter((s) => (p.session ? s.session_id === p.session : s.kind === 'conversation')).sort((a, b) => b.last_active_ms - a.last_active_ms)
        return all.length || !p.session ? { conversations: all.map(filed) } : refuse()
      }
      case 'project.attach': {
        const s = w.sessions.find((x) => x.session_id === p.session)
        const was = under.get(String(p.session))
        const to = p.project && p.project !== 'none' ? String(p.project) : undefined
        if (!s || p.was !== (was ?? 'none')) return refuse()
        if (to) under.set(s.session_id, to)
        else under.delete(s.session_id)
        const now = filed(s)
        return { session: s.session_id, project: to, said: `“${now.title}” ${now.project ? `now files its work under “${now.project.title}”.` : 'is in no project now.'}${was ? ` It was under “${attached(was)!.title}”.` : ''} Future work only. Tasks already started and weekly reviews stay as they are.` }
      }
      case 'project.act': return act(p)
      case 'routine.pause': { const v = w.views.find((x) => x.kind === 'routine' && x.session_id === p.id); if (!v) return refuse(); v.paused = true; v.attention = { ...v.attention, level: 'idle' }; delete w.needs[v.id]; return {} }
      case 'execution.dismiss': { const id = String(p.execution_id); delete w.needs[id]; const v = w.views.find((x) => x.id === id); if (v) v.attention = { ...v.attention, level: 'ready' }; return {} }
      case 'project.next': {
        const rows = w.next.map((id) => w.records.find((r) => r.id === id)!).filter((r) => { const by = new Map(w.records.map((x) => [x.id, x])); let at: string | undefined = r.parent; for (let i = 0; at && i < 64; i++) { if (at === p.project) return true; at = by.get(at)?.parent } return !p.project })
        const of = w.records.find((r) => r.id === p.project)
        return { ask: p.ask ?? 'next', ...(of ? { project: { id: of.id, title: of.title, version: of.version } } : {}), more: 0, rows: rows.map((r) => ({ id: r.id, title: r.title, version: r.version, place: placeOf(r.parent, new Map(w.records.map((x) => [x.id, x]))), stage: w.stages[r.id], priority: w.more[r.id]?.priority, due_at_ms: r.due_at_ms, late: w.late.includes(r.id), nobodys: r.owner === 'agent' })) }
      }
      case 'project.links': return { links: (w.more[String(p.id)]?.links ?? []).map((l) => (/github\.com/.test(l.url) ? { ...l, title: l.title ?? 'The survey’s tide table is a day off', state: 'open' } : l)) }
      case 'project.week': {
        const by = new Map(w.records.map((r) => [r.id, r]))
        const under = w.records.filter((r) => { for (let at = r.parent, i = 0; at && i < 64; at = by.get(at)?.parent, i++) if (at === p.id) return !r.session && !r.kind; return false })
        const row = (r: (typeof under)[number], what: string) => ({ id: r.id, title: r.title, what })
        const next = under.filter((r) => w.next.includes(r.id)).slice(0, 2).map((r) => row(r, w.stages[r.id]?.line ?? ''))
        return { title: w.records.find((r) => r.id === p.id)?.title, since_ms: now - 7 * 86_400_000, moved: under.filter((r) => r.state === 'done').slice(0, 3).map((r) => row(r, 'done')), still: under.filter((r) => w.next.includes(r.id)).slice(0, 3).map((r) => row(r, w.stages[r.id]?.line ?? '')), next, cost_micros: 3_200_000, runs: 2, text: '' }
      }
      case 'project.takers': return { takers: [{ to: 'ses_lensrun', name: 'Find a lens for the harbour light', at_ms: 0 }, { to: 'pnl_reef', name: 'Reef survey', panel: true, at_ms: 0 }] }
      case 'project.habits': return { habits: w.habits }
      case 'project.today': return todayOf(w, now, Number(p.days ?? 1))
      case 'list.kept': return { kept }
      case 'list.keep': { const d = p.drawer as Shelf; kept = DRAWERS.filter((x) => (x === d ? p.keep : kept.includes(x))); return { kept } }
      case 'project.changes': {
        const q = p as { all?: boolean; session?: string }
        const by = new Map(w.records.map((r) => [r.id, r]))
        const at = (ids: string[]) => [...new Map(ids.flatMap((id) => { const r = by.get(id); return r && r.kind !== 'project' ? [placeOf(r.parent, by, r, w.shelves?.[id])] : [] }).map((x) => [`${x.words} ${x.drawer ?? ''}`, x])).values()]
        return { changes: w.changes.filter((c) => q.all || !(c.seen || c.undone || c.told)).filter((c) => !q.session || q.session === c.session).sort((a, b) => b.at_ms - a.at_ms).map((c) => ({ ...c, places: at(c.lines.flatMap((l) => l.ids)) })) }
      }
      case 'task.list': if (p.bare === true) return { tasks: [], records: [], needs: p.needs === true ? needsOf(w) : undefined }
        return { tasks: w.tasks, records: w.records, shelves: w.shelves, stages: w.stages, next: w.next, more: w.more, late: w.late, at_work: atWorkOf(w, now), needs: p.needs === true ? needsOf(w) : undefined, start_usd: 5 }
      case 'work.watch': return { position: 5000, views: w.views, total: w.views.length }
      case 'work.unwatch': case 'session.watch': case 'session.unwatch': case 'narrative.unwatch': return {}
      case 'executions.watch': return { ...zero, executions }
      case 'execution.list': return { executions }
      // What it was for (342): each conversation a place, each task work, and what judging cost.
      case 'fleet.list': return fleetOf(w, now, p ?? {})
      case 'fleet.now': return nowOf(w, now, rows, p ?? {})
      case 'ledger.spend': {
        const of = (key: string, label: string, usd: number, turns: number, model: string, open?: string) => ({
          key, label, usd, turns, sessions: 1, part: key.split(':')[0], open,
          flows: [{ model, usd, turns, usage: { input_tokens: 9_000 * turns, output_tokens: 1_900 * turns, cache_read_input_tokens: 380_000 * turns, cache_creation_input_tokens: 22_000 * turns } }],
        })
        const its = w.sessions.map((s) => of(`${s.kind === 'task' ? 'work' : 'place'}:${s.session_id}`, s.title || s.session_id, s.cost_usd ?? 0, s.turns ?? 1, s.model ?? 'sonnet-5.6', s.session_id))
        const groups = [...its, of('upkeep:judging', 'Judging', 4.5, 31_000, 'jev'), of('upkeep:memory', 'Memory', 1.2, 40, 'haiku-5')]
        return { by: 'part', groups, more: 0, more_usd: 0, total_usd: its.reduce((a, g) => a + g.usd, 0), turns: its.reduce((a, g) => a + g.turns, 0), sessions: its.length, turns_without_cost: 0, no_cost_recorded: false, overlaps: false, building: false, beside_usd: 5.7 }
      }
      case 'log.read': {
        if (p.after) return { turns: [], boats: [], asks: [], last: p.after }
        const log = logOf(now, false, p.to ? 900 - Number(p.to) + 1 : 0)
        return p.to || !p.until_ms ? log : { ...log, turns: log.turns.filter((t) => t.turn.at_ms <= p.until_ms), boats: log.boats.filter((b) => b.start_ms <= p.until_ms) }
      }
      case 'narrative.watch': return { lines: [] }
      case 'confirm.list': return { confirms: w.confirms ?? [] }
      case 'work.answer': w.confirms = (w.confirms ?? []).filter((c) => c.correlation_id !== p.question_id); return {}
      case 'session.list': return { sessions: Array.isArray(p.ids) ? w.sessions.filter((s) => (p.ids as string[]).includes(s.session_id)) : w.sessions }
      case 'health': return healthOf(now, rows.length, w.sessions)
      case 'identity.get': return { identity: WHO, sha256: '3f2a11bb90c4d7e6125f08aa7b3ce941'.repeat(2), keys: [{ algorithm: 'ed25519', public: 'AAAA', ssh: 'ssh-ed25519 AAAA theseus' }, { algorithm: 'ml-dsa-87', public: 'BBBB' }] }
      case 'ledger.tail': {
        const own = p.session_id ? rows.filter((r) => r.session_id === p.session_id) : rows
        const n = Number(p.n ?? 100)
        if (p.after == null) return { rows: own.slice(-n), total: own.length }
        const later = own.filter((r) => r.position > Number(p.after))
        return { rows: later.slice(0, n), total: own.length, ...(later.length > n ? { next: later[n - 1].position } : {}) }
      }
      case 'session.history': {
        const session = w.sessions.find((s) => s.session_id === p.session_id)
        return session ? { session: { ...session, usage: { input_tokens: 210_000, output_tokens: 44_000, cache_read_input_tokens: 2_900_000, cache_creation_input_tokens: 260_000 } }, nodes: p.before ? nodesOf(logOf(now), session.session_id) : talkOf(session.session_id, rows, now), pending_confirms: [] } : refuse()
      }
      // Two labelled items of the talk: a page it read, and a message of the person's.
      case 'content.list': {
        const nodes = talkOf(String(p.session_id), rows, now)
        const label = (n: (typeof nodes)[number] | undefined, flag: string, kind: string, source: string) => (n ? [{ node: n.node_id, state: 'labelled', kind, source, questions: [], topics: [], flags: [{ flag, band: 'act', confidence: 0.93, source, pack: 'content.v5', at_ms: n.at_unix_ms }] }] : [])
        return { items: [...label(nodes.find((n) => n.kind === 'user_message'), 'personal', 'operator_message', 'cockpit'), ...label(nodes.findLast((n) => n.kind === 'tool_result'), 'injection', 'tool_result', 'web.search')] }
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
