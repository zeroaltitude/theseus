// The simple pages know when Theseus runs a newer build than the one that served them (issue 169, `lib/stale.ts`). A page
// where nothing would be lost loads itself anew and is in the same place, which its address holds; else it says so in the
// bar, with a button.
import { useEffect, useState } from 'react'
import { RefreshCw } from 'lucide-react'
import type { Health } from '@protocol'
import { useRpc } from '@/lib/rpc'
import { reading, useComposing, wordsKept } from '@/lib/composing'
import { useDrafts } from '@/lib/drafts'
import { buildKey, hearBuild, holdsUnsent, STALE_TITLE, staleStep, wouldLose } from '@/lib/stale'
import { useOpsUi } from '@/ops/ui'

const TRIED = 'theseus.loaded.for'
const load = (build: string) => { sessionStorage.setItem(TRIED, build); window.location.reload() }

export function NewBuild() {
  const { data: h } = useRpc<Health>('health', undefined, 5000)
  const build = buildKey(h?.build)
  const stale = hearBuild(h?.build)
  const [say, setSay] = useState(false)
  useEffect(() => {
    if (!stale || !build) return
    let last = Date.now()
    const touched = () => { last = Date.now() }
    const on = ['keydown', 'pointerdown', 'pointermove', 'wheel', 'touchmove'] as const
    for (const e of on) window.addEventListener(e, touched, { capture: true, passive: true })
    const step = () => {
      const loses = wouldLose(document) || wordsKept() || !!useOpsUi.getState().toast || holdsUnsent({ book: useComposing.getState().book, reads: reading.files, drafts: useDrafts.getState().drafts.length, picked: useOpsUi.getState().turnProfile })
      const s = staleStep({ stale, loses, stillMs: Date.now() - last, build, tried: sessionStorage.getItem(TRIED) })
      // While he uses the page it says so too, and loads once he rests.
      setSay(s === 'say' || s === 'wait')
      if (s === 'load') load(build)
    }
    const t = setInterval(step, 500)
    return () => { clearInterval(t); for (const e of on) window.removeEventListener(e, touched, { capture: true }) }
  }, [stale, build])
  if (!say || !stale || !build) return null
  return (
    <button type="button" role="status" className="simple-chip" data-new-build="" title={STALE_TITLE} onClick={() => load(build)}>
      <RefreshCw size={14} aria-hidden /> <span className="sf-notphone">Theseus has a newer build:</span> load it
    </button>
  )
}
