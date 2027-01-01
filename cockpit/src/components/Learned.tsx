// What Theseus learned (theseus-pw1q.4): `learned.log`'s rows, newest first (pack moves, learned packs,
// extensions, routing corrections, syntheses), each with what, why, its numbers and its undo.
import { CARD_BODY } from '@/lib/cardfit'
import { History } from 'lucide-react'
import type { LearnedLogResult } from '@protocol'
import { useRpc } from '@/lib/rpc'
import { ago } from '@/lib/format'
import { Empty, Field, Panel } from '@/components/ui'
import { numbersLine } from '@/lib/learned'

export function LearnedCard({ now }: { now: number }) {
  const { data } = useRpc<LearnedLogResult>('learned.log', { limit: 12 }, 5000)
  return (
    <Panel help="systems.learned" title="What Theseus learned" icon={<History size={13} />} bodyClassName={CARD_BODY}>
      {!data && <Empty>reading what Theseus learned…</Empty>}
      {data?.building && <Empty>The ledger's index is still being built after a start.</Empty>}
      {data && !data.building && !data.rows.length && <Empty>Theseus has learned nothing yet.</Empty>}
      {data?.rows.map((r) => (
        <div key={r.position} className="mb-1.5 border-b border-white/5 pb-1.5">
          <Field label={`${r.kind} · ${ago(r.at_unix_ms, now)}`}>
            {r.what}
            {r.why && <span className="text-ink-dim"> ({r.why})</span>}
          </Field>
          {numbersLine(r.numbers) && <Field label="numbers" mono>{numbersLine(r.numbers)}</Field>}
          {r.undo && <Field label="undo" mono>{r.undo}</Field>}
        </div>
      ))}
      {data?.more && <div className="mt-1.5 text-[11px] text-ink-dim">older: theseus learned --since 30d</div>}
    </Panel>
  )
}
