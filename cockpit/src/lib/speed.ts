// How fast the model wrote a turn (issue 133): its output rate, tokens a second after the first token, from the turn's
// `decode` (the provider calls' own output tokens and time after each first token, `turn.ended`'s row). The rule is the
// daemon's, `crates/theseus-protocol/src/speed.rs`, so every surface says one number: under 40 output tokens, or with no
// figures, it says nothing. Pure, so `node --test` runs its test (`test/speed.test.ts`).
import type { Decode } from '@protocol'

/** A reply of fewer output tokens than this says no rate (the daemon's `SPEED_MIN_TOKENS`). */
export const SPEED_MIN_TOKENS = 40

/** Tokens a second after the first: the output tokens, less each call's first, over the summed time after each call's
 *  first token. Null with nothing counted or for a short reply. */
export function perSecond(d: Decode | null | undefined): number | null {
  if (!d || d.calls === 0 || d.decode_ms === 0 || d.output_tokens < SPEED_MIN_TOKENS) return null
  return Math.max(0, d.output_tokens - d.calls) * 1000 / d.decode_ms
}

/** `1,900 tok/s` (one decimal under ten, `8.5 tok/s`), or null as `perSecond`. */
export function rateWords(d: Decode | null | undefined): string | null {
  const r = perSecond(d)
  if (r === null) return null
  return `${r < 10 ? r.toFixed(1) : Math.round(r).toLocaleString('en-US')} tok/s`
}
