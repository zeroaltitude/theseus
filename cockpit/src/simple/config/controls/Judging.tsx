// Judging, the control: run the learning loop for a pack now (`judge.learn`), and judge past events the model missed
// (`judge.backfill`, which calls a model and so costs money, and which the daemon refuses unless the configuration file
// says the owner consents). The pack ladder and its promote and roll-back are the Judging tab's.
import { useState } from 'react'
import { GraduationCap } from 'lucide-react'
import type { PackListResult } from '@protocol'
import { Panel } from '@/components/ui'
import { useRpc } from '@/lib/rpc'
import { ActButton, FIELD } from '../ActButton'
import { backfillWords, isDay, learnWords } from './logic'

export function Judging() {
  const { data } = useRpc<PackListResult>('pack.list', undefined, 30_000)
  const packs = data?.packs.map((p) => p.pack) ?? []
  const [pack, setPack] = useState('')
  const chosen = pack || packs[0] || ''
  const learns = data?.packs.find((p) => p.pack === chosen)?.learns ?? false
  const [since, setSince] = useState('')
  return (
    <Panel help="simple.config.judging" title="The judging model: learn, fill in" icon={<GraduationCap size={13} />} bodyClassName="flex flex-col gap-4 p-4">
      <section className="flex flex-wrap items-center gap-2">
        <select value={chosen} onChange={(e) => setPack(e.target.value)} aria-label="which pack" className={FIELD}>
          {packs.map((p) => <option key={p} value={p}>{p}</option>)}
        </select>
        <ActButton verb="judge_learn" params={{ pack: chosen }} label="Learn now" effect={learnWords(chosen)} disabled={!learns} submit="Yes, run it" words={(r) => r.said || r.decision} />
        {chosen && !learns && <span className="text-[11px] text-ink-faint">the learning loop rewrites only {data?.packs.filter((p) => p.learns).map((p) => p.pack).join(' and ')}</span>}
        <span className="mx-1 text-ink-faint">·</span>
        <input value={since} onChange={(e) => setSince(e.target.value)} placeholder="since day, 2026-10-01" aria-label="the first day to judge again" className={`${FIELD} w-[190px]`} />
        <ActButton verb="judge_backfill" params={{ pack: chosen, since: since.trim() }} label="Judge past events again" effect={backfillWords(chosen, since.trim())} disabled={!chosen || !isDay(since)} submit="Yes, spend the money"
          words={(r) => `judged ${r.judged} of ${r.events} events, ${r.failed} failed, cost $${r.cost_usd.toFixed(2)} of a $${r.limit_usd.toFixed(2)} limit`} />
      </section>
    </Panel>
  )
}
