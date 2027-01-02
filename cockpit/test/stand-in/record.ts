// The made-up world's record: a day and a half of ledger rows (calls, turns, a few failures), what was said in one
// session, and health. Counts and times come from a small seeded generator, so two runs draw the same charts.
import type { LedgerEntry, NodeInfo, SessionInfo } from '../../src/protocol.gen/index.ts'

const MIN = 60_000
const HOUR = 60 * MIN
const seeded = (s: number) => () => { s = (s * 1664525 + 1013904223) >>> 0; return s / 2 ** 32 }
const MODELS = [
  { provider: 'anthropic', model: 'claude-opus-5-6', share: 0.45, first: 1900, whole: 21_000, cost: 0.19, limit: 4_000_000 },
  { provider: 'anthropic', model: 'claude-sonnet-5-6', share: 0.8, first: 1100, whole: 9_800, cost: 0.05, limit: 4_000_000 },
  { provider: 'openai', model: 'gpt-6-astra', share: 0.93, first: 2600, whole: 26_000, cost: 0.12, limit: 2_000_000 },
  { provider: 'zai', model: 'glm-5.3-flash', share: 1, first: 520, whole: 3_100, cost: 0.004, limit: 1_000_000 },
] as const

export function ledgerOf(sessions: readonly SessionInfo[], now: number): LedgerEntry[] {
  const r = seeded(276)
  const rows: LedgerEntry[] = []
  let position = 0
  const row = (at: number, kind: string, session: string | null, turn: string | null, data: unknown) => rows.push({ position: ++position, at_unix_ms: Math.round(at), kind, session_id: session, turn_id: turn, data })
  for (let i = 0, at = now - 34 * HOUR; at < now - 90_000; i++) {
    const hour = new Date(at).getHours()
    const s = sessions[Math.floor(r() * sessions.length)].session_id
    const turn = `trn_${i}`
    const loops = 1 + Math.floor(r() * 5)
    let t = at, cost = 0, tools = 0
    row(t, 'turn.started', s, turn, {})
    const spans: unknown[] = []
    const pick = r()
    const m = MODELS.find((x) => pick < x.share)!
    for (let l = 0; l < loops; l++) {
      const first = m.first * (0.6 + r()), total = m.whole * (0.35 + r() * 1.5)
      const usage = { input_tokens: Math.round(900 + r() * 5000), output_tokens: Math.round(200 + r() * 2200), cache_read_input_tokens: Math.round(20_000 + r() * 70_000), cache_creation_input_tokens: Math.round(r() * 9000) }
      const c = m.cost * (0.4 + r() * 1.4)
      const from = t
      t += total
      cost += c
      row(t, 'provider.call', s, turn, { provider: m.provider, model: m.model, cost_usd: c, loop: l, stop_reason: l < loops - 1 ? 'tool_use' : 'end_turn', usage, timing: { first_byte_ms: first * 0.7, first_token_ms: first, total_ms: total }, rate_limit: { requests_limit: 4000, requests_remaining: Math.round(3100 + r() * 800), tokens_limit: m.limit, tokens_remaining: Math.round(m.limit * (0.3 + r() * 0.6)) }, request_id: `req_${position}` })
      spans.push({ name: `loop ${l + 1}`, kind: 'loop', start_us: (from - at) * 1000, end_us: (t - at) * 1000, attrs: {}, children: [{ name: m.model, kind: 'model', start_us: (from - at) * 1000, end_us: (t - at) * 1000, attrs: usage }] })
      if (l < loops - 1) { const took = 300 + r() * 5000; spans.push({ name: 'fs.read', kind: 'tool', start_us: (t - at) * 1000, end_us: (t - at + took) * 1000, attrs: { tool: 'fs.read' } }); t += took; tools++; if (r() < 0.06) row(t, 'tool.failed', s, turn, { tool: 'web.fetch', error: 'the page did not answer in 20 s' }) }
    }
    row(t, 'turn.trace', s, turn, { name: 'turn', kind: 'turn', start_us: 0, end_us: (t - at) * 1000, attrs: {}, children: spans })
    row(t, 'turn.ended', s, turn, { elapsed_ms: t - at, first_token_ms: m.first, loops, tool_calls: tools, cost_usd: cost, model: m.model, stop_reason: 'end_turn', usage: { input_tokens: 4000 * loops, output_tokens: 1200 * loops, cache_read_input_tokens: 50_000 * loops, cache_creation_input_tokens: 3000 } })
    if (r() < 0.03) row(t + 50, 'provider.error', s, turn, { provider: m.provider, class: 'overloaded', error: 'the provider was busy' })
    at = t + (hour > 7 && hour < 23 ? 4 : 26) * MIN * (0.3 + r() * 1.4)
  }
  // One failure is always recent: how many turns fit since any hour of the day depends on when this is run.
  row(now - 30_000, 'provider.error', sessions[0].session_id, null, { provider: MODELS[0].provider, class: 'overloaded', error: 'the provider was busy' })
  return rows
}

/** What was said in the session the pictures open. */
export function talkOf(session: string, rows: readonly LedgerEntry[], now: number): NodeInfo[] {
  const turns = rows.filter((x) => x.kind === 'turn.ended' && x.session_id === session).map((x) => x.turn_id!).slice(-3)
  const [a, b, c] = [turns[0] ?? 'trn_a', turns[1] ?? 'trn_b', turns[2] ?? 'trn_c']
  const out: NodeInfo[] = []
  const node = (kind: string, turn: string, ago: number, text: string, detail: Record<string, unknown> | null = null) => out.push({ node_id: `nod_${out.length}`, kind, session_id: session, position: out.length + 1, at_unix_ms: now - ago, turn_id: turn, loop_index: 0, text, detail, bytes: text.length })
  const tool = (turn: string, ago: number, name: string, input: object, said: string) => {
    const id = `tu_${out.length}`
    node('tool_call', turn, ago, JSON.stringify(input), { tool_use_id: id, tool: name, input })
    node('tool_result', turn, ago - 900, said, { tool_use_id: id, tool: name, is_error: false })
  }
  node('user_message', a, 5.4 * HOUR, 'How should a tide read at a glance? I want one page a month on the harbour wall. Let an architect, a writer and a reviewer work it out, and keep the reviewer blind to the notes.')
  tool(a, 5.39 * HOUR, 'fs.read', { path: 'notes/harbour-wall.md' }, 'Seen from two metres, in wind, by people holding a rope.')
  node('assistant_message', a, 5.38 * HOUR, 'I’ll set up a panel of three. The architect settles **what a person looks for first**, the writer draws it, and the reviewer reads only the drawing.\n\nIt may take two rounds. I’ll come back with the page and what is left for you to choose.')
  node('user_message', b, 4.2 * HOUR, 'Why did the first round not pass?')
  node('assistant_message', b, 4.19 * HOUR, 'The reviewer had to read the legend before the page made sense, which is one step too many for someone on a quay.\n\nThree things change in the second drawing:\n\n- the legend goes, and each high water carries its own time and height;\n- the grid goes, and only the noon line stays, so the month still lines up;\n- the figures sit *on* the curve and not beside it.\n\nNothing else moves. If a third round were needed I would ask you first.')
  node('user_message', c, 14 * MIN, 'And the paper?')
  tool(c, 13.6 * MIN, 'web.search', { query: 'matt or gloss print outdoors salt air low sun' }, 'Four pages, two of them makers’ own figures.')
  node('assistant_message', c, 12 * MIN, 'That one is yours to choose. **Matt** is easier to read in low sun. **Gloss** lasts about twice as long in salt air, by the makers’ own figures. Both cost the same, and the page is changed every month, so I would take matt: it never has to last.')
  return out
}

/** Who the made-up server is (372). */
export const WHO = { state: 'ready', id: 'ed25519+ml-dsa-87:3f2a11bb90c4d7e6125f08aa7b3ce941', fingerprint: '3f2a 11bb 90c4 d7e6 125f 08aa 7b3c e941', made_at_ms: 1_790_000_000_000, origin: 'first' }

/** Health, as far as the simple pages read it. */
export const healthOf = (now: number, rows: number, sessions: readonly SessionInfo[]) => ({
  name: 'theseusd', version: '1.0.0', protocol: '1', identity: WHO, build: { commit: '0000000', dirty: false }, uptime_secs: 412_300, sessions: 214, turns: 3_902, profile: 'deep', model: 'claude-opus-5-6', provider: 'anthropic', providers: ['anthropic', 'openai', 'zai'],
  secrets_resolved: [], secrets: { ready: ['one', 'two', 'three'], resolving: [], failed: [] }, config: { state: 'confirmed', source: 'the configuration file' }, startup: [], usage_total: { input_tokens: 9_100_000, output_tokens: 2_400_000, cache_read_input_tokens: 210_000_000, cache_creation_input_tokens: 14_000_000 },
  provider_errors: 2, tui_notify: 'off', ledger_rows: 184_220 + rows, telemetry: { enabled: false }, kernel: { accepting: true, admission_ceiling: 8, turns_held: 0, executions_by_state: Object.fromEntries(['running', 'waiting'].map((x) => [x, sessions.filter((s) => s.execution_state === x).length])), actions_by_state: { running: 2, succeeded: 14_310, failed: 61 }, quarantined_completions: 0, startup: null, spend_limit_usd: 25, spend_limit_mode: 'ask', lingering_wrappers: 0 },
  children: { running: 0 }, broker: [], cost_usd_total: 1_284.4, catalog_version: '1', bindings: [], narrative: true, context: { files: [] }, tightenings: [], wakes: [{ wake_id: 'wak_1', short: 'wak1', session_id: 'ses_talk1', execution_id: 'exe_talk1', due_at_ms: now + 40 * MIN, due_local: 'in 40 minutes', note: 'High water: is the page still on the wall?', set_at_ms: now - HOUR, state: 'pending' }], web: { enabled: true }, disk: { free_mb: 412_000, total_mb: 953_000, floor_mb: 5_000, warn_mb: 20_000 }, binary: { newer: false }, machine: { host: 'harbour-light', cores: 64, load: [11.4, 9.2, 8.8], more_disks: 0, memory_total_bytes: 123 * 1024 ** 3, memory_available_bytes: 96 * 1024 ** 3, disks: [{ point: '/home', records: true, state: 'ok', free_bytes: 200 * 1024 ** 3, total_bytes: 295 * 1024 ** 3 }, { point: '/scratch', builds: true, state: 'low', free_bytes: 210 * 1024 ** 3, total_bytes: 3500 * 1024 ** 3 }, { point: '/', state: 'ok', free_bytes: 88 * 1024 ** 3, total_bytes: 96 * 1024 ** 3 }] },
  spool: { files: 0, bytes: 0 }, store: { refused_records: 0 }, resident: { rss_bytes: 412_000_000 }, memory: { mode: 'live', arm: 'rerank', retention: 'unbuilt', nodes: 0, events: 0, sorted_ms: now - 4 * 3_600_000 }, judge: { enabled: true, packs: ['loop.v1: live'], breaker: 'closed', breakers: ['rerank: closed'], in_flight: 0, day: '', calls_today: 1_204, failed_today: 0, skipped_today: 0, spend_today_usd: 0.14, limit_usd: 1, paused: false, shed: 0, key: 'ready', gone: '', notices: 'on' }, aws: { accounts: [{ account: '000000000000', region: 'eu-north-1', regions: ['eu-north-1'], state: 'bound', calls: 0, failed: 0, durability: { state: 'caught_up', bucket: 'harbour-copy', prefix: 'store/', table: 'store', lag_ms: 0, shipped_to_position: 48_210, last_shipped_unix_ms: now - 28_000, segments: 3, tails: 40, blobs: 12, rows: 900, bytes: 4_100_000, settings_files: 12, settings_unix_ms: now - 7_200_000 } }] }, index: { state: 'ready', status: { nodes: 48_210, mode: 'by_words', lag: { bytes: 0, ms: 0 } } }, started_at_ms: now - 412_300_000,
})

const MEMBERS: Array<[string, string[]]> = [['cat_t1', ['ses_talk1', 'ses_gauge', 'ses_constituents', 'ses_checkyear']], ['cat_t2', ['ses_paper', 'ses_typeface']], ['cat_t5', ['ses_talk2', 'ses_openings', 'ses_lens']], ['cat_p1', ['ses_talk1', 'ses_gauge']]]

/** People and topics, for the Memories page. */
export function ontology() {
  const c = (id: string, kind: string, name: string, description: string, members: number, parent?: string) => ({ id, kind, name, description, members, parent, added_by: 'theseus', handles: [], guidance: null })
  return {
    kinds: [], proposals: [], memberships: MEMBERS.flatMap(([category, sessions]) => sessions.map((session_id, i) => ({ session_id, kind: category.startsWith('cat_p') ? 'person' : 'topic', category, origin: 'judge', as_of_ms: 1000 - i }))), categories: [
      c('cat_p1', 'person', 'The harbour master', 'Knows every mooring by its rope', 2), c('cat_p2', 'person', 'The lamp keeper', 'Tends the light and the garden', 9), c('cat_p3', 'person', 'The printer', 'Prints the monthly page', 4), c('cat_p4', 'person', 'The bird warden', '', 6),
      c('cat_t1', 'topic', 'Tides', 'Heights, times and how people read them', 4), c('cat_t2', 'topic', 'Printing', 'Paper, ink and what lasts outdoors', 2), c('cat_t3', 'topic', 'Spring tides', 'The two high weeks of the month', 7, 'cat_t1'), c('cat_t4', 'topic', 'Shore birds', 'Told apart by how they move', 18), c('cat_t5', 'topic', 'Lighthouses', 'Lenses, wiring and the words they flash', 3), c('cat_t6', 'topic', 'Ropes and knots', '', 5),
    ],
  }
}
