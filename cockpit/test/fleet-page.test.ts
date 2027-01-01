// The right panel of Fleet in a real browser (343): what he writes goes to the talk he opened, though a newer one came to the same
// place meanwhile.
import { after, before, test } from 'node:test'
import assert from 'node:assert/strict'
import { existsSync } from 'node:fs'
import type { FleetListResult } from '../src/protocol.gen/index.ts'
import { answersOf } from './stand-in/answers.ts'
import { Browser, chromeAt } from './stand-in/browser.ts'
import { made } from './stand-in/data.ts'
import { standIn, type StandIn } from './stand-in/server.ts'

const DIST = new URL('../../crates/theseusd/cockpit/dist', import.meta.url).pathname
const skip = !existsSync(DIST) ? 'the cockpit is not built' : !chromeAt() ? 'no Chrome here' : false
let b: Browser
let s: StandIn
let newest = 'ses_talk1'
before(async () => {
  if (skip) return
  const world = answersOf(made(Date.now()))
  s = await standIn(DIST, (method, p) => {
    if (method === 'turn.submit') return {}
    const r = world(method, p)
    return method === 'fleet.list' ? { ...(r as FleetListResult), rows: (r as FleetListResult).rows.map((x) => (x.part === 'place' ? { ...x, open: newest } : x)) } : r
  })
  b = await Browser.open()
  await b.calm()
})
after(async () => { await b?.close(); await s?.close() })

const BOX = '[data-testid="join-pane"] textarea'
const write = (words: string) => b.eval(`(() => { const t = document.querySelector('${BOX}'); Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(t, ${JSON.stringify(words)}); t.dispatchEvent(new Event('input', { bubbles: true })) })()`)
const send = async () => {
  const sent = () => s.asked.filter((a) => a.method === 'turn.submit').map((a) => (a.params as { session_id: string }).session_id)
  const was = sent().length
  await b.eval(`document.querySelector('${BOX}').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }))`)
  for (let i = 0; i < 60 && sent().length === was; i++) await b.settle(50)
  return sent().slice(was)
}

for (const what of ['place:web', 'ship']) test(`${what}: what he writes goes to the talk he opened, and the newer one is a press away`, { skip }, async () => {
  newest = 'ses_talk1'
  await b.size(1440, 900)
  await b.go(`http://127.0.0.1:${s.port}/fleet?open=${what}`, BOX)
  await write('My answer')
  newest = 'ses_talk2'
  s.push('execution.changed', {})
  await b.until(`document.querySelector('[data-testid="newer-talk"]')`)
  assert.equal(await b.eval(`document.querySelector('${BOX}').value`), 'My answer')
  assert.deepEqual(await send(), ['ses_talk1'])
  await b.eval(`document.querySelector('[data-testid="newer-talk"]').click()`)
  await b.until(`!document.querySelector('[data-testid="newer-talk"]') && document.querySelector('${BOX}')`)
  await write('And to this one')
  assert.deepEqual(await send(), ['ses_talk2'])
})
