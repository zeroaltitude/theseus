// The made-up world's fleet (343), in `fleet.list`'s shape: the decks of the drawing it was built from.
import type { FleetDeck, FleetListResult, FleetNowResult, FleetRow, FleetState, FleetTurn, LedgerEntry } from '../../src/protocol.gen/index.ts'
import type { Made } from './data.ts'

const MIN = 60_000, HOUR = 60 * MIN, DAY = 24 * HOUR
const ROWS: readonly [FleetDeck, string, FleetState, string, string, turns: number, usd: number, ago: number, left?: number][] = [
  ['ship', 'ship', 'talking', 'Theseus', 'talking in DM @ana · deep', 3942, 260.18, 12 * MIN],
  ['out', 'ses_paper', 'waiting', 'Choose the paper for salt air', 'A tide table anyone can read · asked in DM @ana', 4, 2.79, 41 * MIN, 22.21],
  ['out', 'ses_typeface', 'working', 'Set the figures so they read from two metres', 'A tide table anyone can read · asked in DM @ana', 4, 7.56, 2 * MIN, 17.44],
  ['out', 'ses_loads', 'working', 'Add up what each circuit carries', 'The lamp room, rewired · asked in DM @ana', 4, 4.68, MIN, 20.32],
  ['out', 'ses_buoysrun', 'waiting', 'Look into who may service the outer buoys', 'started by Theseus', 4, 7.56, 9 * MIN, 17.44],
  ['back', 'ses_arch01', 'reported', 'How a tide reads at a glance', 'A tide table anyone can read · asked in DM @ana · 1 helper · 1 check', 20, 36.5, 5 * HOUR],
  ['back', 'ses_lensrun', 'reported', 'Compare the two makers of the small lens', 'asked in DM @ana', 4, 7.56, 3 * HOUR],
  ['back', 'ses_boatrun', 'reported', 'Clear the boathouse before the storm', 'asked in DM @ana', 4, 7.56, 5 * HOUR],
  ['back', 'ses_waders', 'reported', 'Tell the small waders apart by their walk', 'Field guide to the shore birds · asked in #harbour', 4, 17.28, 20 * HOUR],
  ['back', 'ses_plates', 'failed', 'Redraw the plates at one scale', 'Field guide to the shore birds · asked in #harbour · two drawings have no known size', 4, 4.32, 27 * HOUR],
  ['port', 'discord:dm:1', 'talking', 'DM @ana', '2 talks', 3120, 212.4, 12 * MIN, 13.8],
  ['port', 'discord:channel:2', 'quiet', '#harbour', 'one talk', 61, 18.2, 5 * HOUR, 22.9],
  ['port', 'web', 'quiet', 'The web', '9 talks', 33, 9.1, 21 * HOUR, 24.4],
  ['port', 'discord:channel:3', 'quiet', '#workshop', 'one talk', 4, 0.12, DAY, 24.9],
  ['port', 'cli', 'quiet', 'The terminal', '574 talks', 580, 20.4, 6 * HOUR, 24.9],
  ['before', 'self-before', 'over', 'Improving himself, before 1 January', 'the old loop, 470 runs; it is gone', 2820, 1040.3, 2 * DAY],
]
const more = (deck: FleetDeck, n: number, from: number): typeof ROWS => Array.from({ length: n }, (_, i) => [deck, `ses_${deck}${i}`, 'reported', `${deck === 'older' ? 'An older' : 'A small'} errand, the ${i + 1}th`, 'asked in DM @ana', 1, 0.4, from + i * 3 * HOUR] as const)

export function fleetOf(w: Made, now: number, p: { older?: boolean; at_ms?: number }): FleetListResult {
  const talk = w.sessions.find((s) => s.session_id === 'ses_talk1')!.session_id
  const at = p.at_ms ?? now
  const rows = [...ROWS, ...more('back', 9, 30 * HOUR), ...(p.older ? more('older', 40, 8 * DAY) : [])].map(([deck, key, state, name, line, turns, usd, ago, left]): FleetRow => ({
    key: deck === 'ship' ? key : deck === 'port' ? `place:${key}` : `work:${key}`, part: deck === 'ship' || deck === 'port' ? 'place' : 'work', deck, state, name, line,
    open: deck === 'before' ? undefined : key.startsWith('ses_') ? key : talk, turns, tools: turns * 3, tokens_in: turns * 443_000, cached: turns * (deck === 'before' ? 314_000 : deck === 'port' ? 398_000 : 381_000), tokens_out: turns * 1900, usd,
    // The questions that are open are asked in his DM.
    ...(key === 'discord:dm:1' && w.confirms?.length && { asks: w.confirms.map((c) => c.correlation_id) }),
    ...(left !== undefined && { limit_usd: 25, left_usd: left }), at_ms: now - ago,
    ...(key === 'ses_arch01' && { hands: [['ses_writ02', 'the writer', false, 5.31], ['ses_revi02', 'the reviewer', true, 5.13]].map(([session, name, check, usd]) => ({ session, under: key, name, check, state: check ? 'sent_back' : 'reported', turns: 4, tools: 12, usd }) as NonNullable<FleetRow['hands']>[number]) }),
  }))
  return { rows: rows.filter((r) => r.at_ms <= at), older: 261, parts: { place: 260.18, work: 1205.14, upkeep: 31.7 }, building: false }
}

/** Who is at work, off the same rows, and each session's name: a task by itself, a conversation by where it is. */
export function nowOf(w: Made, now: number, rows: readonly LedgerEntry[], p: { of?: [string, string | null][]; turns?: number }): FleetNowResult {
  const at = fleetOf(w, now, {}).rows.filter((r) => r.state === 'talking' && r.deck === 'port' || r.deck === 'out' && r.state === 'working')
  const named = (sid: string): [string, string] => {
    const s = w.sessions.find((x) => x.session_id === sid)
    return s?.kind === 'task' ? [`work:${sid}`, s.title ?? sid] : s?.started_on === 'discord' ? ['place:discord:dm:1', 'DM @ana'] : ['place:cli', 'The terminal']
  }
  // What came of each: every third turn said nothing.
  const SAID = ['The table is printed, and the heights read from two metres.', 'Two staples do not hold in that wind; four do.', undefined, 'High water comes first, its height second.']
  const turns = rows.filter((r) => r.kind === 'turn.ended' && r.turn_id && r.session_id).reverse().map((r, i): FleetTurn => {
    const [key, name] = named(r.session_id!), d = r.data as { elapsed_ms?: number; cost_usd?: number; model?: string; tool_calls?: number }
    return { key, name, what: key.startsWith('place:') ? 'place' : i % 5 === 4 ? 'own' : 'task', said: i ? SAID[i % 4] : undefined, runs: i === 0 || undefined, turn: { turn_id: r.turn_id!, session_id: r.session_id!, position: r.position, at_ms: r.at_unix_ms, ms: d.elapsed_ms ?? 0, usd: d.cost_usd ?? 0, loops: 3, calls: d.tool_calls ?? 14, model: d.model } }
  })
  return { at_work: at.map((r) => ({ key: r.key, name: r.name, open: r.open!, since_ms: r.at_ms })), names: (p.of ?? []).map(([s]) => named(s)), turns: p.turns ? turns.slice(0, p.turns) : undefined }
}
