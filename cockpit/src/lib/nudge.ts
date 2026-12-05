// The stop nudge in words (theseus-fh0u): the same line as `TurnNudge::line` in theseus-protocol, so the cockpit's
// turn view, the CLI, the terminal UI, and the reply's post on Discord say one thing. The promise rule's line (issue 73)
// mirrors `TurnPromise::line` the same way.
import type { TurnNudge, TurnPromise } from '@protocol'

/** `Nudged once: the reply said more work would follow; the model went on.` */
export function nudgeLine(n: TurnNudge): string {
  const then = n.acted ? 'the model went on' : 'the model answered without acting'
  return `Nudged once: the reply said more work would follow; ${then}.`
}

/** `Promised "I'll continue with item 2 next": a wake is set for 16:41.` */
export function promiseLine(p: TurnPromise): string {
  const said = `Promised "${p.said}"`
  switch (p.outcome) {
    case 'kept':
      return `${said}: kept: ${p.kept ?? 'something is set to do it'}.`
    case 'wake':
      return `${said}: a wake is set for ${p.wake?.at ?? 'later'}.`
    case 'stopped':
      return `${said}: asked to back it, the reply said it stopped.`
    case 'unbacked':
      return `${said}: nothing is set to do it (${p.why ?? 'no wake could be set'}).`
  }
}
