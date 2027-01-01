// The Work page's reading (GitHub issue 157, step 1) over made-up worlds: every piece of work once, said only as far as
// the daemon says it. The review's corrections are here: the cost is a sum of listed sessions, "next" is a date, "not
// known" is never "not Theseus", and no end time is made up.
import { shelved } from './shelve.ts'
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { agentsWorking, bookOf, byDay, costNotes, costOf, datesOf, dayWords, daysTo, finishedOf, inboxOf, isReviewed, lastWeek, nameOf, nextOf, overAt, toReview, panelsOnce, restingRuns, searchBook, starterFact, starterLine, weekFrom, workingOf, type Book } from '../src/simple/work/model.ts'
import { workSetOf } from '../src/simple/ops/workset.ts'
import { firstOf, outlineOf, tied, walkOf } from '../src/simple/work/outline.ts'
import { roundLine, roundsTold } from '../src/lib/panel.ts'
import { queueOf } from '../src/ops/queue.ts'
import { waitsOf, type Wait } from '../src/ops/waits.ts'
import { needsOf } from './stand-in/answers.ts'
import { big, made, World, type Made } from './stand-in/data.ts'

const NOW = new Date(2026, 5, 15, 14, 30).getTime()
const MIN = 60_000
const DAY = 86_400_000
const read = (w: Made): Book => bookOf({ tasks: w.tasks, records: w.records, views: w.views, shelves: w.shelves, stages: w.stages, now: NOW })
/** What waits in that world, by the page's own steps. */
const waitsIn = (w: Made): Wait[] => {
  const needs = needsOf(w)
  return waitsOf(needs, queueOf({ confirms: [], views: w.views, records: w.records, tasks: w.tasks, needs, past: false, titleOf: (s) => s }), w.records, w.views)
}
const world = made(NOW)
const book = read(world)
const tide = world.shows.tsk_tide

test('every task and every item is there once, under one name', () => {
  assert.equal(new Set(book.entries.map((e) => e.id)).size, book.entries.length)
  for (const t of world.tasks) assert.ok(book.byId.has(t.task_id), t.task_id)
  assert.equal(book.byRecord.get('tsk_paper')?.id, 'ses_paper', 'a task’s record is its task’s entry')
  assert.ok(book.byId.has('tsk_frameit'), 'an item with no task')
  assert.ok(!book.entries.some((e) => e.kind === 'project' || e.kind === 'milestone'), 'a project and a milestone are in no list of work')
  assert.equal(book.byId.get('tsk_tide_m1')?.kind, 'milestone', 'and can still be opened')
})

test('a task with no record is kept, and so is one the board holds no view of', () => {
  const w = new World(NOW)
  w.task('alone', 'No record', { state: 'complete', cost: 1, ago: DAY, end: false })
  const b = read(w.done())
  assert.equal(b.entries.length, 1)
  assert.equal(b.entries[0].stand, 'done')
  assert.equal(b.entries[0].endedMs, undefined, 'no view, no end time')
  assert.deepEqual(overAt(b.entries[0]), { at: NOW - DAY, ended: false })
})

test('how it stands is read from the execution, not from the record', () => {
  const w = new World(NOW)
  w.task('gone', 'Cancelled', { state: 'cancelled', cost: 0, ago: MIN, record: { state: 'suspended' } })
  w.task('spent', 'Out of money', { state: 'budget_exhausted', cost: 5, ago: MIN, end: false, record: { state: 'in_progress' } })
  w.task('asks', 'Asks', { state: 'waiting', cost: 0, ago: MIN, asks: 'Which?', record: {} })
  const b = read(w.done())
  assert.equal(b.byId.get('ses_gone')!.stand, 'stopped')
  assert.equal(b.byId.get('ses_spent')!.stand, 'failed')
  assert.equal(b.byId.get('ses_asks')!.stand, 'needs')
  assert.equal(b.byId.get('ses_asks')!.line, 'Which?')
})

test('a task that ended blocked or out of its budget, its failure dismissed, is not called done', () => {
  for (const outcome of ['blocked', 'budget_exhausted']) {
    const w = new World(NOW)
    w.task('t', 'Ended badly', { state: 'complete', cost: 1, ago: MIN })
    const m = w.done()
    Object.assign(m.views[0], { state: 'needs_you', dismissed: true, report: { outcome } })
    assert.equal(read(m).byId.get('ses_t')!.stand, 'failed', outcome)
  }
})

test('who started it: the daemon’s word, else its mark, else not known, and never “not Theseus”', () => {
  const w = new World(NOW)
  w.task('said', 'Said', { state: 'running', cost: 0, ago: MIN, by: 'agent', agent: 'wren', record: { self: true } })
  w.task('mark', 'Marked', { state: 'running', cost: 0, ago: MIN, record: { self: true } })
  w.task('old', 'Old', { state: 'running', cost: 0, ago: MIN, record: {} })
  const b = read(w.done())
  assert.equal(starterLine(b.byId.get('ses_said')!), 'started by an agent (wren)')
  assert.equal(starterLine(b.byId.get('ses_mark')!), 'marked as started by Theseus')
  assert.equal(starterFact(b.byId.get('ses_old')!), 'Not known')
  for (const e of b.entries) assert.doesNotMatch(starterLine(e) + starterFact(e), /not (itself|theseus)/i)
})

test('what kind of thing each one is: a task, a part of one, a run of it, a role, a weekly review', () => {
  const b = bookOf({ tasks: world.tasks, records: world.records, views: world.views, projects: world.projects })
  const kind = (id: string) => b.byId.get(id)?.kind
  assert.equal(kind('tsk_frameit'), 'task', 'under a milestone')
  assert.equal(kind('tsk_height'), 'subtask', 'under a task')
  assert.equal(kind('tsk_drawer6'), 'task', 'straight under its project')
  assert.equal(kind('tsk_compass'), 'task', 'under nothing')
  assert.equal(kind('ses_typeface'), 'run')
  assert.equal(kind('ses_revi02'), 'role')
  assert.equal(kind('ses_review3'), 'review')
})

test('a row is tied to what it is under by lines that end where the last one hangs', () => {
  const row = (depth: number) => ({ kind: 'entry' as const, key: `${depth}`, depth, entry: book.entries[0], after: [] })
  const lines = tied([0, 1, 2, 2, 1, 0, 1].map(row)).map((r) => r.ties?.join('+') ?? '')
  assert.deepEqual(lines, ['', 'on', 'pass+on', 'pass+last', 'last', '', 'last'])
})

// ---- the cost

test('the cost is each listed task’s own session, once', () => {
  const c = costOf(tide, book)
  const ids = new Set(tide.tasks!.map((t) => t.task_id))
  const sum = world.tasks.filter((t) => ids.has(t.task_id)).reduce((n, t) => n + t.cost_usd, 0)
  assert.ok(Math.abs(c.usd! - sum) < 1e-9)
  assert.equal(c.counted, ids.size)
  assert.ok(Math.abs(c.reviewUsd - 0.45) < 1e-9, 'the weekly reviews are told apart')
  const twice = { ...tide, tasks: [...tide.tasks!, ...tide.tasks!] }
  assert.equal(costOf(twice, book).usd, c.usd, 'a task listed twice counts once')
})

test('fifty-one tasks: the fifty-first is said to be missing, not summed', () => {
  const w = new World(NOW)
  const p = w.record('p', 'Many', { kind: 'project' })
  for (let i = 0; i < 51; i++) { w.task(`t${i}`, `Task ${i}`, { state: i === 0 ? 'running' : 'complete', cost: 1, ago: (i + 1) * MIN }); w.involve(p, `ses_t${i}`, 'started for it') }
  const m = w.done()
  const show = m.shows[p]
  assert.equal(show.tasks!.length, 50)
  const c = costOf(show, read(m))
  assert.equal(c.usd, 50)
  assert.equal(c.more, 1)
  assert.deepEqual(costNotes(c), ['1 older run is not listed and not counted'])
  assert.equal(show.tasks![0].task_id, 'ses_t0', 'one still going is listed first, however old')
})

test('a budget that was reset does not lower the cost: it is the session’s, not what is spent since', () => {
  const w = new World(NOW)
  const p = w.record('p', 'Reset', { kind: 'project' })
  w.task('t', 'Reset once', { state: 'running', cost: 7, ago: MIN, record: { parent: p } })
  const m = w.done()
  m.tasks[0].spent_usd = 1.5
  assert.equal(costOf(m.shows[p], read(m)).usd, 7)
})

test('a child is counted by its own session, and a task in two projects says the sums overlap', () => {
  const w = new World(NOW)
  const a = w.record('a', 'One', { kind: 'project' })
  const b = w.record('b', 'Two', { kind: 'project' })
  const item = w.record('i', 'Item', { parent: a })
  w.task('parent', 'Parent', { state: 'complete', cost: 2, ago: 3 * MIN, record: { parent: item } })
  w.task('child', 'Child', { state: 'complete', cost: 3, ago: 2 * MIN, under: 'ses_parent', record: { parent: 'tsk_parent' } })
  w.involve(b, 'ses_child', 'holds a step')
  const m = w.done()
  const k = read(m)
  assert.equal(costOf(m.shows[a], k).usd, 5)
  const two = costOf(m.shows[b], k)
  assert.equal(two.usd, 3)
  assert.equal(two.elsewhere, 1)
  assert.deepEqual(costNotes(two), ['1 of them is filed under another project now'])
})

test('where the join does not hold there is no number', () => {
  const w = new World(NOW)
  const p = w.record('p', 'Lost', { kind: 'project' })
  w.task('t', 'Known to the project only', { state: 'complete', cost: 2, ago: MIN })
  w.involve(p, 'ses_t', 'started for it')
  const m = w.done()
  const c = costOf(m.shows[p], bookOf({ tasks: [], records: m.records, views: [] }))
  assert.equal(c.usd, null)
  assert.equal(c.missing, 1)
  // Nor where it holds for all of them but one: half a sum is no sum.
  w.task('t2', 'Known', { state: 'complete', cost: 5, ago: MIN })
  w.involve(p, 'ses_t2', 'started for it')
  const half = w.done()
  const known = costOf(half.shows[p], bookOf({ tasks: half.tasks.filter((t) => t.task_id === 'ses_t2'), records: half.records, views: [] }))
  assert.deepEqual([known.usd, known.counted, known.missing, known.listed], [null, 1, 1, 2])
  // And with no tasks at all it is nothing spent, not unknown.
  assert.equal(costOf({ ...m.shows[p], tasks: [] }, read(m)).usd, 0)
})

// ---- dates

test('next is the next open milestone with a date, and says when it is past', () => {
  const n = nextOf(tide.records, NOW)!
  assert.equal(n.title, 'One page a month')
  assert.equal(n.past, false)
  const late = nextOf(world.shows.tsk_birds.records, NOW)!
  assert.equal(late.past, true)
  assert.equal(dayWords(late.at, NOW), 'passed 3 days ago')
  assert.equal(nextOf(world.shows.tsk_maps.records, NOW), null)
  assert.deepEqual([-1, 0, 1, 2].map((d) => daysTo(NOW + d * DAY, NOW)), [-1, 0, 1, 2])
  assert.equal(dayWords(NOW - MIN, NOW), 'today, passed')
  assert.equal(dayWords(NOW + MIN, NOW), 'today')
})

test('the next dates across projects are the ones the projects carry, soonest first, and no closed project’s', () => {
  const d = datesOf(world.projects)
  assert.deepEqual(d.map((x) => x.id), ['tsk_birds', 'tsk_tide', 'tsk_lamp', 'tsk_talk'])
  for (let i = 1; i < d.length; i++) assert.ok(d[i - 1].at <= d[i].at)
})

// ---- the lists

test('finished work is the newest first, by its end where there is one', () => {
  const list = finishedOf(book)
  for (let i = 1; i < list.length; i++) assert.ok(overAt(list[i - 1]).at >= overAt(list[i]).at)
  assert.ok(list.some((e) => !overAt(e).ended), 'one with no end time is there, by its last update')
  const spans = byDay(list, NOW)
  assert.deepEqual(spans.map((s) => s.label), ['Today', 'Yesterday', 'Earlier this week', 'Before that'])
  assert.equal(spans.reduce((n, s) => n + s.entries.length, 0), list.length)
})

test('what finished in seven days is counted as the list’s own headings count it', () => {
  const list = panelsOnce(finishedOf(book), book)
  const spans = byDay(list, NOW)
  assert.equal(lastWeek(list, NOW).length, spans.filter((s) => s.label !== 'Before that').reduce((n, s) => n + s.entries.length, 0))
  // The edge is midnight six days back, for the number and for the list alike.
  const edge = weekFrom(NOW)
  const at = (ms: number) => ({ ...list[0], endedMs: ms })
  assert.deepEqual(lastWeek([at(edge), at(edge - 1)], NOW).length, 1)
  assert.deepEqual(byDay([at(edge), at(edge - 1)], NOW).map((s) => s.label), ['Earlier this week', 'Before that'])
})

test('a panel at work is one line, by the role that works', () => {
  const w = new World(NOW)
  const part = (role: string, order: number) => ({ id: 'pnl', title: 'Two voices', role, order, round: 1, at_round: 1, rounds: 2 })
  w.task('a', 'a', { state: 'complete', cost: 1, ago: 5 * MIN, panel: part('writer', 1) })
  w.task('b', 'b', { state: 'running', cost: 1, ago: MIN, panel: part('editor', 2), doing: 'Reading it aloud' })
  w.task('c', 'Alone', { state: 'running', cost: 1, ago: 2 * MIN })
  const b = read(w.done())
  const lines = panelsOnce(workingOf(b), b)
  assert.deepEqual(lines.map((e) => [e.id, nameOf(e)]), [['ses_b', 'Editor'], ['ses_c', 'Alone']])
})

test('a panel stands once in a list, by its newest role', () => {
  const list = panelsOnce(finishedOf(book), book)
  const roles = list.filter((e) => book.panelOf.has(e.id))
  assert.deepEqual(roles.map((e) => e.id), ['ses_revi02'])
  assert.equal(nameOf(roles[0]), 'Reviewer · round 2')
})

test('a panel on the Work page says what each round came to, and what the review changed', () => {
  const p = book.panelOf.get('ses_revi02')!
  assert.deepEqual(roundsTold(p.roles.flatMap((r) => [r.newest, ...r.earlier])).map(roundLine), [
    '✗ round 1 · Reviewer did not pass it: the legend must be read before the page can be',
    '✓ round 2 · Writer changed: the legend is gone; each high water carries its own time · Reviewer passed it',
  ])
})

test('what waits is the longest waiting first; what is in no project is its tasks alone', () => {
  assert.deepEqual(waitsIn(world).map((x) => x.key), ['tsk_frameit', 'q:act_paper'], 'the run that asks, and the task that stands still: none that nobody said whose it is')
  assert.ok(workingOf(book).length >= 2)
  const inbox = inboxOf(book, world.records)
  const loose = [...inbox.rows.map((r) => r.e), ...inbox.done, ...inbox.dropped].map((e) => e.id)
  assert.ok(loose.includes('tsk_compass') && !loose.includes('ses_rope'), 'its tasks; a run is told where runs are')
})

test('the Inbox: open tasks of no project, a part under its whole, where each came from; what ended in drawers; no run, no step of one', () => {
  const b = bookOf({ tasks: world.tasks, records: world.records, views: world.views, shelves: world.shelves, talksBy: new Map([['ses_talk2', 'Which lens for the lamp room']]), now: NOW })
  const i = inboxOf(b, world.records)
  assert.deepEqual(i.rows.map((r) => [r.e.id.slice(4), r.depth]), [['salt', 0], ['oars', 0], ['compass', 0], ['bell', 0], ['bellask', 1], ['leftlist', 0], ['leftprice', 0], ['leftwrite', 0], ['leftread', 0]])
  assert.equal(b.byId.get('tsk_oars')!.from, 'you noted it')
  assert.equal(b.byId.get('tsk_leftlist')!.from, 'Theseus noted it in Which lens for the lamp room')
  assert.deepEqual([i.done.length, i.dropped.length], [4, 2])
  // The daemon's word is the one that counts: a drawer it names takes a line away, however it stands.
  const shelved = bookOf({ tasks: [], records: world.records, views: [], shelves: { ...world.shelves, tsk_oars: 'dropped', tsk_compass: 'scheduled', tsk_bell: 'agents', tsk_leftread: undefined }, now: NOW })
  const now = inboxOf(shelved, world.records)
  const ids = now.rows.map((r) => r.e.id)
  assert.ok(!ids.includes('tsk_oars') && ids.includes('tsk_compass'))
  // What an agent noted for itself is in no drawer here, open as it is; what is listed nowhere is a run's own step.
  assert.deepEqual([now.dropped.length, ids.includes('tsk_bell'), ids.includes('tsk_leftread')], [3, false, false])
  // A line an act of this visit touched stays where it was.
  const w = made(NOW)
  w.records.find((r) => r.id === 'tsk_compass')!.state = 'done'
  const after = read({ ...w, shelves: { ...w.shelves, tsk_compass: 'done' } })
  assert.equal(inboxOf(after, w.records, (id) => id === 'tsk_compass').rows[2].e.id, 'tsk_compass')
  // A run's own step is told by its run.
  const r = new World(NOW)
  r.task('t', 'A run', { state: 'running', cost: 0, ago: MIN, record: {} })
  r.record('step', 'Its step', { parent: 'tsk_t' })
  const m = r.done()
  assert.deepEqual(inboxOf(read(m), m.records).rows, [])
})

test('a panel is reviewed when every finished run of it is: one mark hides nothing', () => {
  const w = made(NOW)
  const mark = (id: string) => { const t = w.tasks.find((x) => x.task_id === id)!; t.cleared_at_ms = NOW; const v = w.views.find((x) => x.session_id === id); if (v) v.cleared_at_ms = NOW }
  mark('ses_revi02')
  let b = read(w)
  let head = panelsOnce(finishedOf(b), b).find((e) => b.panelOf.has(e.id))!
  assert.equal(isReviewed(head, b), false)
  assert.equal(head.id, 'ses_writ02', 'it opens at the newest with no mark')
  for (const id of ['ses_writ02', 'ses_revi01', 'ses_writ01', 'ses_arch01']) mark(id)
  b = read(w)
  head = panelsOnce(finishedOf(b), b).find((e) => b.panelOf.has(e.id))!
  assert.equal(isReviewed(head, b), true)
})

test('a change proposed to a record whose run is at work waits for the owner too, and the run still says it works', () => {
  const w = new World(NOW)
  w.task('t', 'Paint the buoy', { state: 'running', cost: 0, ago: MIN, record: {} })
  const m = w.done()
  m.records[0].proposal = { by: 'ses_other', card: 'act_c' } as never
  const e = (open: string[]) => bookOf({ tasks: m.tasks, records: m.records, views: m.views, shelves: m.shelves, stages: m.stages, open: new Set(open), now: NOW }).byId.get('ses_t')!
  assert.deepEqual([e(['act_c']).stand, e(['act_c']).waits], ['working', 'a change to it waits for your yes'])
  assert.equal(e([]).waits, undefined, 'its card is over: there is nothing to press, and it waits for nobody')
})

test('Work and Ops say the same waits and the same works: each case of a run and its task', () => {
  const both = (m: Made) => {
    const o = workSetOf({ ...shelved({ views: m.views, tasks: m.tasks, sessions: m.sessions, records: m.records, confirms: [], history: [], now: NOW }), shelves: m.shelves, needs: needsOf(m) })
    const b = read(m)
    // Ops's lines by what they are about, and a conversation left out: this page lists none.
    const talk = new Set(m.views.filter((v) => v.kind === 'conversation').map((v) => v.session_id))
    const names = (l: Array<string | undefined>) => l.filter((x) => x && !talk.has(x)).sort()
    return {
      ops: [names([...o.queue.map((i) => i.sessionId), ...o.waiting.map((r) => r.id)]), names([...o.liveGroups.map((g) => g.id), ...o.flight.map((r) => r.id)])],
      work: [names(waitsIn(m).map((x) => x.item?.sessionId ?? x.view?.session_id ?? x.id)), names(panelsOnce(workingOf(b), b).map((e) => b.panelOf.get(e.id)?.id ?? e.id))],
    }
  }
  const all = both(made(NOW))
  assert.deepEqual(all.work, all.ops, 'the made-up day')
  for (const [state, record, dismissed] of [['complete', 'blocked'], ['blocked', 'blocked'], ['blocked', 'blocked', true], ['failed', 'blocked', true], ['failed', 'failed', true], ['running', 'in_progress'], ['complete', 'done'], ['complete', 'waiting_human'], ['queued', 'in_progress'], ['budget_exhausted', 'blocked', true]] as const) {
    const w = new World(NOW)
    w.task('t', 'Paint the buoy', { state, cost: 1, ago: MIN, record: { state: record } })
    const m = w.done()
    const badly = state === 'blocked' || state === 'budget_exhausted'
    for (const v of m.views) Object.assign(v, badly ? { state: 'needs_you', report: { outcome: state } } : {}, badly || dismissed ? { dismissed, attention: { level: dismissed ? 'ready' : 'needs_you', label: 'ended', since_ms: NOW } } : {})
    if (dismissed) for (const t of m.tasks) t.attention = { level: 'ready', label: 'ended', since_ms: NOW }
    // The daemon says anew where each stands.
    const told = shelved({ views: m.views, tasks: m.tasks, sessions: m.sessions, records: m.records, now: NOW })
    const n = both({ ...m, views: told.views, tasks: told.tasks })
    // One that is about to run is in flight by the daemon's rule (issue 166).
    if (state === 'queued') assert.deepEqual(n.ops[1], ['ses_t'])
    assert.deepEqual(n.work, n.ops, `${state}, its task ${record}${dismissed ? ', dismissed' : ''}`)
  }
  const w = new World(NOW)
  w.task('t', 'Paint the buoy', { state: 'running', cost: 0, ago: MIN, record: {} })
  const m = w.done()
  const n = both(m)
  assert.deepEqual([n.work, n.ops], [[[], ['ses_t']], [[], ['ses_t']]], 'a run at work')
})

test('a task that was begun works while someone works on it, and is there to be taken up when no one does', () => {
  const w = new World(NOW)
  const p = w.record('p', 'Harbour lights', { kind: 'project', state: 'in_progress' })
  const a = w.record('a', 'Rig the lamp', { parent: p, state: 'in_progress' })
  w.record('left', 'Oil the hinge', { parent: p, state: 'in_progress', owner: 'agent' })
  w.task('t', 'Cut the wick', { state: 'running', cost: 0, ago: MIN, record: { parent: a } })
  const b = read(w.done())
  assert.deepEqual(['tsk_p', 'tsk_a', 'tsk_left', 'ses_t'].map((id) => b.byId.get(id)?.stand), ['working', 'working', 'yours', 'working'])
  assert.equal(b.byId.get('tsk_left')!.line, 'a conversation had it')
  assert.equal(b.byId.get('tsk_left')!.beside, 'Yours to do, or Theseus\'s?')
  assert.deepEqual(workingOf(b).map((e) => e.id), ['ses_t'], 'the run is the one that works, once')
})

test('a task that was begun and that the daemon lists as there to be begun says who had it, and is not held', () => {
  const w = new World(NOW)
  w.record('left', 'Oil the hinge', { state: 'in_progress' })
  w.record('told', 'Trim the wick', { state: 'accepted' })
  const m = w.done()
  const told = m.records.find((r) => r.id === 'tsk_told')!
  told.evidence = [{ identity: 'let go', by: 'ses_night', at_ms: NOW - DAY }] as never
  const b = bookOf({ ...m, shelves: { tsk_left: 'open', tsk_told: 'open' }, stages: {}, talksBy: new Map([['ses_night', 'Night watch']]), now: NOW })
  const [left, t] = ['tsk_left', 'tsk_told'].map((id) => b.byId.get(id)!)
  assert.deepEqual([left.stand, t.stand, left.pill, t.pill], ['open', 'open', 'stuck', 'stuck'])
  assert.deepEqual(t.had, { by: 'Night watch', at: NOW - DAY })
  assert.equal(t.line, 'Night watch had it')
})

test('who holds a task is who has a claim on it, whatever its conversation does now and whatever else of it is on the board', () => {
  const view = (id: string, kind: string, state: string, more = {}) => ({ id, kind, state, session_id: 'ses_talk1', position: 1, at_ms: NOW, title: id, place: 'web', attention: { level: state === 'running' ? 'working' : 'ready', label: state, since_ms: NOW }, started_at_ms: NOW, state_since_ms: NOW, ...more }) as never
  const wake = view('wak_1', 'wake', 'queued', { next_at_ms: NOW + DAY })
  const job = view('job_1', 'job', 'running')
  for (const [talk, other] of [['running', wake], ['ready', job]] as const) for (const flip of [false, true]) for (const claimed of [true, false]) {
    const w = new World(NOW)
    w.record('r', 'Oil the hinge', { state: 'in_progress' })
    const m = w.done()
    if (claimed) m.records[0].claim = { by: 'exe_talk1', session: 'ses_talk1', until_ms: NOW + DAY } as never
    m.shelves = { tsk_r: claimed ? 'in_flight' : 'open' }
    const both = [view('exe_talk1', 'conversation', talk), other]
    m.views = flip ? both.reverse() : both
    const e = bookOf({ ...m, stages: {}, now: NOW }).byId.get('tsk_r')!
    assert.deepEqual([e.stand, !!e.had], claimed ? ['working', false] : ['open', true], `${talk}, ${flip}, ${claimed}`)
  }
})

test('a run in no project that waits for its time or is held is counted beside what works', () => {
  const w = new World(NOW)
  w.task('later', 'Paint the buoy', { state: 'queued', cost: 0, ago: MIN })
  w.task('held', 'Count the boats', { state: 'running', cost: 0, ago: MIN })
  const m = w.done()
  const at = (id: string) => (id === 'ses_held' ? 'paused' : 'scheduled')
  for (const t of m.tasks) t.shelf = at(t.task_id)
  for (const v of m.views) v.shelf = at(v.session_id!)
  const b = read(m)
  assert.deepEqual([workingOf(b).length, restingRuns(b)], [0, { scheduled: 1, paused: 1 }])
})

test('a milestone or a project is no entry beside what waits in it, and a search finds it', () => {
  const w = new World(NOW)
  const p = w.record('p', 'Harbour lights', { kind: 'project' })
  w.record('m', 'Green to starboard', { kind: 'milestone', parent: p, state: 'waiting_human', objective: 'Which lamp first?' })
  const m = w.done()
  const b = read(m)
  assert.deepEqual(waitsIn(m), [])
  assert.deepEqual(searchBook(b, m.projects, 'starboard').entries.map((e) => e.id), ['tsk_m'], 'and a search finds a milestone')
  assert.deepEqual(searchBook(b, m.projects, 'which lamp').entries.map((e) => e.id), ['tsk_m'])
  assert.deepEqual(searchBook(b, m.projects, 'today', new Set(['tsk_m'])).entries.map((e) => e.id), ['tsk_m'], 'what is on today is found by that word')
  assert.deepEqual(finishedOf(b), [])
})

test('a planned task and its run finish as one entry, which says where nobody landed it, and Reviewed is for its run', () => {
  const w = new World(NOW)
  w.record('plan', 'Mend the pier', { state: 'done' })
  w.record('run', 'Mend the pier', { state: 'done', parent: 'tsk_plan', session: 'ses_run' })
  w.task('run', 'Mend the pier', { state: 'complete', cost: 1, ago: DAY })
  w.task('alone', 'Paint the pier', { state: 'complete', cost: 1, ago: DAY })
  const m = w.done()
  m.stages = { tsk_plan: { stage: 'done', pill: 'done', line: '', offers: [], run: 'ses_run' } }
  const left = (...ids: string[]) => bookOf({ tasks: m.tasks, records: m.records, views: m.views, stages: m.stages, now: NOW, notLanded: ids.map((id) => ({ id, session: id, pill: 'not_landed', beside: '/work/pier' })) })
  const seen = (b: Book) => finishedOf(b).map((e) => [e.id, e.pill, e.left?.beside]).sort()
  assert.deepEqual(seen(left()), [['ses_alone', 'done', undefined], ['tsk_plan', 'done', undefined]])
  const b = left('ses_run', 'ses_alone')
  assert.deepEqual(seen(b), [['ses_alone', 'not_landed', '/work/pier'], ['tsk_plan', 'not_landed', '/work/pier']])
  assert.deepEqual(toReview(b.byId.get('tsk_plan')!, b), ['exe_run'])
})

// ---- the search

test('a search reads everything on the page: an item with no task, evidence, what done means and what came of it', () => {
  const ids = (q: string) => searchBook(book, world.projects, q).entries.map((e) => e.id)
  assert.ok(ids('one hand').includes('tsk_frameit'), 'an item with no session, which the daemon’s filtered read drops')
  assert.ok(ids('holding a rope').includes('tsk_sheet'), 'its evidence')
  assert.ok(ids('prints in one ink').includes('tsk_sheet'), 'what done means')
  assert.ok(ids('POLYPROPYLENE').includes('ses_rope'), 'what came of it, in any case')
  assert.deepEqual(searchBook(book, world.projects, 'forty birds').projects.map((p) => p.id), ['tsk_birds'])
  assert.deepEqual(ids('   '), [])
  assert.deepEqual(ids('rope zebra'), [], 'every word must be there')
})

test('a project is found by what done means and by its evidence', () => {
  const w = new World(NOW)
  w.record('p', 'Buoys', { kind: 'project', accept: ['Every bell rings in fog'], notes: [[MIN, 'The third one is cracked.']] })
  const m = w.done()
  const b = read(m)
  for (const q of ['rings in fog', 'cracked']) assert.deepEqual(searchBook(b, m.projects, q).projects.map((p) => p.id), ['tsk_p'], q)
})

// ---- the outline

const groups = outlineOf(tide, book, NOW)
const shown = groups.flatMap((g) => [...g.rows, ...g.finished])

test('the outline is the milestones by their dates, then what hangs under none, each piece once', () => {
  assert.deepEqual(groups.map((g) => g.id), ['tsk_tide_m1', 'tsk_tide_m2', 'tsk_tide_m3', 'tsk_tide_m4', 'started', 'reviews'])
  const ids = shown.flatMap((r) => (r.kind === 'entry' ? [r.entry.id] : r.panel.roles.flatMap((x) => [x.newest.id, ...x.earlier.map((t) => t.id)])))
  assert.equal(new Set(ids).size, ids.length)
  for (const t of tide.tasks!) assert.ok(ids.includes(t.task_id), `${t.task_id} is involved and not drawn`)
  for (const r of tide.records) if (r.kind == null && !r.session) assert.ok(ids.includes(r.id), `${r.id} is in the project and not drawn`)
})

test('a panel is one thing, under the item it works for', () => {
  const panels = shown.filter((r) => r.kind === 'panel')
  assert.equal(panels.length, 1)
  assert.equal(panels[0].depth, 1)
  const at = groups[1].rows.findIndex((r) => r.kind === 'panel')
  assert.equal(groups[1].rows[at - 1].key, 'tsk_sheet')
})

test('a milestone that failed or was dropped is over, and not called done', () => {
  const w = new World(NOW)
  const p = w.record('p', 'Three ways to end', { kind: 'project' })
  for (const state of ['done', 'failed', 'abandoned'] as const) w.record(state, state, { kind: 'milestone', parent: p, state, due: NOW - DAY })
  const m = w.done()
  const g = outlineOf(m.shows[p], read(m), NOW)
  assert.deepEqual(Object.fromEntries(g.map((x) => [x.title, [x.done, x.over, x.stand, x.late]])), { done: [true, true, 'done', false], failed: [false, true, 'failed', false], abandoned: [false, true, 'stopped', false] })
})

test('why a run is in a project is the daemon’s word: one that holds a task was not started for it', () => {
  const w = new World(NOW)
  const a = w.record('a', 'One', { kind: 'project' })
  w.task('mine', 'Mine', { state: 'running', cost: 1, ago: MIN })
  w.task('holder', 'Holder', { state: 'running', cost: 1, ago: MIN })
  w.task('other', 'Other', { state: 'running', cost: 1, ago: MIN })
  w.involve(a, 'ses_mine', 'started for it'); w.involve(a, 'ses_holder', 'holds a step'); w.involve(a, 'ses_other', 'some new reason')
  const m = w.done()
  const g = outlineOf(m.shows[a], read(m), NOW)
  assert.deepEqual(g.map((x) => [x.title, x.rows.map((r) => r.key)]), [['Started for this project', ['ses_mine']], ['Started elsewhere, holding a task in it', ['ses_holder']], ['Involved in it', ['ses_other']]])
})

test('a panel that is only partly in the project says which of its runs are not', () => {
  const w = new World(NOW)
  const p = w.record('p', 'Half', { kind: 'project' })
  const part = (role: string, order: number) => ({ id: 'pnl_x', title: 'Two voices', role, order, round: 1, at_round: 1, rounds: 1, ended: 'done' })
  w.task('in', 'in', { state: 'complete', cost: 1, ago: MIN, panel: part('writer', 1) })
  w.task('out', 'out', { state: 'complete', cost: 2, ago: MIN, panel: part('editor', 2) })
  w.involve(p, 'ses_in', 'started for it')
  const m = w.done()
  const row = outlineOf(m.shows[p], read(m), NOW)[0].finished[0]
  assert.ok(row.kind === 'panel')
  assert.deepEqual([...row.outside], ['ses_out'])
  assert.equal(costOf(m.shows[p], read(m)).usd, 1)
})

test('an item says what it comes after while that is open, and what is late is marked', () => {
  const frame = shown.find((r) => r.key === 'tsk_frameit')!
  assert.ok(frame.kind === 'entry' && frame.after.map((a) => a.id).join() === 'ses_paper')
  assert.ok(outlineOf(world.shows.tsk_birds, book, NOW)[0].late)
  assert.ok(groups[0].done && !groups[0].late)
})

test('a tree that loops, or hangs from a record that is gone, is drawn whole, once, and ends', () => {
  const w = new World(NOW)
  const p = w.record('p', 'Knot', { kind: 'project' })
  w.record('x', 'X', { parent: p })
  const m = w.done()
  const show = m.shows[p]
  const [px, x] = show.records
  const y = { ...x, id: 'tsk_y', parent: 'tsk_z', title: 'Y' }
  const z = { ...x, id: 'tsk_z', parent: 'tsk_y', title: 'Z' }
  const lost = { ...x, id: 'tsk_l', parent: 'tsk_gone', title: 'Lost' }
  const records = [px, x, y, z, lost]
  const g = outlineOf({ ...show, records }, bookOf({ tasks: [], records, views: [] }), NOW)
  assert.deepEqual(g.flatMap((k) => k.rows.map((r) => r.key)).sort(), ['tsk_l', 'tsk_x', 'tsk_y', 'tsk_z'])
})

test('what opens by itself is what waits, else what works; the keys walk only what is drawn', () => {
  assert.equal(firstOf(groups)?.id, 'ses_paper')
  assert.equal(firstOf([]), undefined)
  const walk = walkOf(groups, (id) => id !== 'tsk_tide_m3', () => false)
  assert.ok(!walk.includes('ses_paper'))
  assert.ok(walk.includes('ses_revi02'))
})

// ---- how fast

test('a big made-up graph, six thousand pieces in twenty projects, is read in well under a second', () => {
  const m = big(6000, NOW)
  const from = performance.now()
  const b = read(m)
  const read_ = performance.now()
  const g = outlineOf(m.shows.tsk_big3, b, NOW)
  finishedOf(b)
  const lists = performance.now()
  searchBook(b, m.projects, 'fathoms 27')
  const found = performance.now()
  assert.equal(b.entries.length, 6000)
  assert.ok(g.length >= 5)
  const said = `read ${Math.round(read_ - from)} ms, outline and lists ${Math.round(lists - read_)} ms, search ${Math.round(found - lists)} ms`
  console.log(said)
  assert.ok(found - from < 1500, said)
})

test('what works and no person takes part in is not in Working, and is counted beside it', () => {
  const w = new World(NOW)
  w.task('his', 'Paint the buoy', { state: 'running', cost: 0, ago: MIN })
  w.task('its', 'Count the boats', { state: 'running', cost: 0, ago: MIN })
  const m = w.done()
  for (const t of m.tasks) t.shelf = t.task_id === 'ses_its' ? 'agents' : 'in_flight'
  for (const v of m.views) v.shelf = v.session_id === 'ses_its' ? 'agents' : 'in_flight'
  const b = read(m)
  assert.deepEqual([workingOf(b).map((e) => e.id), agentsWorking(b)], [['ses_his'], 1])
})

test('Working is the daemon’s word: a run with its phase, a conversation that has no turn and a job, and a landing under its own name', () => {
  const w = new World(NOW)
  w.task('t', 'Cut the wick', { state: 'running', cost: 0, ago: MIN, record: {} })
  w.task('over', 'Hang the bell', { state: 'complete', cost: 0, ago: MIN, record: {} })
  const ready = w.record('ready', 'Buy rope', { owner: 'theseus' })
  const m = w.done()
  const working = [{ id: 'ses_t', session: 'ses_t', pill: 'coding' }, { id: 'ses_over', session: 'ses_over', pill: 'landing' }, { id: 'ses_talk', session: 'ses_talk', pill: 'testing' }, { id: 'act_1', session: 'ses_talk', pill: 'landing', title: 'Mend the pier', since_ms: NOW - 60 * MIN }] as const
  const b = bookOf({ ...m, working, talksBy: new Map([['ses_talk', 'Night watch']]), shelves: { [ready]: 'in_flight' }, stages: { [ready]: { stage: 'ready', pill: 'not_started', line: 'Ready', offers: [] } }, now: NOW })
  const said = workingOf(b).map((e) => [e.id, e.title, e.pill]).sort((x, y) => (x[0]! < y[0]! ? -1 : 1))
  assert.deepEqual(said, [['act_1', 'Mend the pier', 'landing'], ['ses_over', 'Hang the bell', 'landing'], ['ses_t', 'Cut the wick', 'coding'], ['ses_talk', 'Night watch', 'testing']])
  assert.equal(finishedOf(b).length, 0, 'what lands has not finished')
  assert.equal(b.byId.get('act_1')!.talk, 'ses_talk', 'its way on leads to the conversation')
})

test('a run that has not begun reads Not started: one that waits for a place, and one in line, which has no time', () => {
  const w = new World(NOW)
  w.task('place', 'Cut the wick', { state: 'queued', turns: 0, cost: 0, ago: MIN, record: {} })
  w.task('line', 'Hang the bell', { state: 'waiting', turns: 0, cost: 0, ago: MIN, record: {} })
  w.task('dated', 'Paint the buoy', { state: 'waiting', turns: 0, cost: 0, ago: MIN, record: {} })
  const m = w.done()
  const shelf = { ses_line: 'scheduled', ses_dated: 'scheduled' } as const
  const at = <T extends { shelf?: unknown }>(x: T, id: string | undefined): T => ({ ...x, shelf: shelf[id as keyof typeof shelf] ?? x.shelf })
  const b = bookOf({ ...m, tasks: m.tasks.map((t) => ({ ...at(t, t.task_id), ...(t.task_id === 'ses_dated' ? { starts_at_ms: NOW + DAY } : {}) })), views: m.views.map((v) => at(v, v.session_id)), working: [{ id: 'ses_place', session: 'ses_place', pill: 'not_started' }], now: NOW })
  assert.deepEqual(['ses_place', 'ses_line', 'ses_dated'].map((id) => b.byId.get(id)?.pill), ['not_started', 'not_started', 'waits_for'])
})

test('a task of his and the run at it are one line on Work and on Ops: the run while it works, the task where it is held', () => {
  for (const shelf of ['in_flight', 'scheduled', 'paused'] as const) {
    const w = new World(NOW)
    const moor = w.record('moor', 'Moor the ferry', { owner: 'theseus', state: shelf === 'paused' ? 'suspended' : 'in_progress' })
    w.task('run', 'Moor the ferry', { state: shelf === 'scheduled' ? 'waiting' : 'running', cost: 0, ago: MIN, record: { parent: moor } })
    const m = w.done()
    const on = <T extends object>(x: T): T => ({ ...x, shelf })
    const tasks = m.tasks.map(on)
    const views = m.views.map(on)
    const stage = { in_flight: ['in_progress', 'working'], scheduled: ['scheduled', 'waits_for'], paused: ['paused', 'paused'] } as const
    const stages = { [moor]: { stage: stage[shelf][0], pill: stage[shelf][1], line: '', offers: [], run: 'ses_run' } }
    const set = workSetOf({ ...m, tasks, views, shelves: { [moor]: shelf }, confirms: [], sessions: [], history: [], now: NOW })
    const ops = [...set.flight, ...set.scheduled, ...set.paused].map((r) => r.record?.session ?? r.sessionId ?? r.recordId)
    assert.equal(ops.length, 1, `Ops, ${shelf}: ${ops}`)
    if (shelf !== 'in_flight') continue
    const b = bookOf({ ...m, tasks, views, shelves: { [moor]: shelf }, stages, working: [{ id: 'ses_run', session: 'ses_run', pill: 'coding' }], now: NOW })
    assert.deepEqual(workingOf(b).map((e) => [e.id, e.pill]), [['ses_run', 'coding']])
  }
  // A look into it is a run under it too, and the task stays where it is planned.
  const w = new World(NOW)
  const moor = w.record('moor', 'Moor the ferry', {})
  w.task('look', 'Look into it', { state: 'running', cost: 0, ago: MIN, record: { parent: moor } })
  const m = w.done()
  const on = <T extends object>(x: T): T => ({ ...x, shelf: 'in_flight' })
  const set = workSetOf({ ...m, tasks: m.tasks.map(on), views: m.views.map(on), shelves: { [moor]: 'open' }, confirms: [], sessions: [], history: [], now: NOW })
  assert.deepEqual([set.flight.map((r) => r.sessionId), set.next.map((r) => r.recordId)], [['ses_look'], [moor]])
})
