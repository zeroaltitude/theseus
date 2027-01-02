// Over a box that writes into a conversation: that others read what he writes there, and who (issue 361). Nothing over one
// that only the two of them read. The box sends its words with `OTHERS_TOLD` only where this line stands, and the daemon
// posts them in the channel only then.
import type { Health, SessionInfo } from '@protocol'
import { readersOf } from '@/lib/log'
import { useRpc } from '@/lib/rpc'

export function useReaders(session: SessionInfo | undefined) {
  const { data: health } = useRpc<Health>('health', undefined, 5000)
  return readersOf(session, health?.places?.places)
}

export function Readers({ of }: { of: ReturnType<typeof readersOf> }) {
  if (!of.others) return null
  return <div data-testid="readers" title={of.place?.unchecked ?? undefined} className="px-3 pb-1 pt-1 text-[11.5px] text-wait">You write in {of.place?.name} · {of.words}</div>
}
