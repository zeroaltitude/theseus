import test from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'

const read = (p: string) => readFileSync(new URL(p, import.meta.url), 'utf8')
test('private notes use only the read door and present inert text on the live connection', () => {
  const view = read('../src/simple/ops/ToldNotes.tsx')
  const host = read('../src/simple/Ops.tsx')
  assert.match(host, /linked && <ToldNotes \/>/)
  assert.match(view, /key=\{epoch\}/)
  assert.match(view, /'told\.list'/)
  assert.match(view, /<pre[^>]*>\{text\}<\/pre>/)
  assert.doesNotMatch(view, /'told\.undo'|localStorage|sessionStorage|dangerouslySetInnerHTML|useRpc|setInterval/)
})
