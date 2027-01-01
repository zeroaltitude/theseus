// Her planks (344): every change to himself that runs. The ledger has each one that he landed (`self.joined`: what main
// took, its title, its review), and each start with the commit it was built from. A change lives from the first start on a
// new commit after it. A new commit that none of his landings explains is a plank too, and says no more than it knows. Pure.
import type { LedgerEntry } from '@protocol'
import type { Plank } from './model.ts'

export const PLANK_ROWS = ['self.joined', 'server.started']
const PLANKS_N = 20

const text = (v: unknown): string | undefined => (typeof v === 'string' && v ? v : undefined)

/** What is known of them at the moment shown. */
export interface Planks {
  /** Those the hull holds, the last one first. */
  drawn: Plank[]
  /** How many came since `since`, drawn or not. */
  fresh: number
}

/** Her planks; `until` is the time machine's moment. */
export function planksOf(rows: readonly LedgerEntry[], since: number, until = Infinity): Planks {
  const out: Plank[] = []
  let landed: Plank[] = []
  let was: string | undefined
  for (const r of rows) {
    if (r.at_unix_ms > until) break
    const d = (r.data ?? {}) as Record<string, unknown>
    if (r.kind === 'self.joined') {
      landed.push({ id: r.position, at: r.at_unix_ms, title: text(d.why) ?? text(d.what) ?? 'a change', commit: text(d.merge), session: r.session_id ?? undefined, review: text(d.review) })
      continue
    }
    const commit = text((d.build as Record<string, unknown> | undefined)?.commit)
    if (!commit || commit === was) continue
    if (was) out.push(...(landed.length ? landed.map((p) => ({ ...p, at: r.at_unix_ms })) : [{ id: r.position, at: r.at_unix_ms, title: 'A new build of him', commit }]))
    was = commit
    landed = []
  }
  return { drawn: out.reverse().slice(0, PLANKS_N), fresh: out.filter((p) => p.at > since).length }
}
