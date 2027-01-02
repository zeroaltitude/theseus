// Who this Theseus is to another server (372): its fingerprint, to read to somebody, and both public keys to copy. What is
// wrong with the key is said loudly; neither is ever cut short. The keys are long, so they come in a read of their own, once.
import { useState } from 'react'
import { Copy } from 'lucide-react'
import type { Health, IdentityGetResult } from '@protocol'
import { cn } from '@/lib/format'
import { useRpc } from '@/lib/rpc'
import { Field } from '@/components/ui'

export function IdentityField({ identity }: { identity: Health['identity'] }) {
  const ready = identity?.state === 'ready'
  const { data } = useRpc<IdentityGetResult>('identity.get', {}, 0, { enabled: ready })
  const [done, setDone] = useState(false)
  if (!identity) return null
  if (!ready) return <Field label="identity"><span className={cn('whitespace-normal', identity.state === 'broken' ? 'text-fault' : 'text-ink-faint')}>{identity.state}: {identity.why}</span></Field>
  const copy = () => {
    void navigator.clipboard?.writeText(JSON.stringify(data, null, 2))
    setDone(true)
    setTimeout(() => setDone(false), 1200)
  }
  return (
    <Field label="identity" mono>
      <span className={identity.name_lacks && identity.name ? 'text-wait' : ''} title={identity.name_lacks}>{identity.name ?? 'no name'}</span>{' · '}
      <span title={identity.why ?? identity.id} className="whitespace-normal">{identity.fingerprint}</span>
      {data && <button onClick={copy} title="copy both public keys" aria-label="copy both public keys" className="ml-1.5 inline-flex align-middle text-ink-faint hover:text-ink">
        {done ? <span className="text-[10px] text-ok">copied</span> : <Copy size={11} />}
      </button>}
    </Field>
  )
}
