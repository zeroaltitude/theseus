// The words of a change's stage (`work.changes`; docs/design/change-stages.md). The daemon says the stage, from
// evidence; here it is only named, dated and given its place on the way to live. Pure, tested by
// `test/changestages.test.ts`.
import type { ChangeRow, ChangeStage } from '@protocol'
import { span } from './figures.ts'

export type StageTone = 'live' | 'wait' | 'ok' | 'fault' | 'think' | 'idle'

export const STAGE: Readonly<Record<ChangeStage, { word: string; tone: StageTone; /** its step on the way, from 1; none where that is not known */ step?: number }>> = {
  working: { word: 'Working', tone: 'live', step: 1 },
  building: { word: 'Building', tone: 'live', step: 2 },
  testing: { word: 'Testing', tone: 'live', step: 3 },
  in_review: { word: 'In review', tone: 'think', step: 4 },
  fixing: { word: 'Fixing', tone: 'live', step: 5 },
  ready: { word: 'Ready', tone: 'wait', step: 6 },
  integrating: { word: 'Integrating', tone: 'live', step: 7 },
  full_test: { word: 'Full test', tone: 'live', step: 8 },
  merging: { word: 'Merging', tone: 'live', step: 9 },
  merged: { word: 'Merged, not live', tone: 'wait', step: 10 },
  installing: { word: 'Installing', tone: 'live', step: 11 },
  live: { word: 'Live', tone: 'ok', step: 12 },
  failed: { word: 'Failed', tone: 'fault' },
  stopped: { word: 'Stopped', tone: 'fault' },
  not_known: { word: 'Not known', tone: 'idle' },
}
export const STEPS = 12

/** A stage this page does not know is said as it came: a newer Theseus may have one more. */
export const stageOf = (r: Pick<ChangeRow, 'stage'>): (typeof STAGE)[ChangeStage] => STAGE[r.stage] ?? { word: String(r.stage).replaceAll('_', ' '), tone: 'idle' }

export function stageWords(r: Pick<ChangeRow, 'stage' | 'round'>): string {
  const { word } = stageOf(r)
  if (!r.round) return word
  if (r.stage === 'in_review') return r.round > 1 ? `${word}, round ${r.round}` : word
  return r.stage === 'fixing' ? `${word}, round ${r.round}` : `${word} a fix, round ${r.round}`
}

/** How long it has been there; what is over says when it was. */
export function sinceWords(r: Pick<ChangeRow, 'stage' | 'since_ms'>, now: number): string {
  if (r.since_ms == null) return 'since when is not known'
  const for_ = span(Math.max(0, now - r.since_ms))
  return r.stage === 'failed' || r.stage === 'stopped' ? `${for_} ago` : `for ${for_}`
}

/** What it waits on, as the end of a sentence. */
export const waitsWords = (r: Pick<ChangeRow, 'waits' | 'waits_on' | 'ask'>): string | undefined =>
  r.waits === 'owner' ? (r.ask ? 'waits for your answer' : undefined) : r.waits_on ? `waits ${r.waits === 'landing' ? 'for' : 'on'} ${r.waits_on}` : undefined

/** The entry of what waits for him by which he answers it, as Work and Ops name it in their address (`ops/queue.ts`): a question's or
 *  a failed run's. None where it does not wait on him. */
export const askKey = (r: Pick<ChangeRow, 'ask'>): string | undefined => (r.ask ? `${r.ask.startsWith('act_') ? 'q' : 'f'}:${r.ask}` : undefined)
