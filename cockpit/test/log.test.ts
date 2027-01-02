// The Log (352): a made-up day, and what is drawn of it: each turn once, in a talk or in one task's line.
import test from 'node:test'
import assert from 'node:assert/strict'
import type { LogBoat, LogTurn } from '@protocol'
import { blockOf, daysOf, hoursOf, joined, moreWords, railsOf, readBy, readersOf, shutWhy, talksOf, took, wordsGo, type Line } from '../src/lib/log.ts'
import { NO_PENNANT, pennants } from '../src/lib/pennants.ts'

const MIN = 60_000
const NOON = new Date(2027, 0, 1, 12).getTime()
const at = (h: number, m = 0) => NOON + ((h - 12) * 60 + m) * MIN
let n = 0
const turn = (session: string, h: number, m: number, more: Partial<LogTurn> = {}): LogTurn => ({
  turn: { turn_id: `trn_${++n}`, session_id: session, position: n, at_ms: at(h, m) + MIN, ms: MIN, usd: 0.5, loops: 1, calls: 2 },
  key: 'place:discord:dm:7', name: 'DM @ana', who: more.on || more.woke ? undefined : 'You', said: more.on || more.woke ? undefined : 'a word', answer: 'done', ...more,
})
const boat = (id: string, start: number, end?: number, more: Partial<LogBoat> = {}): LogBoat => ({ session_id: id, name: `Task ${id}`, state: end ? 'reported' : 'working', start_ms: start, end_ms: end, usd: 1, line: end ? 'it fits' : undefined, turns: [end ?? start + MIN], ...more })

const DAY = [
  turn('dm', 7, 0), turn('dm', 7, 5, { on: true }), turn('dm', 7, 9, { on: true, answer: undefined }), turn('dm', 7, 12, { on: true }), turn('dm', 7, 20, { on: true, answer: 'the last word' }),
  turn('dm', 9, 0, { woke: 'A report came back' }), turn('dm', 10, 0, { woke: 'A reminder', said: 'the page' }),
  turn('web', 7, 2, { key: 'place:web', name: 'The web' }), turn('cli', 6, 0, { key: 'place:cli', name: 'The terminal', who: 'claude' }),
  turn('old', 5, 0, { key: 'work:self-before', on: true }), turn('old', 5, 10, { key: 'work:self-before', on: true }),
]
const BOATS = [
  ...[1, 2, 3, 4, 5].map((i) => boat(`b${i}`, at(8, i), at(8, 20 + i))),
  boat('bad', at(8, 6), at(8, 30), { state: 'failed', line: 'Failed: no size' }),
  boat('asks', at(8, 7)),
  boat('long', at(8) - 9 * 24 * 60 * MIN, undefined, { turns: [at(8, 9)] }),
]
const ASKS = [{ id: 'q1', session: 'asks', at: at(10, 30), what: 'matt or gloss?' }]
const READ = { since: at(4), turns: DAY, boats: BOATS, asks: ASKS }

test('a made-up day: every turn of it is in one talk, or in one line', () => {
  const [day, ...none] = daysOf(READ, {}, at(13))
  assert.equal(none.length, 0)
  const talks = day.rows.flatMap((r) => (r.k === 'talk' ? [r.talk] : []))
  assert.deepEqual(talks.map((t) => [t.name, t.woke ?? t.who, t.on, t.answer]), [
    ['The terminal', 'claude', 0, 'done'], ['DM @ana', 'You', 4, 'the last word'], ['The web', 'You', 0, 'done'], ['DM @ana', 'A report came back', 0, 'done'], ['DM @ana', 'A reminder', 0, 'done'],
  ])
  assert.deepEqual([talks[1].calls, talks[1].usd, talks[1].ms], [10, 2.5, 5 * MIN])
  const ids = talks.flatMap((t) => t.turns.map((x) => x.turn.turn_id))
  assert.equal(new Set(ids).size + day.before, DAY.length)
  assert.equal(ids.length + day.before, DAY.length)
  // Seven began and six came back in one stretch: two are named, the failed one beside them, and the rest is counted.
  const blocks = day.rows.flatMap((r) => (r.k === 'work' ? [r.block] : []))
  assert.equal(blocks.length, 2)
  assert.deepEqual(blocks[0].lines.map((l) => [l.session, l.tone]), [['b1', 'ok'], ['bad', 'fault']])
  assert.equal(moreWords(blocks[0].more, { ok: 'done', out: 'started', on: 'went on', off: 'stopped' }), 'and 6 more, 4 done, 1 started, 1 went on')
  const held = [...blocks[0].lines, ...blocks[0].more].map((l) => l.session)
  assert.deepEqual([...held].sort(), BOATS.map((b) => b.session_id).sort(), 'each task in exactly one line')
  assert.deepEqual(blocks[1].lines.map((l) => [l.name, l.text, l.ask]), [['Task asks', 'matt or gloss?', 'q1']])
  assert.deepEqual([day.talks, day.tasks, day.from], [5, 7, at(4)], 'the one that only worked is none of the day’s')
})

test('a day like the busiest: two lines a talk, and at most four a block of work', () => {
  const turns = Array.from({ length: 23 }, (_, i) => turn('dm', 0, 20 + i * 30))
  const boats = Array.from({ length: 40 }, (_, i) => boat(`t${i}`, at(0, 22 + (i % 14) * 50 + Math.floor(i / 14)), at(0, 60 + (i % 14) * 50)))
  const rows = daysOf({ since: at(0), turns, boats, asks: [] }, {}, at(23))[0].rows
  assert.equal(rows.filter((r) => r.k === 'talk').length, 23)
  for (const r of rows) if (r.k === 'work') assert.ok(r.block.lines.length + Number(r.block.more.length > 0) <= 4)
})

test('a failure and a question are named however many they are', () => {
  const bad: Line[] = [1, 2, 3].map((i) => ({ at: i, tone: 'fault', name: `${i}`, session: `s${i}` }))
  const b = blockOf([...bad, { at: 4, tone: 'ok', name: 'fine', session: 'f' }])
  assert.deepEqual([b.lines.length, b.more.map((l) => l.name)], [3, ['fine']])
  assert.equal(moreWords(b.more, { ok: 'done', out: 'started', on: 'went on', off: 'stopped' }), 'and 1 more, done')
})

test('five rails, each free again when its task is back; a row says what runs beside it', () => {
  const six = [1, 2, 3, 4, 5, 6].map((i) => boat(`r${i}`, i, 100 + i))
  const cols = railsOf([...six, boat('late', 101)])
  assert.deepEqual([...cols.values()], [0, 1, 2, 3, 4, 0])
  assert.ok(!cols.has('r6'))
  const rows = daysOf(READ, {}, at(13))[0].rows
  const of = (i: number, id: string) => rows[i].rails.find((r) => r.col === railsOf(BOATS).get(id))
  assert.deepEqual(of(0, 'long'), { col: 0, how: 'on', tone: 'live' }, 'out since before the day')
  assert.deepEqual(rows[3].k === 'work' && of(3, 'b1')?.how, 'dot')
  assert.deepEqual(rows[4].rails.map((r) => r.how), ['on'], 'what is back has no line beside the next talk; the sixth never had one')
})

test('what is shown less: one place, one task, only what was said to him', () => {
  const k = (show: Parameters<typeof daysOf>[1]) => daysOf(READ, show, at(13))[0].rows.map((r) => (r.k === 'talk' ? r.talk.name : `work ${r.block.lines.length}`))
  assert.deepEqual(k({ place: 'place:web' }), ['The web'])
  assert.deepEqual(k({ task: 'bad' }), ['work 1'])
  assert.deepEqual(k({ said: true }), ['The terminal', 'DM @ana', 'The web'])
  assert.deepEqual(k({ only: 'work' }), ['work 2', 'work 1'])
  assert.equal(k({ only: 'upkeep' }).length, 0)
})

test('what is new lies over what was read, and a talk whose beginning was not read says so', () => {
  const runs = turn('dm', 12, 0, { runs: true, answer: undefined })
  const was = { turns: [...DAY, runs], boats: [boat('x', 5)], asks: [], last: 9, older: [3, 30] as [number, number] }
  const done = { ...runs, runs: false, answer: 'there' }
  const now = joined(was, { turns: [done], boats: [boat('x', 5, 50)], asks: [], last: 12 })
  assert.deepEqual([now.turns.length, now.last, now.older?.[0], now.boats.length], [DAY.length + 1, 12, 3, 1])
  assert.deepEqual([now.boats[0].end_ms, now.boats[0].turns.length], [50, 2])
  assert.equal(talksOf(now.turns).at(-1)!.answer, 'there')
  assert.equal(talksOf([turn('z', 1, 0, { on: true })])[0].woke, 'He went on')
})

test('a late answer stands under what was asked for it, not under what was asked since', () => {
  const [tests, sky] = [turn('dm', 7, 0, { said: 'Run the tests.', answer: 'They run.' }), turn('dm', 7, 10, { said: 'And the weather?', answer: 'Dry.' })]
  const came = turn('dm', 7, 20, { on: true, since_ms: at(7, 0) + 30_000, answer: 'All 400 passed.' })
  // What goes on from that one goes on in its talk; a call from before what was read has none to stand under.
  const then = turn('dm', 7, 25, { on: true, answer: 'And it is landed.' })
  const lost = turn('dm', 7, 40, { on: true, since_ms: at(3) })
  assert.deepEqual(talksOf([tests, sky, came, then, lost]).map((t) => [t.said ?? t.woke, t.answer, t.turns.length]), [
    ['Run the tests.', 'And it is landed.', 3], ['And the weather?', 'Dry.', 1], ['He went on', 'done', 1],
  ])
})

test('a restart, a failure after an answer and more messages are told of a talk', () => {
  const said = [turn('dm', 7, 0), turn('dm', 7, 5, { on: true, answer: undefined })]
  said[1].turn.failed = true
  const [cut, woke] = [turn('web', 8, 0, { cut: true, answer: undefined }), turn('dm', 9, 0, { woke: 'A report came back', more: 2 })]
  const talks = talksOf([...said, cut, turn('web', 8, 3, { on: true, answer: 'Here.' }), woke])
  assert.deepEqual(talks.map((t) => [t.failed, t.cut, t.more, t.answer]), [[true, false, 0, 'done'], [false, true, 0, 'Here.'], [false, false, 2, 'done']])
  const shown = daysOf({ since: at(4), turns: [...said, woke], boats: [], asks: [] }, { said: true }, at(13))[0].rows
  assert.equal(shown.length, 2, 'what he wrote while a report was read is among what was said to him')
})

test('a talk over midnight makes no day of what was not read', () => {
  const midnight = at(0)
  const late = turn('dm', -1, 50), on = turn('dm', 0, 20, { on: true })
  const days = daysOf({ since: midnight, turns: [late, on, turn('dm', 9, 0)], boats: [], asks: [] }, {}, at(13))
  assert.deepEqual(days.map((d) => [d.at, d.gone, d.talks]), [[new Date(2026, 11, 31).getTime(), true, 1], [midnight, false, 1]])
  assert.equal(days.find((d) => d.at === midnight)!.talks, 1, 'the button asks for the day the read begins with')
})

test('a place has one colour, by the daemon’s list of places alone, and words for a time', () => {
  const of = pennants(['web', 'discord:channel:7', 'discord:dm:1', 'cli'])
  assert.deepEqual(['discord:dm:1', 'cli', 'discord:channel:7', 'web'].map(of), ['#22d3ee', '#a78bfa', '#34d399', '#f0abfc'])
  assert.equal(of('mcp'), NO_PENNANT)
  assert.deepEqual([12_000, 26 * MIN, 120 * MIN, 104 * MIN].map(took), ['12 s', '26 min', '2 h', '1 h 44 min'])
})

test('where nothing can be written, the talk says why', () => {
  const of = (more: Partial<LogTurn>) => talksOf([turn('x', 7, 0, more)])[0]
  const session = (others?: boolean) => ({ started: { by: 'agent', others } }) as never
  const dm = of({})
  assert.equal(shutWhy(dm, session(), true, false), undefined)
  for (const [t, s, bound, past, words] of [
    [dm, undefined, true, true, /the past/], [dm, undefined, false, false, /bound no more/], [dm, session(true), true, false, /A program/],
    [of({ key: 'place:cli', who: 'claude' }), undefined, false, false, /A program/], [of({ key: 'place:mcp' }), undefined, false, false, /A program/], [of({ key: 'place:before' }), undefined, false, false, /Nobody wrote/],
  ] as const) assert.match(shutWhy(t, s, bound, past) ?? 'open', words)
  assert.equal(shutWhy(of({ key: 'place:cli' }), undefined, false, false), undefined, 'his own talk at the terminal')
  assert.match(wordsGo(dm, [dm, dm])!, /^2 talks came after this one. Your words go below them/)
  assert.match(wordsGo(dm, [{ ...dm, session: 'y' }])!, /^A newer conversation/)
})

test('the hours hold each talk and each coming and going of the day once', () => {
  const hours = hoursOf(daysOf(READ, {}, at(13, 5)), at(13, 5))
  assert.equal(hours.length, 24)
  assert.deepEqual([hours[23].at, hours[17].talks], [at(13), ['place:discord:dm:7', 'place:web']])
  assert.deepEqual([hours.reduce((n, h) => n + h.talks.length, 0), hours[18].work, hours[20].work], [5, 8, 1])
})

test('who reads what he writes is promised only where it is known', () => {
  const at = (place: string, more: object = {}) => readBy({ place, name: 'x', class: 'private', ...more } as never)
  for (const p of [at('discord:dm:1'), at('discord:channel:7', { others: [] }), readBy(undefined)]) assert.deepEqual(p, { others: false, words: 'only you two read it' })
  for (const [more, words] of [
    [{}, /^your words are posted there: .*not read yet/], [{ unchecked: 'the intent is off' }, /could not be read/], [{ trusted_guild: true }, /trust its whole server/], [{ others: ['cy'] }, /^cy can see/], [{ class: 'shared' }, /^others there see/],
  ] as const) { const r = at('discord:channel:7', more); assert.ok(r.others); assert.match(r.words, words) }
})

test('a conversation is read by those of the place that runs on it now, and by nobody else where none does', () => {
  const places = [{ place: 'discord:channel:7', name: '#harbour', class: 'shared' }] as never
  const of = (place?: string) => readersOf({ session_id: 's', place } as never, places).others
  assert.deepEqual([of('discord:channel:7'), of('discord:channel:8'), of(), readersOf(undefined, places).others], [true, false, false, false])
})

test('a question that ended stays where it was asked, with how and when', () => {
  const ask = (id: string, h: number, how?: string) => ({ id, session_id: 'x', name: 'Mend', what: 'matt?', at_ms: at(h), how, end_ms: how ? at(h, 5) : undefined })
  const was = { turns: [], boats: [], asks: [ask('q1', 5), ask('q2', 6)], last: 9 }
  const now = joined(was, { turns: [], boats: [], asks: [ask('q1', 5, 'It expired')], last: 12 })
  assert.deepEqual(now.asks.map((a) => [a.id, a.how]), [['q1', 'It expired'], ['q2', undefined]], 'the newer read says how, and none is lost')
})
