// Why each row under "Needs you" is there (`ops/needs.ts`): the daemon's words are found for what they are about, and a
// press sends the one call that does what it says. In a real browser: nothing is sent before the press.
import { after, before, test } from 'node:test'
import assert from 'node:assert/strict'
import { existsSync } from 'node:fs'
import { boardRows, unaskedCards } from '../src/ops/board.ts'
import { callOf, needOfItem, needOfRow, shortSuggest } from '../src/ops/needs.ts'
import { answerOf, queueOf } from '../src/ops/queue.ts'
import { bulkVerbs } from '../src/ops/selection.ts'
import { workSetOf } from '../src/simple/ops/workset.ts'
import { confirm, NOW, record, view } from './ops-fixtures.ts'
import { answersOf, needsOf } from './stand-in/answers.ts'
import { Browser, chromeAt } from './stand-in/browser.ts'
import { made, NEEDS, whyEach } from './stand-in/data.ts'
import { standIn, type StandIn } from './stand-in/server.ts'

test('a reason is found by the question, the failed run or the record, and never by the conversation it is in', () => {
  const c = confirm('act_1', { session_id: 'ses_a' })
  const fell = view('exe_f', 'task', 'failed', { session_id: 'ses_a' }, 'needs_you')
  const [a, f] = [queueOf({ confirms: [c], views: [] })[0], queueOf({ confirms: [], views: [fell] })[0]]
  const needs = { act_1: NEEDS.approval, exe_f: NEEDS.failed, tsk_w: NEEDS.mint }
  assert.equal(needOfItem(needs, a), NEEDS.approval)
  assert.equal(needOfItem(needs, f), NEEDS.failed)
  assert.equal(needOfItem({ ses_a: NEEDS.failed }, a), undefined)
  const rows = boardRows({ views: [], tasks: [], sessions: [], records: [record('tsk_w', { state: 'waiting_human' })], queue: [], now: NOW, past: false })
  assert.equal(needOfRow(needs, unaskedCards(rows)[0]), NEEDS.mint)
})

test('each act is the one call that does it, and none where there is nothing to send it about', () => {
  // At the version he sees, and only as the bringing back of what is set aside: `self.retry` does more than that.
  assert.deepEqual(callOf('bring_back', { record: 'tsk_w', version: 7 }), { method: 'self.retry', params: { item: 'tsk_w', bring_back: true, version: 7 } })
  assert.equal(callOf('bring_back', { record: 'tsk_w' }), null)
  assert.deepEqual(callOf('dismiss', { run: 'exe_f' }), { method: 'execution.dismiss', params: { execution_id: 'exe_f' } })
  assert.ok(callOf('retry', { run: 'exe_f' })?.ask, 'a retry spends: it asks once more')
  for (const act of ['bring_back', 'dismiss', 'retry', 'start', 'done'] as const) assert.equal(callOf(act, {}), null)
})

test('the console lists what the daemon says waits: a failure beside an approval in one conversation, and none that is over', () => {
  const c = confirm('act_1', { session_id: 'ses_a', execution_id: 'exe_a' })
  const fell = view('exe_f', 'task', 'failed', { session_id: 'ses_a' }, 'needs_you')
  const over = view('exe_o', 'task', 'failed', { session_id: 'ses_b' }, 'needs_you')
  const ids = (needs?: Record<string, unknown>) => queueOf({ confirms: [c], views: [fell, over], needs }).map((i) => i.confirm?.correlation_id ?? i.view?.id).sort()
  assert.deepEqual(ids({ act_1: 1, exe_f: 1 }), ['act_1', 'exe_f'])
  // A question that came since the list was read is there at once; without a list nothing is left out.
  assert.deepEqual(ids({}), ['act_1'])
  assert.deepEqual(ids(), ['act_1', 'exe_f', 'exe_o'])
})

test('a change that waits and a job that failed in one conversation are both listed', () => {
  const changed = record('tsk_c', { state: 'accepted', session: 'ses_a', proposal: { card: 'act_gone', by: 'ses_a', base_version: 1, at_ms: 1, objective: 'Tar two' } } as Parameters<typeof record>[1])
  const job = view('job_1', 'job', 'failed', { session_id: 'ses_a', shelf: 'needs_you' }, 'needs_you')
  const needs = { act_gone: NEEDS.change_gone, job_1: NEEDS.failed }
  const set = workSetOf({ views: [job], tasks: [], sessions: [], records: [changed], shelves: { tsk_c: 'needs_you' }, needs, confirms: [], history: [], now: NOW })
  assert.deepEqual([...set.queue.map((i) => needOfItem(needs, i)), ...set.waiting.map((r) => needOfRow(needs, r))], [NEEDS.change_gone, NEEDS.failed])
})

test('a task\u2019s raise takes no decline, so that a list of several never ends a task; its Stop is an answer of its own', () => {
  const ask = (id: string, no: string) => confirm(id, { tool: 'budget.reset', budget: { spent_usd: 4.8, limit_usd: 5, needed_usd: 0.35, lifetime_usd: 9, go_on_usd: 12 }, options: [{ id: 'go_on', label: 'Go on' }, { id: no, label: no }] } as Parameters<typeof confirm>[1])
  const [task, talk] = [ask('act_t', 'stop'), ask('act_c', 'decline')].map((c) => queueOf({ confirms: [c], views: [] })[0])
  assert.equal(answerOf(task, { verb: 'decline' }), null)
  assert.equal(answerOf(task, { verb: 'stop' })!.params.option, 'stop')
  assert.equal(answerOf(talk, { verb: 'decline' })!.params.option, 'decline')
  assert.equal(answerOf(talk, { verb: 'stop' }), null)
  // What the bar of several offers: the ordinary No alone.
  const rows = boardRows({ views: [view('exe_home', 'conversation', 'needs_you', { session_id: 'ses_home' }, 'needs_you')], tasks: [], sessions: [], records: [], queue: [task, talk], now: NOW, past: false })
  const no = bulkVerbs(rows, [task, talk]).find((v) => v.verb === 'decline')!
  assert.deepEqual(no.items.map((x) => x.params), [{ question_id: 'act_c', option: 'decline', note: undefined }])
  assert.equal(bulkVerbs(rows, [task]).find((v) => v.verb === 'decline')!.items.length, 0)
})

test('a budget row is named by what is asked: a raise to its figure, or a reset', () => {
  const title = (go_on_usd?: number) => queueOf({ confirms: [confirm('act_b', { tool: 'budget.reset', budget: { spent_usd: 4.8, limit_usd: 5, needed_usd: 0.35, lifetime_usd: 9, go_on_usd } } as Parameters<typeof confirm>[1])], views: [] })[0].title
  assert.equal(title(12), 'Go on, up to $12.00')
  assert.equal(title(), 'Reset its spend to $0 and go on')
})

test('every kind says three things, and its row has room for the suggestion', () => {
  for (const [k, n] of Object.entries(NEEDS)) {
    assert.ok(n.what && n.why && n.suggest, k)
    assert.ok(shortSuggest(n).length < 130, `${k}: ${shortSuggest(n)}`)
    if (n.press) assert.equal(shortSuggest(n), n.press.word)
  }
})

const DIST = new URL('../../crates/theseusd/cockpit/dist', import.meta.url).pathname
const skip = !existsSync(DIST) ? 'the cockpit is not built' : !chromeAt() ? 'no Chrome here' : false
let b: Browser
let s: StandIn
before(async () => { if (!skip) { b = await Browser.open(); await b.calm() } })
after(async () => { await b?.close() })
const on = async (path: string, ready: string, run: () => Promise<void>) => {
  s = await standIn(DIST, answersOf(made(Date.now(), whyEach)))
  try { await b.size(1440, 900, false); await b.go(`http://127.0.0.1:${s.port}${path}`, ready); await run() } finally { await s.close() }
}
const text = (q: string) => b.eval<string>(`document.querySelector(${JSON.stringify(q)})?.innerText ?? ''`)
// Every call that changes something, whatever it is: all but what is known to read. `project.act` with `look` only looks, and `session.mode`
// with no mode only asks.
const READS = /\.(list|show|get|status|read|history|inspect|explain|digest|report|next|links|week|today|changes|habits|takers|attachments|kept|peek|window|tail|agenda|watch|unwatch|cites|recalls|resolved?)$|^(health|initialize|client\.\w+|ledger\.\w+)$/
const sent = () => s.asked.filter((a) => !READS.test(a.method) && !(a.method === 'project.act' && (a.params as { look?: boolean }).look) && !(a.method === 'session.mode' && !(a.params as { mode?: string }).mode)).map((a) => [a.method, a.params])
const press = (words: string) => b.eval(`(() => { const e = [...document.querySelectorAll('[data-testid="needs-why"] button')].find((x) => x.textContent.trim().startsWith(${JSON.stringify(words)})); if (!e) throw new Error('no button'); e.click() })()`)

test('the seven rows and a failure each say what happened, why, and what is suggested', { skip }, () => on('/', '[data-testid="needs-row"]', async () => {
  const rows = await b.eval<string[]>(`[...document.querySelectorAll('#ops-needs [data-testid="needs-row"]')].map((e) => e.innerText)`)
  // The rows are the daemon's own, each once and no other: counted, and by their ids.
  const world = made(Date.now(), whyEach)
  const needs = needsOf(world)
  assert.equal(rows.length, Object.keys(needs).length)
  const set = workSetOf({ views: world.views, tasks: world.tasks, sessions: world.sessions, records: world.records, shelves: world.shelves, needs, confirms: [], history: [], now: Date.now() })
  const ids = [...set.queue.map((i) => i.confirm?.correlation_id ?? i.view?.id ?? i.task?.execution_id), ...set.waiting.map((r) => r.id)]
  assert.deepEqual(ids.sort(), Object.keys(needs).sort())
  for (const k of ['root_has_it', 'root_offered', 'root_declined', 'mint', 'stopped', 'back', 'needs', 'failed']) {
    const n = NEEDS[k]
    assert.ok(rows.some((t) => t.startsWith(n.what) && t.includes(n.why) && t.includes(`Suggested: ${shortSuggest(n)}`)), `${k} in ${JSON.stringify(rows)}`)
  }
  assert.doesNotMatch(rows.join(' '), /record waits|Yours to do, or/)
  assert.deepEqual(sent(), [], 'nothing is sent by looking')
}))

test('what was set aside is brought back by one press, over the record', { skip }, () => on('/?sel=tsk_park3', '[data-testid="needs-why"]', async () => {
  const why = await text('[data-testid="needs-why"]')
  for (const part of [NEEDS.root_declined.what, NEEDS.root_declined.why, NEEDS.root_declined.suggest, NEEDS.root_declined.press!.does, 'Suggested']) assert.ok(why.includes(part), `${part} in ${why}`)
  const at = await b.eval<{ why: number; record: number }>(`(() => { const y = (e) => e.getBoundingClientRect().top; const p = document.querySelector('[data-testid="inspector-step"]'); const rec = [...p.querySelectorAll('section')].find((x) => /^record/i.test(x.innerText.trim())); return { why: y(p.querySelector('[data-testid="needs-why"]')), record: y(rec) } })()`)
  assert.ok(at.why < at.record, JSON.stringify(at))
  await press('Bring it back')
  await b.until(`!document.querySelector('[data-testid="needs-why"]')`)
  assert.deepEqual(sent(), [['self.retry', { item: 'tsk_park3', bring_back: true, version: 1 }]])
}))

test('a change on main that looked like a fix suggests no answer: bringing it back and Done stand unmarked', { skip }, () => on('/?sel=tsk_park1', '[data-testid="needs-why"]', async () => {
  const words = await b.eval<string[]>(`[...document.querySelectorAll('[data-testid="plan-acts"] button')].map((e) => e.textContent.trim())`)
  assert.equal(words[0], 'Bring it back')
  assert.equal(words.filter((w) => w === 'Done').length, 1)
  // What it looked like is there to be read; and what each answer does, and that there is no Undo, is said beside it.
  assert.match(await text('[data-testid="inspector-step"]'), /looked like a fix\s+https:\/\/example\.com\/harbour\/pull\/4/)
  const does = await b.eval<string[]>(`[...document.querySelectorAll('[data-testid="answer-does"]')].map((e) => e.innerText)`)
  assert.ok(does.length === 3 && /can be filed again\. There is no Undo/.test(does[1]) && /remembers.*There is no Undo/.test(does[2]), does.join())
  // The answers of that list alone: what the plan would refuse is not drawn.
  assert.deepEqual(words.filter((w) => w), ['Bring it back', 'Done', 'Won\'t do'])
  assert.equal(await b.eval<number>(`document.querySelectorAll('[data-testid="needs-why"] .nw-mark').length`), 0)
  await b.eval(`document.querySelector('[data-testid="plan-acts"] [data-answer="done"]').click()`)
  await b.until(`document.querySelector('.pl-said')`)
  assert.deepEqual(sent().map(([m, p]) => [m, (p as { act: unknown }).act]), [['project.act', { do: 'own_settle', id: 'tsk_park1', how: 'done', version: 1, no_undo_shown: true }]])
}))

test('a suggested Won\'t do on that list is its own request, and says before the press that there is no Undo', { skip }, () => on('/?sel=tsk_park4', '[data-testid="needs-why"]', async () => {
  assert.equal(await text('[data-testid="needs-why"] .nw-does'), NEEDS.mint.press!.does)
  assert.match(NEEDS.mint.press!.does, /There is no Undo\./)
  await press('Won\'t do')
  await b.until(`document.querySelector('.pl-said')`)
  assert.deepEqual(sent().map(([m, p]) => [m, (p as { act: unknown }).act]), [['project.act', { do: 'own_settle', id: 'tsk_park4', how: 'drop', version: 1, no_undo_shown: true }]])
}))

test('the full Operations page draws the suggested button too, first and marked', { skip }, () => on('/ops?sel=tsk_todo1', '[data-testid="needs-why"]', async () => {
  assert.equal(NEEDS.stopped.press!.act, 'start')
  const first = await b.eval<string>(`document.querySelector('[data-testid="plan-acts"] button').textContent.trim()`)
  assert.equal(first.replace(/…$/, ''), NEEDS.stopped.press!.word)
  assert.match(await text('[data-testid="needs-why"] .nw-press'), /^Suggested/)
}))

test('Stop on a task\u2019s raise says that the task ends, and is sent by a second press alone, by the mouse and by the keys', { skip }, async () => {
  const c = { ...confirm('act_b', { tool: 'budget.reset', budget: { spent_usd: 4.8, limit_usd: 5, needed_usd: 0.35, lifetime_usd: 9, go_on_usd: 12 } }), expires_at_ms: 0, options: [
    { id: 'go_on', label: 'Go on', style: 'primary', takes_note: false, effect: 'it may spend up to $12.00, and the call runs' }, { id: 'stop', label: 'Stop', style: 'danger', takes_note: false, effect: 'the task ends' }] } as ReturnType<typeof confirm>
  for (const by of ['mouse', 'keys']) {
    const w = made(Date.now(), whyEach)
    w.confirms = [c]
    w.needs.act_b = NEEDS.budget_raise
    s = await standIn(DIST, answersOf(w))
    try {
      await b.size(1440, 900, false)
      await b.go(`http://127.0.0.1:${s.port}/ops?sel=q:act_b`, '[data-verb="decline"]')
      if (by === 'mouse') await b.eval(`document.querySelector('[data-verb="decline"]').click()`)
      else await b.key('n')
      await b.until(`document.querySelector('[data-testid="stop-form"]')`)
      const form = await text('[data-testid="stop-form"]')
      assert.match(form, /The task ends\.\s+Stop\s+Leave it waiting/)
      assert.doesNotMatch(form, /Decline|note/i)
      assert.equal(await b.eval<number>(`document.querySelectorAll('input[aria-label="note"]').length`), 0)
      assert.deepEqual(sent(), [], 'nothing is sent by the first press')
      if (by === 'mouse') await b.eval(`document.querySelector('[data-testid="stop-form"] [type="submit"]').click()`)
      else await b.enter()
      await b.until(`!document.querySelector('[data-testid="stop-form"]')`)
      assert.deepEqual(sent(), [['work.answer', { question_id: 'act_b', option: 'stop' }]])
    } finally { await s.close() }
  }
})

test('a failure is dismissed by the suggested button', { skip }, () => on('/?sel=f:exe_fell', '[data-testid="needs-why"]', async () => {
  assert.ok((await text('[data-testid="needs-why"]')).includes(NEEDS.failed.why))
  await press('Dismiss')
  await b.until(`!document.querySelector('[data-testid="needs-why"]') || !document.querySelector('[data-testid="needs-why"]').innerText.includes(${JSON.stringify(NEEDS.failed.why)})`)
  assert.deepEqual(sent(), [['execution.dismiss', { execution_id: 'exe_fell' }]])
}))
