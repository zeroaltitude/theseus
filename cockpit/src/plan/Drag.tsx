// The hand that moves a task (GitHub issue 157), on Work and on Ops: a mouse, a pen or a finger, one path (pointer events).
// What a drop there does is `drag.ts`'s; this finds what is under the pointer, says it while he holds the task, and sends
// that one act. What was shown last is what is sent: the lists stand still while a task is held (`useStill`), and the
// daemon refuses a task that has changed since.
//
// The page marks its places: `data-line` (a task's line, by its record), `data-into` (a project, a milestone's heading, the
// Inbox), and `data-ordered` on a list that is drawn in his order. A mouse takes the line itself after a few pixels; a
// finger takes the grip at its end (`Grip`), so that one that rests on a line while he reads, or scrolls the page, moves
// nothing. Escape, a second finger, a window left: he holds nothing any more, and all is as it was.
import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { create } from 'zustand'
import { FolderKanban, GripVertical, Inbox, Milestone } from 'lucide-react'
import type { PlanAct, TaskRecord } from '@protocol'
import { canTake, dropOn, heldWords, offered, partOf, sameWay, stepAct, type Step, type Drop, type His, type Offered, type Spot } from './drag'
import { usePlan } from './usePlan'

/** A mouse is moving a line, not pressing it, from here on. */
const TAKES_PX = 6
const STEPS: Readonly<Record<string, Step | undefined>> = { ArrowUp: 'earlier', ArrowDown: 'later', Home: 'first' }
/** How near an edge of its list the pointer makes it scroll. */
const EDGE_PX = 54

interface Held { on: boolean; ids: ReadonlySet<string> }
const useHeld = create<Held>(() => ({ on: false, ids: new Set<string>() }))
export const useHolding = (): boolean => useHeld((s) => s.on)

/** `v` as it was when a task was taken, for as long as it is held: nothing moves away under the pointer. */
export function useStill<T>(v: T): T {
  const on = useHeld((s) => s.on)
  const [still, setStill] = useState(v)
  if (!on && still !== v) setStill(v)
  return on ? still : v
}

/** The records a drop is decided by, by their id. */
const Known = createContext<ReadonlyMap<string, TaskRecord> | null>(null)
export const useKnown = (): ReadonlyMap<string, TaskRecord> | null => useContext(Known)

interface Shown { x: number; y: number; touch: boolean; title: string; drop: Drop | null }

const DROP_ATTR = 'data-drop'
const scrollerOf = (el: Element | null): HTMLElement | null => { for (let at = el; at; at = at.parentElement) if (at instanceof HTMLElement && at.scrollHeight > at.clientHeight + 1 && /auto|scroll/.test(getComputedStyle(at).overflowY)) return at; return null }

/** What is under the pointer, as the page marks it: the spot, and the element that shows it. */
function spotAt(x: number, y: number): { spot: Spot; el: Element } | null {
  const el = document.elementFromPoint(x, y)?.closest('[data-line], [data-into]')
  if (!el) return null
  const into = el.getAttribute('data-into')
  if (into) return { el, spot: { kind: 'into', id: into } }
  const r = el.getBoundingClientRect()
  return { el, spot: { kind: partOf(y, r.top, r.height, !!el.closest('[data-ordered]')), id: el.getAttribute('data-line')! } }
}

export function DragPlan({ records, his, next, projects, looked, open, beside, chosen, onDone, children }: {
  records: readonly TaskRecord[]; /** which of them the daemon counts as his */ his: His; /** its order of what is open */ next: readonly string[]; /** the task he has opened himself: what the keys move where no line has the focus */ open?: string; /** the one open beside it: what they move while the focus is there */ beside?: string; projects: readonly { id: string; title: string; state: string }[]
  /** the project that is looked at: its milestones are offered too */ looked: string | null
  /** several chosen go together when one of them is taken */ chosen?: ReadonlySet<string>; onDone?: () => void; children: ReactNode
}) {
  const { act, past, busy } = usePlan()
  const by = useMemo(() => new Map(records.map((r) => [r.id, r])), [records])
  const [shown, setShown] = useState<Shown | null>(null)
  const [tray, setTray] = useState<Offered[]>([])
  const live = useRef({ by, his, projects, looked, chosen, past, busy, act, onDone })
  useEffect(() => { live.current = { by, his, projects, looked, chosen, past, busy, act, onDone } })
  const box = useRef<HTMLDivElement>(null)

  // Alt with the arrows and Home: one place up or down among those beside it, or to their head.
  const step = useStep()
  const keyed = useRef({ by, his, next, open, beside, step })
  useEffect(() => { keyed.current = { by, his, next, open, beside, step } })
  useEffect(() => {
    const on = (e: KeyboardEvent) => {
      const how = e.altKey && !e.metaKey && !e.ctrlKey && !e.shiftKey ? STEPS[e.key] : undefined
      const el = e.target as HTMLElement
      if (!how || e.defaultPrevented || useHeld.getState().on || el.closest('input, textarea, select, [contenteditable="true"], [role="dialog"], [data-drawer]')) return
      const k = keyed.current
      const id = keysOn(el, k)
      const r = id ? k.by.get(id) : undefined
      const a = canTake(r, k.his) && stepAct(r, how, k.by, k.next, k.his)
      if (a) { e.preventDefault(); k.step(a) }
    }
    window.addEventListener('keydown', on)
    return () => window.removeEventListener('keydown', on)
  }, [])

  useEffect(() => {
    const at = box.current
    if (!at) return
    let press: { id: string; x: number; y: number; touch: boolean; pointer: number } | null = null
    let held: TaskRecord[] | null = null
    /** The pointer of a drag that was given up and is still down. */
    let pressed = 0
    let where = { x: 0, y: 0 }
    let last: { el: Element; mark: string } | null = null
    let drop: Drop | null = null
    let frame = 0

    const mark = (el: Element | null, how: string) => {
      if (last && (last.el !== el || last.mark !== how)) last.el.removeAttribute(DROP_ATTR)
      if (el) el.setAttribute(DROP_ATTR, how)
      last = el ? { el, mark: how } : null
    }
    const look = () => {
      if (!held || !press) return
      const s = spotAt(where.x, where.y)
      const next = s && dropOn(held, s.spot, live.current.by, live.current.his)
      drop = next
      mark(s && next && ('act' in next || next.no) ? s.el : null, next && 'act' in next ? s!.spot.kind : 'no')
      setShown({ ...where, touch: press.touch, title: heldWords(held), drop: next })
    }
    const scroll = () => {
      frame = requestAnimationFrame(scroll)
      const list = scrollerOf(document.elementFromPoint(where.x, where.y))
      if (!list) return
      const r = list.getBoundingClientRect()
      const by_ = where.y < r.top + EDGE_PX ? -(r.top + EDGE_PX - where.y) : where.y > r.bottom - EDGE_PX ? where.y - (r.bottom - EDGE_PX) : 0
      if (!by_) return
      const was = list.scrollTop
      list.scrollTop += Math.max(-16, Math.min(16, by_ / 3))
      if (list.scrollTop !== was) look()
    }
    const take = () => {
      if (!press) return
      const { by: records, his: own, chosen: set, projects: all, looked: project } = live.current
      const one = records.get(press.id)
      if (!canTake(one, own)) { press = null; return }
      // Several go together where the one he takes is among them, and the hand says how many; none where one of them can go no
      // more (it has ended meanwhile, say).
      const all_ = set?.has(one.id) ? [...set].map((id) => records.get(id)) : [one]
      const able = all_.filter((r) => canTake(r, own))
      if (able.length < all_.length) { press = null; return }
      held = able
      window.getSelection()?.removeAllRanges()
      useHeld.setState({ on: true, ids: new Set(held.map((r) => r.id)) })
      document.documentElement.setAttribute('data-holding', '')
      // Where no project is in sight to drop it on, the places come to him.
      const seen = [...at.querySelectorAll('[data-into]')].some((e) => { const r = e.getBoundingClientRect(); return e.getAttribute('data-into') !== 'tsk_inbox' && !e.hasAttribute('data-stone') && r.width > 0 && r.bottom > 0 && r.top < innerHeight && r.right > 0 && r.left < innerWidth })
      setTray(seen ? [] : offered(held, all, records, project, own))
      frame = requestAnimationFrame(scroll)
      look()
    }
    /** Letting go is no press on what lies under it, also where he gave it up before. */
    const quiet = () => {
      const no = (c: Event) => { c.preventDefault(); c.stopPropagation() }
      window.addEventListener('click', no, { capture: true, once: true })
      setTimeout(() => window.removeEventListener('click', no, { capture: true }), 60)
    }
    const end = () => {
      cancelAnimationFrame(frame)
      mark(null, '')
      press = null; held = null; drop = null
      document.documentElement.removeAttribute('data-holding')
      useHeld.setState({ on: false, ids: new Set() })
      setShown(null); setTray([])
    }
    /** He holds nothing any more, and the pointer that held it is still down: letting that go presses nothing. */
    const giveUp = () => { pressed = press?.pointer ?? 0; end() }
    const down = (e: PointerEvent) => {
      if (held) { giveUp(); return }
      if (press) { press = null; return }
      const el = e.target as Element
      const grip = !!el.closest('.pl-grip')
      if (live.current.past || live.current.busy || (e.pointerType !== 'mouse' && !grip) || e.button !== 0 || e.ctrlKey || e.metaKey || e.shiftKey || el.closest('input, textarea, select, .pl-sheet, .pl-row, .pl-quick, [data-testid="plan-acts"]')) return
      const id = el.closest('[data-line]')?.getAttribute('data-line')
      if (!id || !canTake(live.current.by.get(id), live.current.his)) return
      where = { x: e.clientX, y: e.clientY }
      press = { id, ...where, touch: e.pointerType === 'touch', pointer: e.pointerId }
    }
    const move = (e: PointerEvent) => {
      if (!press || e.pointerId !== press.pointer) return
      // A mouse whose button was let go where this page did not see it holds nothing.
      if (e.pointerType === 'mouse' && !(e.buttons & 1)) { end(); return }
      where = { x: e.clientX, y: e.clientY }
      if (held) { look(); return }
      if (Math.hypot(where.x - press.x, where.y - press.y) > TAKES_PX) take()
    }
    const says = (d: Drop | null) => (d && 'act' in d ? JSON.stringify(d.act) : '')
    const up = (e: PointerEvent) => {
      if (pressed && e.pointerId === pressed) { pressed = 0; quiet() }
      if (!press || e.pointerId !== press.pointer) return
      const was = held
      // What is under it now has to be what he was shown.
      const shown = says(drop)
      if (was) { where = { x: e.clientX, y: e.clientY }; look() }
      const what = says(drop) === shown ? drop : null
      end()
      if (!was) return
      quiet()
      if (what && 'act' in what && !live.current.past && !live.current.busy) void live.current.act(what.act, what.seen).then((r) => { if (r) live.current.onDone?.() })
    }
    const cancel = (e: PointerEvent) => { if (press && e.pointerId === press.pointer) end() }
    const key = (e: KeyboardEvent) => { if (held && e.key === 'Escape') { e.preventDefault(); e.stopImmediatePropagation(); giveUp() } }
    const scrolled = () => { if (held) look() }
    const menu = (e: Event) => { if (press) e.preventDefault() }
    const native = (e: Event) => { if (press) e.preventDefault() }
    const away = () => { if (press) end() }
    at.addEventListener('pointerdown', down)
    at.addEventListener('contextmenu', menu)
    at.addEventListener('dragstart', native)
    window.addEventListener('pointermove', move)
    window.addEventListener('pointerup', up)
    window.addEventListener('pointercancel', cancel)
    window.addEventListener('keydown', key, true)
    window.addEventListener('blur', away)
    at.addEventListener('scroll', scrolled, true)
    return () => {
      if (press) end()
      at.removeEventListener('pointerdown', down)
      at.removeEventListener('contextmenu', menu)
      at.removeEventListener('dragstart', native)
      window.removeEventListener('pointermove', move)
      window.removeEventListener('pointerup', up)
      window.removeEventListener('pointercancel', cancel)
      window.removeEventListener('keydown', key, true)
      window.removeEventListener('blur', away)
      at.removeEventListener('scroll', scrolled, true)
    }
  }, [])

  return (
    <div ref={box} className="contents">
      <Known.Provider value={by}>{children}</Known.Provider>
      {shown && <Hand {...shown} />}
      {tray.length > 0 && (
        <div className="pl-tray" data-testid="plan-tray" role="group" aria-label="Where it can go">
          {tray.map((o) => { const Icon = o.kind === 'inbox' ? Inbox : o.kind === 'project' ? FolderKanban : Milestone; return <span key={o.id} data-into={o.id} data-kind-of={o.kind}><Icon size={14} aria-hidden />{o.title}</span> })}
        </div>
      )}
    </div>
  )
}

/** What he holds, beside the pointer (over the finger, which would cover it), and what letting go here does. */
function Hand({ x, y, touch, title, drop }: Shown) {
  const narrow = touch || innerWidth < 560
  const right = x > innerWidth - 260
  const words = !drop ? 'Hold it over a place' : 'act' in drop ? drop.words : drop.no
  return (
    <div className="pl-hand" data-ok={drop && 'act' in drop ? '' : undefined} data-touch={touch ? '' : undefined} style={{ left: narrow ? Math.max(133, Math.min(x, innerWidth - 133)) : x, top: y, translate: `${narrow ? '-50%' : right ? 'calc(-100% - 14px)' : '14px'} ${touch ? 'calc(-100% - 26px)' : '12px'}` }}>
      <b>{title}</b>
      {words && <span role="status">{words}</span>}
    </div>
  )
}

/** Where a finger takes a line; under a mouse it only shows that the line can be taken. By keyboard the same is Alt with the
 *  arrows, and "Move to…", so it is no stop of its own. */
export const Grip = () => <span className="pl-grip" aria-hidden title="Take it and move it"><GripVertical size={16} /></span>

/** Which task the keys move, by where the focus is: the line it is on, else the open task of the pane it is in; from another
 *  list's line, or a column of other things, none. */
function keysOn(el: HTMLElement, k: { open?: string; beside?: string }): string | undefined {
  const line = el.closest('[data-line]')?.getAttribute('data-line')
  if (line) return line
  if (el.closest('[data-id], .simple-row')) return undefined
  const col = el.closest('[data-col]')?.getAttribute('data-col')
  return col === 'beside' ? k.beside : !col || ['item', 'open', 'details'].includes(col) ? k.open : undefined
}

/** The marks of a task's line: it can be taken, and dropped on. Not where the line was drawn from another reading of the task
 *  than the one a drop is decided by: a moment later the two agree again. */
export function useLine(r: TaskRecord | undefined, /** the records it was drawn from, where they are not the page's own */ drawn?: ReadonlyMap<string, TaskRecord>): { 'data-line'?: string; 'data-held'?: '' } {
  const held = useHeld((s) => !!r && s.ids.has(r.id))
  const known = useContext(Known)
  // Itself, and all it is drawn under: a drop is into these.
  const same = !r || !known || sameWay(r, drawn ?? known, known) && (known.get(r.id)?.version ?? r.version) === r.version
  return useMemo(() => (r && !r.session && same ? { 'data-line': r.id, ...(held ? { 'data-held': '' as const } : {}) } : {}), [r, held, same])
}

/** The act that a key or a button asked for: the same act, the same sentence, the same Undo. */
export function useStep(): (a: { act: PlanAct; seen: readonly TaskRecord[] }) => void {
  const { act, busy, past } = usePlan()
  return useCallback((a) => { if (!busy && !past) void act(a.act, a.seen) }, [act, busy, past])
}
