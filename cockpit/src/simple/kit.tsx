// The simple pages' few shared pieces: a page's heading, its tabs (kept in the address), and a stat.
// Cards are the cockpit's own `Panel` (`components/ui.tsx`), which carries the "?" of every pane.
import type { ReactNode } from 'react'
import { useSearchParams } from 'react-router'
import { cn } from '@/lib/format'

/** A page: its name, one sentence of what it is for, the few numbers that say how things stand, and its own controls at
 *  the right. It takes the width it is given; the margins grow a little with the screen (`frame/frame.css`). */
export function Page({ title, sub, stats, actions, children, fill, level }: { title: string; sub: string; /** `Stat`s, beside the name */ stats?: ReactNode; actions?: ReactNode; children: ReactNode; /** the page fills the window and scrolls inside itself */ fill?: boolean; /** on a phone, the step of the page's path in sight: past the first, the heading makes room */ level?: string }) {
  return (
    <div className={cn('sf-page', fill && 'sf-page-fill')} data-level={level}>
      <div className="sf-head">
        <div className="sf-head-t">
          <h1 className="simple-h1">{title}</h1>
          <p className="simple-sub">{sub}</p>
        </div>
        {stats && <div className="sf-stats">{stats}</div>}
        {actions && <div className="sf-acts">{actions}</div>}
      </div>
      {children}
    </div>
  )
}

export interface TabDef<T extends string> { id: T; label: string; hint?: string }

/** The tab a page is on, kept in the address as `?v=`, so a link reopens it. The first tab has no query. */
export function useTab<T extends string>(tabs: readonly TabDef<T>[]): [T, (t: T) => void] {
  const [params, setParams] = useSearchParams()
  const asked = params.get('v')
  const tab = tabs.find((t) => t.id === asked)?.id ?? tabs[0].id
  // A change of tab starts that tab clean: the last tab's own query does not follow it.
  const set = (t: T) => setParams(t === tabs[0].id ? {} : { v: t })
  return [tab, set]
}

export function Tabs<T extends string>({ tabs, value, onChange, label }: { tabs: readonly TabDef<T>[]; value: T; onChange: (t: T) => void; label: string }) {
  return (
    <div role="tablist" aria-label={label} className="sf-tabs flex flex-wrap items-center gap-1">
      {tabs.map((t) => (
        <button key={t.id} type="button" role="tab" aria-selected={t.id === value} title={t.hint} onClick={() => onChange(t.id)} className="simple-tab">{t.label}</button>
      ))}
    </div>
  )
}

/** One number that says where things stand; a button when it leads somewhere. */
export function Stat({ n, label, tone, onClick, title }: { n: ReactNode; label: string; tone?: 'wait' | 'live' | 'ok' | 'fault' | 'money'; onClick?: () => void; title?: string }) {
  const body = (
    <>
      <span className="simple-stat-n" style={tone ? { color: `var(--color-${tone})` } : undefined}>{n}</span>
      <span className="simple-stat-l">{label}</span>
    </>
  )
  return onClick
    ? <button type="button" onClick={onClick} title={title} className="simple-stat">{body}</button>
    : <div title={title} className="simple-stat">{body}</div>
}
