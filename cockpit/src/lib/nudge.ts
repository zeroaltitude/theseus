// The stop nudge in words (theseus-fh0u): the same line as `TurnNudge::line` in theseus-protocol, so the cockpit's
// turn view, the CLI, the terminal UI, and the reply's post on Discord say one thing. The promise rule's line (issue 73)
// mirrors `TurnPromise::line` the same way.
import type { NodeInfo, TurnNudge, TurnPromise } from '@protocol'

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
    case 'declined':
      return `${said}: asked to back it, the reply said it promised nothing.`
  }
}

/** Whether a surface shows the promise's line: never for a decline, the reader's own false hit (`TurnPromise::shown`). */
export function promiseShown(p: TurnPromise): boolean {
  return p.outcome !== 'declined'
}

/** The promise guard's harness line, by its author (`turn::promise_step::GUARD_AUTHOR`). */
export const GUARD_AUTHOR = 'harness:promise'

/** Whether `answer` declined the promise guard `guard` (issue 73, phase 1b): the model answered the harness's line with
 *  the one word `none`, or with no words, and called nothing. The reader's own false hit: no surface shows either. */
export function declined(guard: NodeInfo | undefined, answer: NodeInfo): boolean {
  if (guard?.kind !== 'user_message' || guard.author !== GUARD_AUTHOR) return false
  const calls = (answer.detail as Record<string, unknown> | null)?.tool_calls
  if (Array.isArray(calls) && calls.length > 0) return false
  const words = (answer.text ?? '').replace(/^[^\p{L}\p{N}]+|[^\p{L}\p{N}]+$/gu, '')
  return words === '' || words.toLowerCase() === 'none'
}

/** The nodes no transcript shows: each promise guard the model declined, and the answer that declined it (issue 73,
 *  phase 1b). The answer is the first assistant message after the guard; only the harness's own lines (a clock's,
 *  say) may stand between them, and a person's message or a call between them means it was no decline. */
export function declinedNodes(nodes: NodeInfo[]): Set<NodeInfo> {
  const out = new Set<NodeInfo>()
  let guard: NodeInfo | undefined
  for (const n of nodes) {
    if (n.kind === 'user_message' && n.author === GUARD_AUTHOR) { guard = n; continue }
    if (n.kind === 'user_message' && n.author?.startsWith('harness:')) continue
    if (n.kind === 'assistant_message' && guard && declined(guard, n)) { out.add(guard); out.add(n) }
    guard = undefined
  }
  return out
}

