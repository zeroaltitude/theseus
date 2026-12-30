// Planned work can be managed (GitHub issue 37, line 6): the self loop's container is kept out of the lists of plans, a
// project can be closed from its panel (`project.act`, what ends said first), and every row under
// Planned and Paused says how old it is and when it last changed. React is not rendered here, so the rules are pure
// functions and the page sources are read as text, as `simple-ops-horizon.test.ts` does.
import test from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { boardRows } from '../src/ops/board.ts'
import { lifeWords } from '../src/ops/facts.ts'
import { actCall, ageWords, changeSaid, draftOf, INBOX, leftBy, offersOf, openParts, patchOf, placeOf, placeWords, seenCall, targetsOf, tops, undoCall, withParts } from '../src/lib/plans.ts'
import type { ProjectInfo, TaskRecord } from '../src/protocol.gen/index.ts'
import { plannedRecords } from '../src/lib/taskboard.ts'
import { HOUR, info, NOW, record } from './ops-fixtures.ts'

const src = (f: string) => readFileSync(new URL(`../src/${f}`, import.meta.url), 'utf8')
const DAY = 24 * HOUR

const rowOf = (rec: ReturnType<typeof record>) => boardRows({ views: [], tasks: [], sessions: [], records: [rec], now: NOW, past: false }).find((r) => r.id === rec.id)!

test('a row says how old it is and when it last changed, in the page’s relative style', () => {
  const old = rowOf(record('tsk_old', { created_at_ms: NOW - 32 * DAY, updated_at_ms: NOW - 19 * DAY }))
  assert.equal(lifeWords(old, NOW), 'made 32d ago · last changed 19d ago')
  const untouched = rowOf(record('tsk_still', { created_at_ms: NOW - 32 * DAY, updated_at_ms: NOW - 32 * DAY }))
  assert.equal(lifeWords(untouched, NOW), 'made 32d ago, never changed')
})

test('a paused task row says it too, from its task’s own times', () => {
  const rows = boardRows({ views: [], tasks: [info(1, 'cancelled', { created_at_ms: NOW - 33 * DAY, updated_at_ms: NOW - 33 * DAY + HOUR })], sessions: [], records: [], now: NOW, past: false })
  assert.equal(lifeWords(rows[0], NOW), 'made 33d ago · last changed 32d ago')
})

test('the Planned box and the panel draw it: every row of Next steps, On the clock and Paused, and a step’s panel', () => {
  const page = src('simple/Ops.tsx')
  assert.match(page, /return \[line, lifeWords\(r, now\)\]\.filter\(Boolean\)\.join\(' · '\)/)
  assert.equal((page.match(/onPick=\{onPick\} aged \/>/g) ?? []).length, 2, 'scheduled and paused rows are aged')
  assert.match(src('ops/Inspector.tsx'), /const life = lifeWords\(r, now\)/)
  assert.match(src('ops/Inspector.tsx'), /data-testid="inspector-life"/)
})

test('the daemon keeps the self loop’s container out of the plans: the lists read `apart`, the record stays for its items', () => {
  const box = record('tsk_loopbox', { title: 'Self-improvement backlog' })
  const item = record('tsk_loopitem', { parent: 'tsk_loopbox' })
  const plan = record('tsk_plan', {})
  const all = [box, item, plan]
  assert.deepEqual(plannedRecords({ records: all, apart: ['tsk_loopbox'] }).map((r) => r.id), ['tsk_loopitem', 'tsk_plan'])
  assert.equal(plannedRecords({ records: all }), all, 'nothing apart: the same list')
  assert.deepEqual(plannedRecords(undefined), [])
  // Both pages read the list through it, and nothing guesses from a title.
  assert.match(src('simple/Ops.tsx'), /plannedRecords\(tl\)/)
  assert.match(src('views/Ops.tsx'), /plannedRecords\(tl\)/)
  assert.ok(!/Self-improvement backlog/.test(src('lib/taskboard.ts').replace(/\/\/.*$/gm, '').replace(/\/\*[\s\S]*?\*\//g, '')))
  // With it left out, the planned count says 0 where it said 1.
  const rows = boardRows({ views: [], tasks: [], sessions: [], records: [...plannedRecords({ records: [box], apart: ['tsk_loopbox'] })], now: NOW, past: false })
  assert.equal(rows.filter((r) => r.kind === 'step').length, 0)
})

test('the button is on an open project’s panel and not on a closed one, a plan or a step', () => {
  const closes = (rec: Parameters<typeof offersOf>[0]) => offersOf(rec).includes('close')
  assert.equal(closes(record('tsk_p', { kind: 'project', state: 'accepted' })), true)
  assert.equal(closes(record('tsk_p', { kind: 'project', state: 'in_progress' })), true)
  for (const state of ['done', 'failed', 'abandoned']) assert.equal(closes(record('tsk_p', { kind: 'project', state })), false, state)
  assert.equal(closes(record('tsk_i', { kind: 'item', state: 'accepted' })), false)
  assert.equal(closes(record('tsk_i', { state: 'accepted' })), false)
  assert.equal(closes(record('tsk_m', { kind: 'milestone', state: 'accepted' })), false)
  assert.match(src('ops/Inspector.tsx'), /<TaskActs r=\{mine\} stage=\{cx\.stages\?\.\[mine\.id\]\} projects=\{projects\} records=\{cx\.records\} need=\{need\} \/>/)
  assert.match(src('plan/Acts.tsx'), /Close…/)
})

test('closing reads what ends from Theseus, says it, and is off when the past is looked at', () => {
  const s = src('plan/Close.tsx')
  assert.match(s, /'project\.act', \{ act: \{ do: 'close', id, how: 'done' \}, look: true \}/)
  assert.match(s, /seen: e\.seen/, 'what he saw is what is ended')
  assert.match(src('plan/Acts.tsx'), /if \(past \|\|/)
})

// ---- what a page offers for what the owner plans, and what it sends (GitHub issue 157; `lib/plans.ts`)

const r = (id: string, more: Partial<TaskRecord> = {}): TaskRecord => ({ id, version: 3, title: id, objective: id, acceptance: [], state: 'accepted', deps: [], owner: 'agent', origin: { session: 's', principal: 'p' }, evidence: [], created_at_ms: 1, updated_at_ms: 1, ...more }) as TaskRecord
const p = (id: string, state = 'accepted'): ProjectInfo => ({ id, title: id, objective: '', acceptance: [], state, progress: { steps_done: 0, steps_total: 0, milestones_done: 0, milestones_total: 0, overdue: 0 } }) as ProjectInfo

test('each kind offers its own acts, a run none, and what ended only to be opened again', () => {
  assert.deepEqual(offersOf(r('t')), ['done', 'move', 'edit', 'drop', 'add'])
  assert.deepEqual(offersOf(r('m', { kind: 'milestone' })), ['done', 'add', 'edit', 'drop'])
  assert.deepEqual(offersOf(r('p', { kind: 'project' })), ['edit', 'close'])
  assert.deepEqual(offersOf(r('t', { state: 'done' })), ['reopen'])
  assert.deepEqual(offersOf(r('p', { kind: 'project', state: 'done' })), [])
  assert.deepEqual(offersOf(r('t', { session: 'ses_1' })), [])
})

test('an act names the versions the page shows, and nothing it was not told', () => {
  assert.deepEqual(actCall({ do: 'drop', ids: ['a'] }, [r('a')]), { act: { do: 'drop', ids: ['a'] }, versions: { a: 3 } })
  assert.deepEqual(actCall({ do: 'undo', id: 'u' }, []), { act: { do: 'undo', id: 'u' } })
})

test('what a drop takes along is every open part, and no run; a move takes the tops', () => {
  const all = [r('a'), r('b', { parent: 'a' }), r('c', { parent: 'b' }), r('d', { parent: 'a', state: 'done' }), r('run', { parent: 'a', session: 'ses' }), r('e')]
  assert.deepEqual(openParts('a', all).map((x) => x.id), ['b', 'c'])
  assert.deepEqual(withParts([all[0], all[5], all[1]], all).map((x) => x.id), ['a', 'b', 'c', 'e'])
  assert.deepEqual(tops([all[2], all[0], all[5]], all).map((x) => x.id), ['a', 'e'])
})

test('where it can go: the Inbox, the open projects and their open milestones by date; not where it is', () => {
  const recs = [r('m2', { kind: 'milestone', parent: 'one', due_at_ms: 9 }), r('m1', { kind: 'milestone', parent: 'one', due_at_ms: 4 }), r('m0', { kind: 'milestone', parent: 'one', state: 'done' })]
  const t = targetsOf([r('x', { parent: 'one' })], [p('one'), p('two', 'done')], recs)
  assert.deepEqual(t.map((x) => [x.id, x.here]), [[INBOX, false], ['one', true], ['m1', false], ['m2', false]])
})

test('an edit sends only what changed; a date taken away is said', () => {
  const at = new Date(2026, 5, 9, 12).getTime()
  const x = r('Mend the net', { acceptance: ['No holes'], due_at_ms: at })
  const d = draftOf(x)
  assert.equal(d.objective, '', 'a goal that only repeats the title is no goal')
  assert.equal(d.due, '2026-06-09')
  assert.equal(patchOf(x, d), null)
  assert.deepEqual(patchOf(x, { ...d, title: ' Mend both nets ', acceptance: 'No holes\n\n It floats ' }), { title: 'Mend both nets', acceptance: ['No holes', 'It floats'] })
  assert.deepEqual(patchOf(x, { ...d, due: '' }), { due: 'none' })
})

test('what a turn changed is said in one line, as Theseus says it, and seen or taken back as it was shown', () => {
  const names = ['a', 'b', 'c', 'd', 'e', 'f', 'g']
  const c = { id: 'und_1', acts: 3, by: 'Theseus', at_ms: 1, told: false, lines: [{ what: 'done', titles: ['Chart the bay'], ids: ['x'] }, { what: 'in the Inbox now', titles: names, ids: names }] }
  assert.equal(changeSaid(c), '“Chart the bay” is done. 7 tasks are in the Inbox now: “a”, “b”, “c”, “d”, “e”, 2 more.')
  assert.deepEqual(seenCall([c]), { do: 'seen', changes: { und_1: 3 } })
  assert.deepEqual(undoCall(c), { do: 'undo', id: 'und_1:3' })
})

test('how old a task is', () => {
  const D = 86_400_000
  assert.deepEqual([0.5, 1, 13, 14, 45, 60, 400].map((d) => ageWords(0, d * D)), ['new today', '1 day old', '13 days old', '2 weeks old', '6 weeks old', '2 months old', '13 months old'])
})

test('where a task is: its project and what is right over it, or the Inbox; the daemon’s own cases', () => {
  // `theseus_protocol::plan`'s test `a_place_is_the_project_and_what_is_right_over_it` holds the same list.
  const by = new Map([r('Harbour', { kind: 'project' }), r('Drawings', { kind: 'milestone', parent: 'Harbour' }), r('Chart', { parent: 'Drawings' }), r('Bell', { parent: INBOX })].map((x) => [x.id, x]))
  const at = (p?: string) => { const x = placeOf(p, by); return [x.words, x.id] }
  assert.deepEqual([at('Harbour'), at('Drawings'), at('Chart'), at(INBOX), at('Bell'), at()], [
    ['Harbour', 'Harbour'], ['Harbour › Drawings', 'Drawings'], ['Harbour › Chart', 'Chart'], ['Inbox', INBOX], ['Inbox › Bell', 'Bell'], ['Inbox', INBOX],
  ])
  assert.deepEqual([placeWords({ words: 'Harbour › Chart' }), placeWords({ words: 'Inbox › Bell' }), placeWords({ words: 'Inbox' }), placeWords({ words: 'Inboxes of old' })], ['in Harbour › Chart', 'Inbox › Bell', 'Inbox', 'in Inboxes of old'])
})

test('who had a task that was begun and left, as the daemon says it (`TaskRecord::left`)', () => {
  const let_go = (by: string, at_ms: number) => ({ identity: 'let go', by, at_ms })
  const t = (over: object) => leftBy({ state: 'in_progress', evidence: [], origin: { session: 'ses_wrote1' }, updated_at_ms: 40, ...over } as never)
  const two = [let_go('ses_first1', 10), let_go('ses_last01', 20)]
  const photo = { identity: 'a photo', by: 'ses_wrote1', at_ms: 30 }
  assert.deepEqual(t({}), { session: 'ses_wrote1', at: 40 })
  assert.deepEqual(t({ evidence: [...two, photo] }), { session: 'ses_last01', at: 20 })
  assert.equal(t({ state: 'accepted', evidence: [...two, photo] }), null)
  assert.deepEqual(t({ state: 'accepted', evidence: two }), { session: 'ses_last01', at: 20 })
  assert.equal(t({ claim: { by: 'exe_1', session: 'ses_holds1', until_ms: 99 } }), null)
  assert.equal(t({ state: 'done' }), null)
})

test('what has ended comes from its place, and lies in a drawer; the daemon’s own cases', () => {
  const by = new Map([r('Harbour', { kind: 'project' }), r('Chart', { parent: 'Harbour' }), r('Bell', { parent: INBOX })].map((x) => [x.id, x]))
  const at = (p: string | undefined, state: string, shelf: string) => { const x = placeOf(p, by, { state }, shelf as never); return [placeWords(x), x.drawer] }
  assert.deepEqual([at(INBOX, 'accepted', 'open'), at(INBOX, 'done', 'done'), at(undefined, 'abandoned', 'dropped'), at('Bell', 'done', 'done'), at('Chart', 'failed', 'dismissed')], [
    ['Inbox', undefined], ['from the Inbox', 'done'], ['from the Inbox', 'dropped'], ['from the Inbox › Bell', 'done'], ['from Harbour › Chart', 'dismissed'],
  ])
  // A failure that asks for him stands where it is, and what is an agent's lies in no drawer of what ended.
  assert.deepEqual([at(INBOX, 'failed', 'needs_you'), at(undefined, 'done', 'agents')], [['Inbox', undefined], ['Inbox', undefined]])
})
