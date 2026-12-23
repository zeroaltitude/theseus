// The arrangement the frame is in now: `Shell.tsx` measures its own box and keeps the answer here, for the few things
// that need it in code (how many things may be open, a column's kept widths). What only looks different reads
// `data-arr` in `frame.css` instead.
import { useLayoutEffect, type RefObject } from 'react'
import { create } from 'zustand'
import { arrangementOf, type Layout } from './arrange'

export const useFrame = create<Layout>(() => ({ arr: 'compact', more: false }))

/** Measure `ref`'s box before the first paint and whenever it changes, and say its arrangement on it. */
export function useMeasuredFrame(ref: RefObject<HTMLElement | null>) {
  useLayoutEffect(() => {
    const el = ref.current
    if (!el) return
    const read = (w: number, h: number) => {
      if (!w || !h) return
      const l = arrangementOf(w, h)
      el.dataset.arr = l.arr
      if (l.more) el.dataset.more = ''
      else delete el.dataset.more
      const was = useFrame.getState()
      if (was.arr !== l.arr || was.more !== l.more) useFrame.setState(l)
    }
    read(el.clientWidth, el.clientHeight)
    const seen = new ResizeObserver(([e]) => read(e.contentRect.width, e.contentRect.height))
    seen.observe(el)
    return () => seen.disconnect()
  }, [ref])
}
