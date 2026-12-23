// What is being written to a session outlives the box it is typed in, and is never sent behind anyone's back.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { BLANK, keep, resume, turned, useComposing } from '../src/lib/composing.ts'

test('each session keeps its own words, and one with nothing left is forgotten', () => {
  let book = keep({}, 'a', { text: 'go left' })
  book = keep(book, 'b', { text: 'go right' })
  book = keep(book, 'a', { cs: { kind: 'running' } })
  assert.deepEqual(book, { a: { text: 'go left', files: [], cs: { kind: 'running' } }, b: { text: 'go right', files: [], cs: { kind: 'idle' } } })
  assert.deepEqual(Object.keys(keep(keep(book, 'a', { text: '', cs: { kind: 'idle' } }), 'b', { text: '' })), [])
})

test('opened again while the turn still runs, a held message is still held', () => {
  const was = { ...BLANK, text: 'and then', cs: { kind: 'queued', text: 'first this' } } as const
  assert.equal(resume({ ...was, files: [] }, true).cs.kind, 'queued')
})

test('a message held for a turn that ended while no box was open comes back as words, not sent', () => {
  const r = resume({ text: 'and then', files: [], cs: { kind: 'queued', text: 'first this' } }, false)
  assert.deepEqual(r, { text: 'first this\nand then', files: [], cs: { kind: 'idle' } })
  assert.deepEqual(resume({ text: 'x', files: [], cs: { kind: 'running' } }, false), { text: 'x', files: [], cs: { kind: 'idle' } })
})

test('a message held for the turn’s end is given out once, however many boxes of its session are open', () => {
  const { put, turn } = useComposing.getState()
  put('two', { text: 'more', cs: { kind: 'queued', text: 'and then this' } })
  assert.deepEqual([turn('two', false), turn('two', false)], [{ send: 'and then this', steer: false }, null])
  assert.equal(useComposing.getState().book.two.text, 'more', 'what is typed since stays')
  assert.equal(turned({}, 'none', false).effect, null)
  const box = readFileSync(new URL('../src/ops/JoinPane.tsx', import.meta.url), 'utf8')
  assert.doesNotMatch(box, /kind: running \? 'turn_started'/, 'the box takes it from the session’s own record')
})

test('it is in the page’s memory alone', () => {
  useComposing.getState().put('s', (w) => ({ text: `${w.text}hello` }))
  assert.equal(useComposing.getState().book.s.text, 'hello')
  const code = readFileSync(new URL('../src/lib/composing.ts', import.meta.url), 'utf8').replace(/\/\/.*$/gm, '')
  assert.doesNotMatch(code, /localStorage|sessionStorage|location|history\./)
})
