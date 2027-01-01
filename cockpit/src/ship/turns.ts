// A stream's nodes as its turns (`door.ts`). Pure, so `npm test` runs it (test/turns.test.ts).
import type { NodeInfo } from '@protocol'

export interface Turn { id: string; nodes: NodeInfo[] }

/** The newest `n` turns of `nodes` (in the stream's order), the oldest first. `cut`: older nodes were not read, so the
 *  oldest turn here may lack its start, and is left out unless it is the only one. */
export function turnsOf(nodes: readonly NodeInfo[], n: number, cut: boolean): Turn[] {
  const by = new Map<string, NodeInfo[]>()
  for (const x of nodes) {
    if (!x.turn_id) continue
    const t = by.get(x.turn_id)
    if (t) t.push(x)
    else by.set(x.turn_id, [x])
  }
  const turns = [...by].map(([id, ns]) => ({ id, nodes: ns }))
  return turns.slice(cut && turns.length > 1 ? 1 : 0).slice(-n)
}
