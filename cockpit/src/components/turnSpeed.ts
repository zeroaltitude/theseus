// How fast a turn's model wrote, in its transcript header (issue 133): the first token whenever it is known, and the
// rate whenever the turn's `decode` carries one (`lib/speed.ts`, the daemon's rule). A .ts module built with
// `createElement`, not JSX, so the tests render it as they run (`node --experimental-strip-types` reads no JSX).
import { createElement, Fragment, type ReactElement } from 'react'
import type { TurnRow } from '../lib/turns.ts'
import { ms } from '../lib/figures.ts'
import { rateWords } from '../lib/speed.ts'

const CLASS = 'num text-[11px] text-ink-faint'

/** The two readouts, either alone, or nothing with neither. */
export function TurnSpeed({ t }: { t: Pick<TurnRow, 'first_token_ms' | 'decode'> }): ReactElement | null {
  const rate = rateWords(t.decode)
  const first = t.first_token_ms != null
  if (!first && !rate) return null
  return createElement(Fragment, null,
    first && createElement('span', { className: CLASS, title: 'time to the first token', 'data-testid': 'turn-first-token' }, `first token ${ms(t.first_token_ms)}`),
    rate && createElement('span', { className: CLASS, title: 'output tokens a second while the model wrote, its reasoning included', 'data-testid': 'turn-rate' }, rate))
}
