// A turn's planning (issue 153): what its loops wrote before they called their tools, which the transcript folds once the
// turn's reply is there. The rule is `theseus_protocol::planning`'s, mirrored over the same nodes; both are tested on
// `crates/theseus-protocol/tests/fixtures/planning.json`. It reads the turn's typed parts, never the words.
import type { NodeInfo } from '@protocol'

/** The harness's nudges, whose answers go to no place (`planning::NUDGES`). */
const NUDGES = new Set(['harness:progress', 'harness:stop_nudge', 'harness:helper', 'harness:promise', 'harness:reask'])

/** A message nobody typed: the harness's lines, a task's report, a wake's note, an MCP server's (`planning::RELAYED`). */
const RELAYED = ['harness:', 'task:', 'wake:', 'mcp']

/** The tool that asks the owner a question: the words beside it are the question's own. */
const OWNER_ASK = 'owner_ask'

interface Loop { node?: string; text: boolean; called: boolean; kept: boolean; quiet: boolean }

/** One turn's planning, of its nodes in order: a loop's words are planning when it called a tool and a later loop has
 *  words. The first words after a person's message that joined the turn answer it, and stay. */
function ofTurn(nodes: NodeInfo[]): string[] {
  const loops = new Map<number, Loop>()
  const at = (i: number): Loop => {
    let l = loops.get(i)
    if (!l) loops.set(i, l = { text: false, called: false, kept: false, quiet: false })
    return l
  }
  let began = false
  let owed = false
  let nudged = false
  for (const n of nodes) {
    if (n.kind === 'user_message') {
      const author = n.author ?? ''
      if (NUDGES.has(author)) nudged = true
      else if (began && !RELAYED.some((r) => author.startsWith(r))) owed = true
    } else if (n.kind === 'assistant_message' && n.loop_index !== undefined) {
      began = true
      const l = at(n.loop_index)
      l.node = n.node_id
      l.text = n.text.trim() !== ''
      l.quiet = nudged && !owed
      nudged = false
      if (l.text && owed) { l.kept = true; owed = false }
    } else if (n.kind === 'tool_call' && n.loop_index !== undefined) {
      const l = at(n.loop_index)
      l.called = true
      if ((n.detail as Record<string, unknown> | null)?.tool === OWNER_ASK) l.kept = true
    }
  }
  // Only a turn whose last loop called nothing ended on an answer: one that runs still, or that a stop, a failure or a
  // limit ended at its tools, has none to fold its words under.
  if (loops.get(Math.max(-1, ...loops.keys()))?.called !== false) return []
  const last = Math.max(-1, ...[...loops].filter(([, l]) => l.text).map(([i]) => i))
  return [...loops].filter(([i, l]) => i < last && l.text && l.called && !l.kept && !l.quiet).flatMap(([, l]) => l.node ?? [])
}

/** The ids of the messages among `nodes` (a session's, oldest first) that are their turns' planning. A turn in `whole` is
 *  left out: it runs still, or it was stopped or failed, so it has no reply for its planning to fold under. */
export function planningOf(nodes: NodeInfo[], whole: (turn: string) => boolean = () => false): Set<string> {
  const turns = new Map<string, NodeInfo[]>()
  for (const n of nodes) {
    if (!n.turn_id) continue
    const t = turns.get(n.turn_id)
    if (t) t.push(n)
    else turns.set(n.turn_id, [n])
  }
  return new Set([...turns].filter(([t]) => !whole(t)).flatMap(([, ns]) => ofTurn(ns)))
}
