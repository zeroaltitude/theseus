// Upkeep in one line (349): what Theseus does to stay himself, which is judging, memory, taking in and his backup. "All well",
// or what needs a look, by the lamps the header has (`healthwords.ts`); then when memory was last sorted and how far the
// backup is. Pure: test/upkeep.test.ts.
import type { Health } from '@protocol'
import { ago, span } from './format.ts'
import { diskLamp, healthSummary, memoryLamp, type Lamp } from './healthwords.ts'
import type { Tone } from './taxonomy.ts'

const lamp = (name: string, tone: Tone, word: string): Lamp => ({ id: name, name, tone, word, detail: word })

function judging(h: Health): Lamp {
  const j = h.judge
  if (!j?.enabled) return lamp('judging', 'idle', 'off')
  if (j.gone || j.key.startsWith('failed')) return lamp('judging', 'fault', 'stands still')
  if (j.key === 'not configured') return lamp('judging', 'wait', 'has no key')
  if (j.paused) return lamp('judging', 'wait', 'rests: its day’s limit')
  if (j.breaker.startsWith('open')) return lamp('judging', 'wait', 'gets no answer')
  // What ranks memories has a breaker of its own.
  return j.breakers.some((b) => b.includes(': open')) ? lamp('ranking memories', 'wait', 'gets no answer') : lamp('judging', 'ok', 'on')
}

function takingIn(h: Health): Lamp {
  const s = h.imported?.sync
  if (!s) return lamp('taking in', 'idle', 'nothing')
  return s.error ? lamp('the last import', 'fault', 'failed') : s.warn ? lamp('the last import', 'wait', 'was missed') : lamp('taking in', 'ok', 'done')
}

/** A night that fails shows from that afternoon until the next one is done. Who has the judge or the memory off sorts nothing, and that is no
 *  trouble. */
const UNSORTED_MS = 36 * 3_600_000

function sorting(h: Health, now: number): Lamp | null {
  const at = h.memory?.sorted_ms
  if (!at || !h.judge?.enabled || h.memory?.mode === 'off') return null
  return now - at > UNSORTED_MS ? lamp('memory', 'wait', `not sorted for ${span(now - at)}`) : lamp('memory', 'ok', `sorted ${ago(at, now)}`)
}

/** This far behind, the backup needs a look. */
const BEHIND_MS = 600_000

/** The store's copy off the machine: whole, or how long something has waited to be copied. None is set up: nothing. */
function backup(h: Health, now: number): Lamp | null {
  const d = h.aws?.accounts.find((a) => a.durability)?.durability
  if (!d) return null
  if (d.state === 'stopped') return lamp('backup', 'fault', 'has stopped')
  // One that cannot even look knows of no oldest record: then since it last copied, else since the start.
  const since = d.oldest_unshipped_unix_ms ?? (d.state === 'caught_up' ? undefined : d.last_shipped_unix_ms ?? now - h.uptime_secs * 1000)
  if (since === undefined) return d.error ? lamp('backup', 'wait', 'without your newest settings') : lamp('backup', 'ok', 'whole')
  return lamp('backup', now - since > BEHIND_MS ? 'wait' : 'ok', `${span(now - since)} behind`)
}

/** How many notes memory holds, by its index: none while it does not say. */
export const notesHeld = (h: Health | undefined): string | undefined => {
  const n = h?.index?.status?.nodes
  return n ? `${n.toLocaleString('en-US')} notes` : undefined
}

export function upkeepLine(h: Health, now: number): { tone: Tone; words: string } {
  // These two are said when they are well, too.
  const told = [sorting(h, now), backup(h, now)].filter((l) => l !== null)
  const { tone, trouble, words } = healthSummary([judging(h), memoryLamp(h, now), takingIn(h), diskLamp(h.disk, ''), ...told])
  return { tone, words: [trouble.length ? words : 'all well', ...told.filter((l) => l.tone === 'ok').map((l) => `${l.name} ${l.word}`)].join(' · ') }
}
