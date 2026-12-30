// The page tests' browser leaves nothing running, however its test ends: one left by a test that was killed kept the
// signing key locked for hours (2026-12-29).
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { existsSync, readFileSync, rmSync } from 'node:fs'
import { chromeAt } from './stand-in/browser.ts'

/** Whether `pid` is still that Chrome, by its command line, which a zombie has none of. */
const alive = (pid: number, dir: string) => { try { return readFileSync(`/proc/${pid}/cmdline`, 'utf8').includes(dir) } catch { return false } }
const skip = !chromeAt() ? 'no Chrome here' : !existsSync('/proc/self/cmdline') ? 'no /proc here' : false

test('Chrome ends when the test that holds it is killed', { skip, timeout: 60_000 }, async () => {
  const at = new URL('./stand-in/browser.ts', import.meta.url).href
  const run = `const { Browser } = await import(${JSON.stringify(at)}); const b = await Browser.open(); console.log(JSON.stringify([b.child.pid, b.dir])); setInterval(() => {}, 1000)`
  const holder = spawn(process.execPath, ['--experimental-strip-types', '--disable-warning=ExperimentalWarning', '--input-type=module', '-e', run], { stdio: ['ignore', 'pipe', 'inherit'] })
  const [pid, dir] = await new Promise<[number, string]>((ok, no) => {
    holder.stdout.once('data', (d: Buffer) => ok(JSON.parse(String(d))))
    holder.once('exit', () => no(new Error('it ended before Chrome was up')))
  })
  try {
    assert.ok(alive(pid, dir))
    holder.kill('SIGKILL')
    for (let i = 0; i < 200 && alive(pid, dir); i++) await new Promise((ok) => setTimeout(ok, 50))
    assert.ok(!alive(pid, dir), 'Chrome outlived its test')
  } finally {
    if (alive(pid, dir)) process.kill(pid, 'SIGKILL')
    rmSync(dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 })
  }
})
