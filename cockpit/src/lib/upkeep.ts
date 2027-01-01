// Upkeep in one line (349): what Theseus does to stay himself, which is judging, memory and taking in. "All well", or what
// needs a look, by the lamps the header has (`healthwords.ts`); then when memory was last sorted. Pure: test/upkeep.test.ts.
import type { Health } from '@protocol'
import { ago } from './format.ts'
import { diskLamp, healthSummary, memoryLamp, type Lamp } from './healthwords.ts'
import type { Tone } from './taxonomy.ts'

const lamp = (name: string, tone: Tone, word: string): Lamp => ({ id: name, name, tone, word, detail: word })

function judging(h: Health): Lamp {
  const j = h.judge
  if (!j?.enabled) return lamp('judging', 'idle', 'off')
  if (j.gone || j.key.startsWith('failed')) return lamp('judging', 'fault', 'stands still')
  if (j.paused) return lamp('judging', 'wait', 'rests: its day’s limit')
  return j.breaker.startsWith('open') ? lamp('judging', 'wait', 'gets no answer') : lamp('judging', 'ok', 'on')
}

function takingIn(h: Health): Lamp {
  const s = h.imported?.sync
  if (!s) return lamp('taking in', 'idle', 'nothing')
  return s.error ? lamp('the last import', 'fault', 'failed') : s.warn ? lamp('the last import', 'wait', 'was missed') : lamp('taking in', 'ok', 'done')
}

export function upkeepLine(h: Health, now: number): { tone: Tone; words: string } {
  const { tone, trouble, words } = healthSummary([judging(h), memoryLamp(h, now), takingIn(h), diskLamp(h.disk, '')])
  const sorted = h.memory?.sorted_ms
  return { tone, words: [trouble.length ? words : 'all well', sorted && `memory sorted ${ago(sorted, now)}`].filter(Boolean).join(' · ') }
}
