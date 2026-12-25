// What a task has beside its words (GitHub issue 157): the form's draft, and the patch an edit sends.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import type { TaskListResult, TaskRecord } from '../src/protocol.gen/index.ts'
import { takenBy } from '../src/lib/plans.ts'
import { badLink, linksOf, moreDraftOf, morePatchOf, waitTargets } from '../src/lib/planmore.ts'

test('what was left alone is not sent, and what was emptied is cleared', () => {
  const was = moreDraftOf({ priority: 'first', start_at_ms: new Date(2026, 10, 3, 9).getTime(), notes: 'Ask twice', links: [{ url: 'https://harbour.example/a', title: 'The chart' }] }, ['tsk_a'])
  assert.deepEqual(was, { priority: 'first', start: '2026-11-03', notes: 'Ask twice', links: 'The chart https://harbour.example/a', waits: ['tsk_a'] })
  assert.deepEqual(morePatchOf(was, { ...was, notes: 'Ask twice\n' }), {})
  assert.deepEqual(morePatchOf(was, { priority: '', start: '', notes: '', links: '', waits: [] }), { priority: 'none', start: 'none', notes: '', links: [], waits_for: [] })
  assert.deepEqual(morePatchOf(moreDraftOf(undefined), { ...moreDraftOf(undefined), priority: 'later', waits: ['tsk_b'] }), { priority: 'later', waits_for: ['tsk_b'] })
})

test('a link is a name and its address on one line; what is no address is said', () => {
  assert.deepEqual(linksOf('The chart of 1911 https://harbour.example/a?b=1\n\n https://harbour.example/c '), [{ url: 'https://harbour.example/a?b=1', title: 'The chart of 1911' }, { url: 'https://harbour.example/c' }])
  assert.equal(badLink('https://harbour.example/a'), null)
  assert.equal(badLink('https://harbour.example/a\nthe chart'), 'chart')
  assert.equal(badLink('javascript:alert(1)'), 'javascript:alert(1)')
})

test('a task waits for no part of itself, no whole it is in, and nothing that waits for it', () => {
  const t = (id: string, title: string, more: Partial<TaskRecord> = {}) => ({ id, title, state: 'accepted', deps: [], ...more }) as unknown as TaskRecord
  const all = [t('whole', 'The boathouse'), t('me', 'Paint', { parent: 'whole' }), t('part', 'Scrape', { parent: 'me' }), t('after', 'Varnish', { deps: ['me'] }), t('later', 'Launch', { deps: ['after'] }),
    t('rope', 'Buy rope'), t('done', 'Buy paint', { state: 'done' }), t('run', 'Buy tar', { session: 'ses_1' }), t('p', 'Harbour', { kind: 'project' })]
  assert.deepEqual(waitTargets(all[1], all, '', []).map((x) => x.id), ['rope'])
  assert.deepEqual(waitTargets(all[1], all, 'buy  ROPE', []).map((x) => x.id), ['rope'])
  assert.deepEqual(waitTargets(all[1], all, '', ['rope']), [])
})

test('a task that is nobody’s is begun by Theseus where its project lets it, and nowhere else', () => {
  // As the daemon writes them: a plain task has no `kind`.
  const t = (id: string, parent?: string, over = {}) => ({ id, parent, owner: 'agent', state: 'accepted', title: id, ...over }) as unknown as TaskRecord
  const records = [t('p', undefined, { kind: 'project' }), t('m', 'p', { kind: 'milestone' }), t('a', 'm'), t('b', 'p', { owner: 'owner' }), t('c', 'q')]
  const more = { p: { takes: { id: 'x', budget_micros: 1, at_once: 1, at_ms: 1 } } } as unknown as TaskListResult['more']
  assert.deepEqual(records.map((r) => takenBy(r, more, records)), [false, false, true, false, false])
})
