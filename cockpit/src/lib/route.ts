// How routing placed a turn, in words (M5 25e; the effort since route.v3, theseus-qe3v): a `route.decided` row read
// as the ledger's line and the turn view's chip. Pure, with no import but the protocol's types, so `node --test` runs
// its test (`test/route.test.ts`).
import type { LedgerEntry } from '@protocol'

type D = Record<string, any>

/** The word a surface adds when the turn's model was the operator's and not Jev's verdict (theseus-h66v4.3): the route's
 *  own `reason`, never the model compared with a default. The TypeScript mirror of `TurnRoute::pin_footer`
 *  (`crates/theseus-protocol/src/route.rs`), and the one place the cockpit decides it: the route footer and the turn chip
 *  both call it. */
export function pinFooter(reason: string | undefined): 'pinned' | null {
  return reason === 'pinned' ? 'pinned' : null
}

/** The mode in words (theseus-h66v4.3), the mirror of `TurnRoute::mode_words`: on a pinned turn the model was not routed,
 *  so the mode was only Jev's read (`Jev: quick`; rows from before issue 176); on every other reason it is the bare mode. */
export function modeWords(reason: string | undefined, mode: string): string {
  return pinFooter(reason) ? `Jev: ${mode}` : mode
}

/** What a `route.decided` row says of its turn: the mode Jev judged, why the turn ran where it ran, the effort Jev
 *  answered and why the turn ran at its effort, and the effort its requests carried when Jev's applied. */
export interface TurnRouted {
  mode?: string
  reason: string
  profile?: string
  from?: string
  effort?: string
  effortReason?: string
  /** Jev's effort was set on the requests (`applied`, or `clamped` to `[routing] effort_bounds`). */
  effortApplied?: string
  /** Why the turn ran on its model, in the daemon's one phrase (issue 131, build 259): `pinned by you`,
   *  `Jev: quick reply`, `held one turn to keep the cache`. Absent from a row written before it. */
  why?: string
}

/** The turn's route as it ended: a one-turn detour sent back to the session's model (a 429 or a refused compile)
 *  writes the phrase it ended with on its `turn.ended` row (build 259), which stands over its `route.decided` row's,
 *  so the header never says the turn ran on a model that did not answer it. Any other turn's route is as it was. */
export function endedRoute(t: TurnRouted | undefined, ended: Record<string, unknown>): TurnRouted | undefined {
  return t && typeof ended.why === 'string' ? { ...t, why: ended.why } : t
}

/** A `route.decided` row's fields, as the turn view reads them. */
export function routedOf(r: LedgerEntry): TurnRouted {
  const d = (r.data ?? {}) as D
  const str = (v: unknown) => (typeof v === 'string' ? v : undefined)
  return {
    mode: str(d.mode), reason: str(d.reason) ?? '', profile: str(d.profile), from: str(d.from),
    effort: str(d.effort), effortReason: str(d.effort_reason),
    effortApplied: d.effort_applied === true ? str(d.effort_ran) : undefined,
    why: str(d.why),
  }
}

/** The effort in words: `effort max (Jev)`, `effort high (Jev; clamped from max)`, or Jev's answer and why it did not
 *  apply (`Jev: max, unsure`); nothing when Jev answered none. */
export function effortWords(t: TurnRouted): string {
  if (t.effortApplied) {
    return t.effortReason === 'clamped' ? `effort ${t.effortApplied} (Jev; clamped from ${t.effort})` : `effort ${t.effortApplied} (Jev)`
  }
  if (!t.effort) return ''
  return `Jev: ${t.effort}, ${(t.effortReason ?? '').replaceAll('_', ' ')}`.replace(/, $/, '')
}

/** The turn chip's head: Jev's mode, or `no verdict`; for a pinned turn `pinned`, with the mode worded as Jev's read
 *  (`pinned · Jev: quick`), since the model was not routed (theseus-h66v4.3). When Jev also answered an effort that did
 *  not apply, it folds into that read (`pinned · Jev: quick, high, unsure`) and not a second `Jev:` (N3); `chipEffort`
 *  is then empty. */
export function chipHead(t: TurnRouted): string {
  const pin = pinFooter(t.reason)
  if (!pin) return t.mode ?? 'no verdict'
  if (!t.mode) return pin
  const read = modeWords(t.reason, t.mode)
  const folded = foldedEffort(t)
  return `${pin} · ${folded ? `${read}, ${folded}` : read}`
}

/** What follows the chip's head: the effort in words, unless `chipHead` already carried it. */
export function chipEffort(t: TurnRouted): string {
  return pinFooter(t.reason) && t.mode && foldedEffort(t) ? '' : effortWords(t)
}

/** Jev's effort that did not apply, without its `Jev: ` lead (`high, unsure`): what a pinned chip folds into its read. */
function foldedEffort(t: TurnRouted): string {
  return t.effortApplied ? '' : effortWords(t).replace(/^Jev: /, '')
}

/** The ledger's line for a `route.decided` row: `chat → sonnet (verdict) · effort high (Jev) · waited 12 ms`. */
export function routeLine(r: LedgerEntry): string {
  const d = (r.data ?? {}) as D
  const t = routedOf(r)
  const where = t.profile && t.from && t.profile !== t.from ? `${t.from} → ${t.profile}` : t.profile ?? ''
  // Why it ran there, in the daemon's phrase (build 259), right after where it ran.
  const head = `${t.mode ?? 'no verdict'} · ${where} (${t.reason})${d.detour ? ' · this message alone' : ''}${t.why ? ` · ${t.why}` : ''}`
  const effort = effortWords(t)
  const wait = typeof d.wait_ms === 'number' ? ` · waited ${d.wait_ms} ms${d.late ? ', late' : ''}` : ''
  // A running task's checkpoint (theseus-ypnxt.9), or a routed turn's (theseus-a1wvq): why it was asked, and what
  // a switch cost cold.
  const check = d.source === 'task checkpoint' || d.source === 'turn checkpoint' ? ` · ${d.source}: ${d.trigger ?? 'asked'}${d.cache_usd != null ? `, ${d.cold_tokens} cold tokens (~$${Number(d.cache_usd).toFixed(4)})` : ''}` : ''
  return `${head}${effort ? ` · ${effort}` : ''}${check}${wait}`
}
