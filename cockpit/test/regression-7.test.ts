import { test } from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
const src = (p: string) => readFileSync(new URL('../src/' + p, import.meta.url), 'utf8')

test('after a loss or a reconnect the Ship reads what works again, and the deck with the other pushed reads', () => {
  const s = src('ship/useShipData.ts')
  assert.match(s, /case 'events.lost':\n\s+for \(const id of watched\.current\.keys\(\)\) readSession\(id, 0\)\n\s+void queries\.invalidateQueries\(\)/)
  assert.match(s, /client\.onOpen\(\(\) => \{ watched\.current\.clear\(\) \}\)/, 'a new connection watches, and reads, each of them again')
  assert.match(src('lib/rpc.ts'), /PUSHED = new Set\(\[[^\]]*'ship\.deck'/)
})
