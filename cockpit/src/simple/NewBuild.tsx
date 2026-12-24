// The simple pages know when Theseus runs a newer build than the one that served them (issue 169, `lib/stale.ts`). A page
// where nothing would be lost loads itself anew and is in the same place, which its address holds; else it says so in the
// bar, with a button. Pages with editors of their own (settings, memories, a conversation's page) keep pending work in
// more ways than a page can be asked for from outside, so there it is always his press.
import { useEffect, useRef, useState } from 'react'
import { useLocation } from 'react-router'
import { RefreshCw } from 'lucide-react'
import type { Health } from '@protocol'
import { useRpc } from '@/lib/rpc'
import { reading, useComposing, wordsKept } from '@/lib/composing'
import { useDrafts } from '@/lib/drafts'
import { buildKey, Fields, hearBuild, holdsUnsent, STALE_TITLE, staleStep, standsOpen, type Field } from '@/lib/stale'
import { useOpsUi } from '@/ops/ui'
import { usePlanSaid } from '@/plan/usePlan'

/** The pages that load themselves: what is his on them is known here. */
const ALONE: ReadonlySet<string> = new Set(['/', '/work', '/bench', '/telemetry'])
const TRIED = 'theseus.loaded.for'
const load = (build: string) => { sessionStorage.setItem(TRIED, build); window.location.reload() }
const fieldOf = (e: Event): Field | null => (e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement || e.target instanceof HTMLSelectElement ? e.target : null)

/** What is his on the page and nowhere else: what he changed, what stands open, what he has not sent. */
const loses = (fields: Fields): boolean => {
  const ui = useOpsUi.getState()
  // An Undo that waits where the task stands, whether that is on the screen now or not.
  const { last, touched } = usePlanSaid.getState()
  const undo = [last, ...Object.values(touched)].some((s) => !!s?.undo)
  return !ALONE.has(window.location.pathname) || fields.any() || undo || standsOpen(document) || wordsKept() || !!ui.toast
    || holdsUnsent({ book: useComposing.getState().book, reads: reading.files, drafts: useDrafts.getState().drafts.length, picked: ui.turnProfile })
}

export function NewBuild() {
  const { data: h } = useRpc<Health>('health', undefined, 5000)
  const build = buildKey(h?.build)
  const stale = hearBuild(h?.build)
  const [say, setSay] = useState(false)
  // From the page's first moment, whatever runs: what he did before the newer build came counts too.
  const fields = useRef(new Fields())
  useEffect(() => {
    const f = fields.current
    const met = (e: Event) => { const x = fieldOf(e); if (x) f.met(x) }
    const put = (e: Event) => { const x = fieldOf(e); if (x) f.put(x) }
    const on = [['focusin', met], ['pointerdown', met], ['keydown', met], ['input', put], ['change', put]] as const
    for (const [e, run] of on) window.addEventListener(e, run, { capture: true, passive: true })
    return () => { for (const [e, run] of on) window.removeEventListener(e, run, { capture: true }) }
  }, [])
  const { pathname } = useLocation()
  useEffect(() => { fields.current.clear() }, [pathname])
  useEffect(() => {
    if (!stale || !build) return
    let last = Date.now()
    const touched = () => { last = Date.now() }
    const on = ['keydown', 'pointerdown', 'pointermove', 'wheel', 'touchmove'] as const
    for (const e of on) window.addEventListener(e, touched, { capture: true, passive: true })
    const step = () => {
      const s = staleStep({ stale, loses: loses(fields.current), stillMs: Date.now() - last, build, tried: sessionStorage.getItem(TRIED) })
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
