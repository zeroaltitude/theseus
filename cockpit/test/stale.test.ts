// A page older than the daemon's build (`src/lib/stale.ts`, bundle 260): after an install an open tab keeps drawing
// with its old code (issue 133's speed never showed in it), and the heartbeat bar offers a reload.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { buildKey, pageBuild, STILL_MS, staleStep } from '../src/lib/stale.ts'

const b258 = { version: '1.0.6', commit: '28821cbe96f660133b6ed3e0d8de109c71ed96ce' }
const b260 = { version: '1.0.6', commit: 'a1b2c3d4e5f60718293a4b5c6d7e8f9012345678' }

test('a build is its version and commit, and none is null', () => {
  assert.equal(buildKey(b258), '1.0.6@28821cbe96f660133b6ed3e0d8de109c71ed96ce')
  assert.equal(buildKey({ version: '1.0.6' }), '1.0.6')
  assert.equal(buildKey(undefined), null)
  assert.equal(buildKey(null), null)
})

test('the first build heard is the page\'s, and only a different one later makes it stale', () => {
  let seen = pageBuild(null, undefined)
  assert.deepEqual(seen, { first: null, stale: false })
  seen = pageBuild(seen.first, b258)
  assert.deepEqual(seen, { first: buildKey(b258), stale: false })
  seen = pageBuild(seen.first, b258)
  assert.equal(seen.stale, false)
  // The daemon was down a moment (no health): nothing is said either way.
  assert.equal(pageBuild(seen.first, undefined).stale, false)
  // An install: the daemon now serves a newer cockpit than the page holds.
  const after = pageBuild(seen.first, b260)
  assert.deepEqual(after, { first: buildKey(b258), stale: true })
})

test('an older page loads itself once, when nothing would be lost and nobody touches it; else it says so', () => {
  const at = { stale: true, loses: false, stillMs: STILL_MS, build: 'b2', tried: null }
  assert.equal(staleStep(at), 'load')
  assert.equal(staleStep({ ...at, stillMs: 10 }), 'wait')
  assert.equal(staleStep({ ...at, loses: true }), 'say', 'words that are typed stay')
  assert.equal(staleStep({ ...at, tried: 'b2' }), 'say', 'never twice for one build')
  assert.equal(staleStep({ ...at, tried: 'b1' }), 'load')
  assert.equal(staleStep({ ...at, stale: false }), 'none')
  assert.equal(staleStep({ ...at, build: null }), 'none')
})
