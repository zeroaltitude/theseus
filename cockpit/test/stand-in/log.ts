// The Log's made-up day for the pictures (352): two places and the terminal, a talk he went on in four times, a report, a
// reminder, tasks beside them, one that failed and one that is out. Every word is invented. `busy` is a day of 23 talks.
import type { LogBoat, LogResult, LogTurn, NodeInfo } from '@protocol'
import type { Answers } from './server.ts'

const MIN = 60_000
const P = { dm: ['place:discord:dm:1', 'DM @ana', 'ses_talk1'], sea: ['place:discord:channel:7', '#harbour', 'ses_talk3'], web: ['place:web', 'The web', 'ses_talk2'], cli: ['place:cli', 'The terminal', 'ses_logcli'] } as const
type Said = [at: string, place: keyof typeof P, who: string, said: string, answer: string, calls: number, secs: number, usd: number, on?: number]
const DAY: Said[] = [
  ['06:12', 'cli', 'claude', 'Check the links on the harbour page.', 'Two are dead: the tide office and the old lifeboat.', 9, 38, 0.04],
  ['07:02', 'dm', 'You', 'Good morning. What is left for the page on the wall?', 'Three things: the paper, the size of the figures, and a frame that opens with one hand. I can start on the first two now.', 4, 60, 0.31],
  ['07:31', 'sea', 'ben', 'When is high water tonight?', 'At ten past six, and it is a big one: 5.9 metres.', 1, 12, 0.02],
  ['09:05', 'dm', 'You', 'Matt then. And make next month’s page too.', 'Both are done. The paper comes on the 4th, and February’s page is drawn.', 31, 1560, 3.12, 4],
  ['09:48', 'dm', 'A report came back', '', 'The figures read from two metres at 38 points. I put the strip on your desk.', 3, 50, 0.22],
  ['11:15', 'web', 'You', 'Which lens was it, the small one?', 'The northern maker’s, 120 millimetres, with the steel ring.', 2, 20, 0.06],
  ['12:04', 'dm', 'A reminder', 'High water: is the page still on the wall?', 'It hangs. Two staples hold, and the lower corner is a little loose.', 2, 31, 0.11],
  ['13:05', 'dm', 'You', 'Is the boathouse clear for the storm?', 'Not yet: the door is locked. I need the key, or somebody who has it.', 6, 120, 0.44],
]
/** What else a day may hold: `log.read` of the picture `log-hard`. */
const HARD: Said[] = [
  ['09:00', 'dm', 'You', 'Run the tests of the tide table.', 'They run; I tell you when they are through.', 3, 20, 0.1],
  ['09:04', 'dm', 'You', 'And the weather on Saturday?', 'Dry, with a wind from the west.', 1, 9, 0.02],
  ['10:10', 'web', 'You', 'Is the boathouse clear?', '', 2, 0, 0],
  ['11:30', 'dm', 'You', 'erased', 'I put it away.', 1, 6, 0.01],
  ['12:20', 'dm', 'You', 'Order the steel ring.', 'I order it now.', 2, 15, 0.05],
]
const TASKS: [name: string, start: string, end: string, usd: number, line: string, failed?: boolean][] = [
  ['Choose the paper for salt air', '07:03', '09:04', 2.1, 'Matt, 120 grams, and it lies flat.'], ['Set the figures so they read from two metres', '07:03', '09:47', 1.9, '38 points does it.'],
  ['Compare the two makers of the small lens', '07:38', '08:20', 7.56, 'Both fit; the northern one sends within a week.'], ['Look into who may service the outer buoys', '08:20', '', 1.2, ''],
  ['Measure the two drawings', '07:50', '08:21', 0.9, '31 and 44 centimetres.'], ['Order the steel ring', '07:52', '08:22', 0.3, 'It comes on Thursday.'], ['Count the lanterns', '07:55', '08:24', 0.3, 'Forty-one.'],
  ['Redraw the plates at one scale', '12:33', '12:40', 0.48, 'Failed: two of the drawings have no known size.', true], ['Add up what each circuit carries', '13:09', '', 0.1, ''],
]
const mins = (t: string) => Number(t.slice(0, 2)) * 60 + Number(t.slice(3))
const NOW = '13:16'

/** A day as `log.read` answers it, which ends `back` days before now. */
export function logOf(now: number, busy = false, back = 0, day = DAY): LogResult {
  const at = (t: string) => now - back * 1440 * MIN - (mins(busy ? '21:40' : NOW) - mins(t)) * MIN
  const turns: LogTurn[] = []
  const boats: LogBoat[] = []
  const talk = ([t, p, who, said, answer, calls, secs, usd, on = 0]: Said) => {
    const [key, name, session_id] = P[p]
    for (let i = 0; i <= on; i++) {
      const ms = (secs * 1000) / (on + 1)
      const woke = / /.test(who) ? who : undefined
      turns.push({
        turn: { turn_id: `trn_log${back}_${t.replace(':', '')}${i || ''}`, session_id, position: 1000 + turns.length * 10, at_ms: at(t) + (i + 1) * ms, ms, usd: usd / (on + 1), loops: 2, calls: Math.floor(calls / (on + 1)) + (i < calls % (on + 1) ? 1 : 0), model: 'sonnet-5.6' },
        key, name, from: 995 + turns.length * 10, ...(i ? { on: true } : { woke, who: woke ? undefined : who, said: said || undefined }), answer: i === on ? answer : undefined,
      })
    }
  }
  const boat = (id: string, name: string, start: number, end: number | undefined, usd: number, line: string, failed?: boolean) =>
    boats.push({ session_id: id, name, state: !end ? 'working' : failed ? 'failed' : 'reported', start_ms: start, end_ms: end, usd, line: line || undefined, turns: [end ?? start + MIN] })
  if (back) {
    talk(['10:40', 'dm', 'You', 'Is the map room open?', 'Drawer seven is the last one.', 3, 40, 0.21])
    talk(['12:58', 'dm', 'You', 'Can the page say what a spring tide is?', 'Yes: one line under the title, in words a child knows. I make it tonight.', 14, 540, 1.2, 2])
    boat('ses_logb0', 'The tide page says what a spring tide is', at('13:02'), at('13:14'), 2.9, 'It says it, in eleven words.')
  } else if (busy) {
    for (let i = 0; i < 23; i++) talk([`${String(7 + Math.floor((i * 38) / 60)).padStart(2, '0')}:${String((i * 38) % 60).padStart(2, '0')}`, i % 6 === 4 ? 'sea' : i % 9 === 7 ? 'web' : 'dm', i % 8 === 5 ? 'A report came back' : i % 6 === 4 ? 'ben' : 'You', i % 8 === 5 ? '' : DAY[1 + (i % 3)][3], DAY[i % 8][4], 1 + ((i * 7) % 50), 9 + ((i * 97) % 2400), 0.02 + ((i * 1.7) % 6), i % 5 === 2 ? 1 + (i % 6) : 0])
    for (let i = 0; i < 40; i++) { const s = at('07:05') + (i % 14) * 62 * MIN + i * 7000; boat(`ses_logb${i}`, `${TASKS[i % 9][0]}, part ${1 + Math.floor(i / 9)}`, s, i > 37 ? undefined : s + (20 + ((i * 13) % 90)) * MIN, 0.4 + (i % 11), i % 13 === 6 ? 'Failed: two of the drawings have no known size.' : 'It is as you asked, and nothing is left for you.', i % 13 === 6) }
  } else {
    day.forEach(talk)
    TASKS.forEach(([name, s, e, usd, line, failed], i) => boat(name.startsWith('Look') ? 'ses_logasks' : `ses_logb${i + 1}`, name, at(s), e ? at(e) : undefined, usd, line, failed))
  }
  return { turns, boats, asks: [], last: 2000, older: back > 1 ? undefined : [900 - back, at(busy ? '07:00' : '06:00') - (back ? 0 : 600) * MIN] }
}

/** A day with a restart, an answer that came late, an erased message and a failure after an answer. */
export function hardOf(now: number): LogResult {
  const turns = logOf(now, false, 0, HARD).turns
  const [tests, , cut, , ring] = turns
  const on = (of: LogTurn, mins: number, more: Partial<LogTurn>, failed = false): LogTurn => ({ ...of, on: true, who: undefined, said: undefined, answer: undefined, ...more, turn: { ...of.turn, turn_id: `${of.turn.turn_id}on`, position: of.turn.position + 5, at_ms: of.turn.at_ms + mins * MIN, ms: 9000, failed } })
  Object.assign(cut, { cut: true, answer: undefined })
  Object.assign(turns[1], { more: 1 })
  return { turns: [...turns, on(tests, 14, { since_ms: tests.turn.at_ms - 5000, answer: 'All 400 tests passed.' }), on(cut, 2, { answer: 'It is clear; two boats stand in it.' }), on(ring, 3, {}, true)], boats: [], asks: [], last: 2000 }
}

/** The nodes of the day's talks: what was said, one call, and why he went on. */
export function nodesOf(log: LogResult, session: string): NodeInfo[] {
  return log.turns.filter((t) => t.turn.session_id === session).flatMap((t) => {
    const { turn_id, position, at_ms, ms } = t.turn
    const node = (i: number, kind: string, text: string, detail: Record<string, unknown> = {}): NodeInfo => ({ node_id: `${turn_id}_${i}`, kind, session_id: session, position: position - 5 + i, at_unix_ms: at_ms - ms + i * 1000, turn_id, text, detail, bytes: 1, ...(kind === 'user_message' ? { author: t.who === 'You' ? 'web#1' : `discord:${t.who}` } : {}) })
    return [
      ...(t.said && !t.woke ? [node(0, 'user_message', t.said)] : []),
      ...(t.on ? [node(0, 'tool_result', 'ok', { tool_use_id: `${turn_id}_w`, tool: 'proc.run', late: true, status: 'ok' })] : []),
      node(1, 'assistant_message', t.answer ? '' : 'Matt it is. I order it now, and draw February while we wait for the shop.', { tool_calls: [{ id: `${turn_id}_c`, name: 'web_search', input: { query: 'paper' } }] }),
      node(2, 'tool_call', '', { tool_use_id: `${turn_id}_c`, tool: t.on ? 'fs.read' : 'web.search', plan: { summary: 'the shop’s page' } }), node(3, 'tool_result', 'ok', { tool_use_id: `${turn_id}_c`, status: 'ok' }),
      ...(t.answer ? [node(4, 'assistant_message', t.answer)] : []),
    ]
  })
}

/** Which place runs on which conversation now: none on one it moved on from. */
const RUNS: Record<string, string> = { ses_talk1: 'discord:dm:1', ses_talk3: 'discord:channel:7' }

/** The day's world where its places are bound, one for him alone and one that others read, and a question waits in a task. */
export const logWorld = (world: Answers, now: number, runs = RUNS): Answers => (m, p) => {
  const was = world(m, p) as Record<string, unknown>
  const placed = (s: { session_id: string }) => ({ ...s, place: runs[s.session_id] })
  if (m === 'session.list') return { ...was, sessions: (was.sessions as { session_id: string }[]).map(placed) }
  if (m === 'session.history') return { ...was, session: placed(was.session as { session_id: string }) }
  if (m === 'health') return { ...was, places: { places: [{ place: 'discord:dm:1', name: 'DM @ana', class: 'private' }, { place: 'discord:channel:7', name: '#harbour', class: 'shared' }], owners: [] } }
  if (m !== 'confirm.list') return was
  const options = [{ id: 'choice:1', label: 'The pilot’s yard' }, { id: 'choice:2', label: 'ben' }]
  return { confirms: [{ correlation_id: 'q_log', session_id: 'ses_logasks', execution_id: 'e', tool: 'owner_ask', input: { question: 'The pilot’s yard, or ben?' }, reason: '', by: '', requested_at_ms: now - 4 * MIN, expires_at_ms: 0, options, may_answer: true, plain: { who: 'Look into the buoys', what: 'the pilot’s yard, or ben?', why: '', risk: '' } }] }
}
