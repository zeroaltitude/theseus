// What Theseus does on its own, the control: say whether the last thing it said first was welcome (`initiative.rate`, with
// the week's measure from `initiative.week` beside it).
import { ThumbsDown, ThumbsUp } from 'lucide-react'
import type { InitiativeWeekResult } from '@protocol'
import { Empty, Panel } from '@/components/ui'
import { pct } from '@/lib/format'
import { useRpc } from '@/lib/rpc'
import { ActButton } from '../ActButton'

export function Initiative() {
  const { data } = useRpc<InitiativeWeekResult>('initiative.week', {}, 60_000)
  return (
    <Panel help="simple.config.initiative" title="Was what Theseus said first welcome?" icon={<ThumbsUp size={13} />} bodyClassName="flex flex-col gap-3 p-4">
      {!data ? <Empty>reading…</Empty> : (
        <p className="text-[13px] text-ink-dim">
          In the last seven days Theseus spoke first {data.spoke} {data.spoke === 1 ? 'time' : 'times'}: {data.up} welcomed, {data.down} not{data.up_share !== undefined && data.up_share !== null ? ` (${pct(data.up_share)} welcomed)` : ''}.
          It kept {data.kept} of {data.kept + data.unkept} promises to follow up{data.kept_share !== undefined && data.kept_share !== null ? ` (${pct(data.kept_share)})` : ''}. It is set to speak first at the “{data.level}” level.
        </p>
      )}
      <div className="flex flex-wrap items-center gap-2">
        <ActButton verb="initiative_up" params={{ rating: 'up' }} label={<><ThumbsUp size={13} />The latest was welcome</>} effect="Mark the latest message Theseus sent first as welcome. Theseus counts it when it decides how much to speak first." tone="plain" words={() => 'noted: welcome'} />
        <ActButton verb="initiative_down" params={{ rating: 'down' }} label={<><ThumbsDown size={13} />The latest was not</>} effect="Mark the latest message Theseus sent first as not welcome. Theseus counts it when it decides how much to speak first." tone="plain" words={() => 'noted: not welcome'} />
      </div>
    </Panel>
  )
}
