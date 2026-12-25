// The ontology's control: retire a kind (`ontology.kind.retire`, which the daemon allows only for a kind nothing holds, and
// refuses otherwise in words). Retiring asks first.
import { Vote } from 'lucide-react'
import type { OntologyListResult } from '@protocol'
import { Empty, Panel } from '@/components/ui'
import { useRpc } from '@/lib/rpc'
import { ActButton } from '../ActButton'
import { retireKindWords } from './logic'

export function Kinds() {
  const { data: onto } = useRpc<OntologyListResult>('ontology.list', {}, 15_000)
  // Theseus's own kinds (those it was built with) are never taken away; only a kind someone added is offered.
  const kinds = (onto?.kinds ?? []).filter((k) => k.added_by !== 'seed' && k.basis !== 'given')
  return (
    <Panel help="simple.config.kinds" title="Kinds" icon={<Vote size={13} />} bodyClassName="flex flex-col gap-4 p-4">
      <section className="flex flex-col gap-2">
        <h3 className="simple-eyebrow">Retire a kind</h3>
        {!onto ? <Empty>reading…</Empty> : !kinds.length ? <p className="text-[13px] text-ink-faint">No kind has been added, and Theseus’s own kinds are never taken away, so there is nothing to retire.</p> : (
          <ul className="grid grid-cols-1 gap-x-8 md:grid-cols-2 xl:grid-cols-3">
            {kinds.map((k) => (
              <li key={k.name} className="flex items-center gap-3 border-b border-line py-1.5">
                <span className="min-w-0 flex-1 truncate text-[13px] text-ink" title={k.description}>{k.name}</span>
                <ActButton verb="kind_retire" params={{ name: k.name }} label="Retire" effect={retireKindWords(k.name)} tone="fault" submit="Yes, retire it" />
              </li>
            ))}
          </ul>
        )}
      </section>
    </Panel>
  )
}
