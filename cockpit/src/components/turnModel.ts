// The model that wrote a turn's reply and the thinking level its request was sent with, in its transcript header
// (issue 147: "theseus lists the model used, but not the thinking level, and it should list both"). The level is the
// daemon's words from the request it sent (`turn.ended`'s `level`): `effort high`, `thinking 16,000 tokens`, `no
// thinking`; a model with no such setting, and a row from before it, carry none, and nothing is guessed. A .ts module
// built with `createElement`, not JSX, so the tests render it as they run.
import { createElement, Fragment, type ReactElement } from 'react'
import type { TurnRow } from '../lib/turns.ts'

const CLASS = 'num text-[11px] text-ink-faint'

/** The model, then its level beside it; nothing without a model. */
export function TurnModel({ t }: { t: Pick<TurnRow, 'model' | 'level'> }): ReactElement | null {
  if (!t.model) return null
  return createElement(Fragment, null,
    createElement('span', { className: CLASS, title: 'the model that wrote the reply', 'data-testid': 'turn-model' }, t.model),
    t.level && createElement('span', { className: CLASS, title: 'the thinking level the call that wrote the reply was sent with', 'data-testid': 'turn-level' }, t.level))
}
