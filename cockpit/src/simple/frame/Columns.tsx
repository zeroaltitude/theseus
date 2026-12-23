// A page's columns (GitHub issue 158). `Columns` is the grid, whose template is the page's own in `frame.css`; `Col` is
// one column. A column with `grip` can be dragged by its right edge, or moved with the arrow keys while the edge has
// focus (Home puts it back), and keeps its width in this browser, one width for each arrangement. Any column can take
// the whole width: its button, or `z` for the column the pointer or the focus is in; `z` again or Escape gives it back.
import { createContext, useContext, useEffect, useLayoutEffect, useImperativeHandle, useMemo, useRef, useState, type CSSProperties, type ReactNode, type Ref } from 'react'
import { Maximize2, Minimize2 } from 'lucide-react'
import { cn } from '@/lib/format'
import { clampWidth, parseWidths, widthsKey } from './arrange'
import { useFrame } from './useFrame'

interface Ctx {
  full: string | null
  setFull: (id: string | null) => void
  near: (id: string) => void
  /** A column left the page: it can fill it no more. */
  gone: (id: string) => void
  width: (id: string) => number | undefined
  /** Draw a width while it is dragged; `keep` writes it. Undefined puts the page's own back. */
  size: (id: string, px: number | undefined, keep: boolean) => void
  row: () => number
}
const Row = createContext<Ctx | null>(null)

const typing = (t: EventTarget | null) => t instanceof HTMLElement && (t.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(t.tagName))

/** What a page may ask of its columns: which one fills the page, and to give it back. */
export interface ColumnsHandle { full: string | null; restore: () => void }

export function Columns({ page, className, children, level, handle, onFull }: { handle?: Ref<ColumnsHandle>; /** a column took the whole width, or gave it back */ onFull?: (id: string | null) => void; page: string; className?: string; children: ReactNode; /** on a phone, which step of the path is shown: a column's id */ level?: string }) {
  const arr = useFrame((s) => s.arr)
  const key = widthsKey(page, arr)
  const [full, setFull] = useState<string | null>(null)
  const [kept, setKept] = useState<{ key: string; w: Record<string, number> }>({ key: '', w: {} })
  const grid = useRef<HTMLDivElement>(null)
  const near = useRef<string | null>(null)
  const filled = useRef(full)
  useEffect(() => { filled.current = full }, [full])
  if (kept.key !== key) {
    let raw: string | null = null
    try { raw = localStorage.getItem(key) } catch { /* the page's own widths */ }
    setKept({ key, w: parseWidths(raw) })
  }
  const widths = kept.w
  useImperativeHandle(handle, () => ({ full, restore: () => setFull(null) }), [full])
  const told = useRef(onFull)
  useEffect(() => { told.current = onFull }, [onFull])
  useEffect(() => { told.current?.(full) }, [full])
  // A phone shows one column always; nothing is left filling the page when the window becomes one.
  useLayoutEffect(() => { if (arr === 'phone') setFull(null) }, [arr])
  useEffect(() => {
    const on = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.metaKey || e.ctrlKey || e.altKey || typing(e.target) || document.querySelector('[role="dialog"], [data-drawer]')) return
      if (e.key === 'z' && near.current) setFull((f) => (f ? null : near.current))
      else if (e.key === 'Escape' && filled.current) { e.preventDefault(); setFull(null) }
    }
    window.addEventListener('keydown', on)
    return () => window.removeEventListener('keydown', on)
  }, [])
  const ctx = useMemo<Ctx>(() => ({
    full, setFull,
    near: (id) => { near.current = id },
    gone: (id) => { if (near.current === id) near.current = null; setFull((f) => (f === id ? null : f)) },
    width: (id) => widths[id],
    size: (id, px, keep) => {
      if (px === undefined) grid.current?.style.removeProperty(`--w-${id}`)
      else grid.current?.style.setProperty(`--w-${id}`, `${px}px`)
      if (!keep) return
      const w = { ...widths }
      if (px === undefined) delete w[id]
      else w[id] = px
      setKept({ key, w })
      try { if (Object.keys(w).length) localStorage.setItem(key, JSON.stringify(w)); else localStorage.removeItem(key) } catch { /* it holds while the page is open */ }
    },
    row: () => grid.current?.clientWidth ?? 0,
  }), [full, widths, key])
  const style = Object.fromEntries(Object.entries(widths).map(([k, v]) => [`--w-${k}`, `${v}px`])) as CSSProperties
  return (
    <Row.Provider value={ctx}>
      <div ref={grid} className={cn('sf-cols', className)} data-page={page} data-level={level} data-full={full ?? undefined} style={style}>{children}</div>
    </Row.Provider>
  )
}

export function Col({ id, name, grip, className, children }: { id: string; /** what the column holds, for a reader and its edge */ name: string; grip?: boolean; className?: string; children: ReactNode }) {
  const c = useContext(Row)!
  const { gone } = c
  const left = useRef(gone)
  useEffect(() => { left.current = gone }, [gone])
  useEffect(() => () => left.current(id), [id])
  return (
    <section aria-label={name} data-col={id} data-isfull={c.full === id ? '' : undefined} className={cn('sf-col', className)} onPointerEnter={() => c.near(id)} onFocusCapture={() => c.near(id)}>
      {children}
      {grip && c.full === null && <Grip id={id} name={name} />}
    </section>
  )
}

/** The edge that sizes a column. */
function Grip({ id, name }: { id: string; name: string }) {
  const c = useContext(Row)!
  const at = useRef<{ x: number; w: number; now: number } | null>(null)
  const [held, setHeld] = useState(false)
  const now = c.width(id)
  const from = (el: HTMLElement) => el.parentElement!.getBoundingClientRect().width
  const end = () => { if (at.current) c.size(id, at.current.now, true); at.current = null; setHeld(false) }
  return (
    <div role="separator" aria-orientation="vertical" aria-label={`The width of ${name.toLowerCase()}`} aria-valuenow={now ?? 0} aria-valuetext={now ? `${now} pixels` : 'as the page sets it'} tabIndex={0}
      title="Drag to change this column’s width; double-click puts it back" className="sf-grip" data-held={held ? '' : undefined}
      onPointerDown={(e) => { if (e.button !== 0) return; e.currentTarget.setPointerCapture(e.pointerId); const w = from(e.currentTarget); at.current = { x: e.clientX, w, now: Math.round(w) }; setHeld(true) }}
      onPointerMove={(e) => { const a = at.current; if (!a) return; a.now = clampWidth(a.w + e.clientX - a.x, c.row()); c.size(id, a.now, false) }}
      onPointerUp={end} onPointerCancel={end} onLostPointerCapture={end}
      onDoubleClick={() => c.size(id, undefined, true)}
      onKeyDown={(e) => {
        const by = e.key === 'ArrowLeft' ? -24 : e.key === 'ArrowRight' ? 24 : 0
        if (by) { e.preventDefault(); c.size(id, clampWidth((now ?? from(e.currentTarget)) + by, c.row()), true) }
        else if (e.key === 'Home') { e.preventDefault(); c.size(id, undefined, true) }
      }} />
  )
}

/** The button that gives a column the whole width, and gives it back. */
export function FullWidth({ id }: { id: string }) {
  const c = useContext(Row)!
  const on = c.full === id
  const say = on ? 'Back to all the columns (z or Escape)' : 'Give this column the whole width (z)'
  const Icon = on ? Minimize2 : Maximize2
  return <button type="button" className="sf-icon sf-notphone" aria-pressed={on} aria-label={say} title={say} onClick={() => c.setFull(on ? null : id)}><Icon size={14} aria-hidden /></button>
}
