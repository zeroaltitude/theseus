// DEFCON in the cockpit (issue 87, slice 4; design note "Work hosts", §4.7): the Policy view lists the open signals
// with the owner's Acknowledge, and the warnings elsewhere (the Ship's lamp, the simple Ops line) open it. Pure: the
// words and the press's params, tested by `test/defcon.test.ts`. The press itself is the daemon's `defcon.ack`, under
// its own owner-in-person check (the web UI with no agent behind it); nothing here decides who may press.
import type { DefconAckParams, DefconSignalView, DefconStatus } from '@protocol'

/** Where every DEFCON warning leads: the Policy view's DEFCON panel. */
export const DEFCON_HREF = '/policy#defcon'

/** The open hard signals a status lists: the ones the owner acknowledges, oldest first. */
export function hardListed(st: DefconStatus | undefined | null): DefconSignalView[] {
  return (st?.open ?? []).filter((s) => s.hard).sort((a, b) => a.at_ms - b.at_ms)
}

/** The open signals, hard first, then the newest. */
export function signalsListed(st: DefconStatus | undefined | null): DefconSignalView[] {
  return [...(st?.open ?? [])].sort((a, b) => Number(b.hard) - Number(a.hard) || b.at_ms - a.at_ms)
}

/** The press's params, bound to exactly the hard signals listed: the daemon acknowledges those and no other, and
 *  refuses the press, writing nothing, if one of them is no longer open. `null` when nothing listed is hard. */
export function ackParams(listed: readonly DefconSignalView[]): DefconAckParams | null {
  const signals = [...new Set(listed.filter((s) => s.hard).map((s) => s.id))].sort()
  return signals.length ? { signals, all: false } : null
}

/** The confirmation asked before the press: what it clears, and that it closes nothing. */
export function ackAsk(listed: readonly DefconSignalView[]): string {
  const hard = listed.filter((s) => s.hard)
  const what = hard.length === 1 ? `the hard signal "${hard[0].what}"` : `these ${hard.length} hard signals`
  return `Acknowledge ${what}? It clears the DEFCON display once you have looked, and nothing else: it locks and unlocks nothing.`
}

/** A signal's line: hard or soft (a soft one past the count's 72 hours as old, issue 109), what it means, the row it
 * came from. Fixed words from the daemon only. */
export function signalLine(s: DefconSignalView): string {
  return `${s.hard ? 'hard' : s.old ? 'soft (old)' : 'soft'} · ${s.what} (${s.row})`
}

/** The panel's title: the level and its name, and how many are open. */
export function defconTitle(st: DefconStatus | undefined | null): string {
  if (!st) return 'DEFCON'
  const open = [st.hard ? `${st.hard} hard` : '', st.soft ? `${st.soft} soft` : ''].filter(Boolean).join(' · ')
  return `DEFCON ${st.level} (${st.name})${open ? ` · ${open}` : ''}`
}
