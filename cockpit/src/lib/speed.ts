// How fast the model wrote a turn (issue 133): its output rate, tokens a second while it wrote, from the turn's
// `decode` (the provider calls' own output tokens and the tokens written inside each call's writing window,
// `turn.ended`'s row). The rule is the daemon's, `crates/theseus-protocol/src/speed.rs`, so every surface says one
// number: under 8 output tokens, with no figures, or on a row from before the window (no `written_tokens`, builds 257
// to 259, whose window could be one burst), it says nothing; under 100 ms of window it says two significant figures.
// Pure, so `node --test` runs its test (`test/speed.test.ts`).
import type { Decode } from '@protocol'

/** A reply of fewer output tokens than this says no rate (the daemon's `SPEED_MIN_TOKENS`). */
export const SPEED_MIN_TOKENS = 8

/** Under this many milliseconds of window, a rate is said to two significant figures (the daemon's `SPEED_ROUGH_MS`). */
export const SPEED_ROUGH_MS = 100

/** Tokens a second while the model wrote: the tokens written inside the counted windows over the windows' summed
 *  time. Null with nothing counted, for a short reply, or for a row from before the window. */
export function perSecond(d: Decode | null | undefined): number | null {
  if (!d || d.written_tokens == null || d.calls === 0 || d.decode_ms === 0 || d.output_tokens < SPEED_MIN_TOKENS) return null
  return d.written_tokens * 1000 / d.decode_ms
}

/** `1,900 tok/s` (one decimal under ten, `8.5 tok/s`; two significant figures from a window under 100 ms,
 *  `2,800 tok/s`), or null as `perSecond`. Every rounding is half up and made once, from the rate itself, as the
 *  daemon's `rate` makes it, so both say the same digits. */
export function rateWords(d: Decode | null | undefined): string | null {
  const r = perSecond(d)
  if (r === null || !d) return null
  const tenths = Math.round(r * 10) / 10
  if (tenths < 10) return `${tenths.toFixed(1)} tok/s`
  let n = Math.round(r)
  if (d.decode_ms < SPEED_ROUGH_MS) {
    const step = 10 ** Math.max(0, String(Math.floor(r)).length - 2)
    n = Math.round(r / step) * step
  }
  return `${n.toLocaleString('en-US')} tok/s`
}
