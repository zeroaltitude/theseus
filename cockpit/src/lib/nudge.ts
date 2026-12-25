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

/** The re-ask guard's harness line (`turn::reask_step::GUARD_AUTHOR`, issue 73 phase 3). */
export const REASK_AUTHOR = 'harness:reask'

/** Each guard a model may answer with one word, and the word: `none` (its message promised nothing) for the promise
 *  guard, `new` (its question is one the owner's yes did not cover) for the re-ask guard. */
const ONE_WORD: Record<string, string> = { [GUARD_AUTHOR]: 'none', [REASK_AUTHOR]: 'new' }

/** Whether `answer` declined the guard `guard` (issue 73): the model answered the harness's line with its one word, or
 *  with no words, and called nothing. That answer is the harness's business: no surface shows it or the guard. */
export function declined(guard: NodeInfo | undefined, answer: NodeInfo): boolean {
  const word = guard?.kind === 'user_message' ? ONE_WORD[guard.author ?? ''] : undefined
  if (!word) return false
  const calls = (answer.detail as Record<string, unknown> | null)?.tool_calls
  if (Array.isArray(calls) && calls.length > 0) return false
  const words = (answer.text ?? '').replace(/^[^\p{L}\p{N}]+|[^\p{L}\p{N}]+$/gu, '')
  return words === '' || words.toLowerCase() === word
}

/** How an answer ended that its turn threw away and asked for again. */
const THROWN_AWAY = new Set(['refusal', 'model_context_window_exceeded'])

/** The nodes no transcript shows: each guard the model declined, and the answer that declined it (issue 73). The
 *  answer is the first assistant message after the guard that was kept; only the harness's own lines (a clock's, say)
 *  and an answer thrown away (refused, or cut at the window) may stand between them, and a person's message or a call
 *  between them means it was no decline. */
export function declinedNodes(nodes: NodeInfo[]): Set<NodeInfo> {
  const out = new Set<NodeInfo>()
  let guard: NodeInfo | undefined
  for (const n of nodes) {
    if (n.kind === 'user_message' && ONE_WORD[n.author ?? '']) { guard = n; continue }
    if (n.kind === 'user_message' && n.author?.startsWith('harness:')) continue
    if (n.kind === 'assistant_message' && guard && THROWN_AWAY.has(String((n.detail as Record<string, unknown> | null)?.stop_reason))) continue
    if (n.kind === 'assistant_message' && guard && declined(guard, n)) { out.add(guard); out.add(n) }
    guard = undefined
  }
  return out
}

/** The messages the re-ask check withdrew (issue 73, phase 3): the assistant message just before each re-ask guard
 *  the model did not pass on with `new`. They never reached the person; the transcript keeps them, marked so. */
export function heldNodes(nodes: NodeInfo[]): Set<NodeInfo> {
  const out = new Set<NodeInfo>()
  const passed = declinedNodes(nodes)
  let last: NodeInfo | undefined
  for (const n of nodes) {
    if (n.kind === 'user_message' && n.author === REASK_AUTHOR) {
      if (last && !passed.has(n)) out.add(last)
      last = undefined
      continue
    }
    if (n.kind === 'user_message' && n.author?.startsWith('harness:')) continue
    last = n.kind === 'assistant_message' ? n : undefined
  }
  return out
}

