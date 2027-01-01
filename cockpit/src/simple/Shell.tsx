// The simple pages' frame: one bar across the top (the Theseus mark, the seven sections, the creative takes, the look)
// and the page under it. It is the cockpit's front door: `/` is Ops here, and the Ship and its pages are one link
// away under "Creative takes", in the brass frame they have always had (`components/Shell.tsx`).
//
// While it is on screen <html> wears `simple` (`simple.css`), so everything drawn inside it, and every popover and
// sheet drawn at the end of <body>, takes the plain look. It shows the present only: the time machine lives in the
// Ship's frame, so arriving here returns to now.
import { Suspense, useEffect, useLayoutEffect, useRef } from 'react'
import { Link, NavLink, Outlet } from 'react-router'
import { Activity, Brain, FlaskConical, FolderKanban, ListChecks, Moon, Sailboat, ScrollText, SlidersHorizontal, Sun, SunMoon } from 'lucide-react'
import type { ConfirmListResult, TaskListResult } from '@protocol'
import { useConn, useRpc } from '@/lib/rpc'
import { useMode, type ModeChoice } from '@/lib/mode'
import { nextChoice } from '@/lib/daylight'
import { useAsOf } from '@/lib/timemachine'
import { waitingIds } from '@/ops/waits'
import { Coin } from '@/components/brass'
import { LiveDot } from '@/components/ui'
import { NewBuild } from './NewBuild'
import { useMeasuredFrame } from './frame/useFrame'
import './simple.css'
import './frame/frame.css'

/** The seven sections, in the order an operator reaches for them; `brief` is the name under a phone's icon. */
const SECTIONS = [
  { to: '/', label: 'Ops', brief: 'Ops', icon: ListChecks, end: true },
  { to: '/log', label: 'Log', brief: 'Log', icon: ScrollText, end: false },
  { to: '/work', label: 'Work', brief: 'Work', icon: FolderKanban, end: false },
  { to: '/telemetry', label: 'Telemetry', brief: 'Telemetry', icon: Activity, end: false },
  { to: '/config', label: 'Configuration', brief: 'Config', icon: SlidersHorizontal, end: false },
  { to: '/memories', label: 'Memories', brief: 'Memories', icon: Brain, end: false },
  { to: '/bench', label: 'Benchmarks', brief: 'Bench', icon: FlaskConical, end: false },
] as const

const LINK_WORDS: Record<string, string> = { open: 'connected to Theseus', connecting: 'connecting to Theseus…', closed: 'not connected to Theseus' }

export function SimpleShell() {
  useLayoutEffect(() => {
    const html = document.documentElement
    html.classList.add('simple')
    return () => html.classList.remove('simple')
  }, [])
  // These pages show the present: a moment left set on the Ship's time machine would show them the past unmarked.
  useEffect(() => { useAsOf.getState().set(null) }, [])
  const status = useConn((s) => s.status)
  // What waits on the owner, on every page: the Ops link carries the count, which is that of the lists on Ops and on Work.
  const { data: cl } = useRpc<ConfirmListResult>('confirm.list', undefined, 2000)
  const { data: tl } = useRpc<TaskListResult>('task.list', { needs: true, bare: true }, 3000)
  const waiting = waitingIds(tl?.needs, cl?.confirms ?? []).length
  const frame = useRef<HTMLDivElement>(null)
  useMeasuredFrame(frame)
  return (
    <div ref={frame} className="simple-page sf-frame">
      <header className="simple-bar sf-bar">
        <Link to="/" title="Theseus: back to the start" className="flex shrink-0 items-center gap-2.5">
          <Coin size={32} />
          <span className="simple-wordmark sf-roomy">THESEUS</span>
        </Link>
        <nav aria-label="Sections" className="sf-nav">
          {SECTIONS.map(({ to, label, brief, icon: Icon, end }) => (
            <NavLink key={to} to={to} end={end} aria-label={to === '/' && waiting > 0 ? `${label}, ${waiting} ${waiting === 1 ? 'thing waits' : 'things wait'} for you` : label} className="simple-nav-link shrink-0">
              <Icon size={15} aria-hidden />
              <span className="sf-label">{label}</span><span className="sf-brief" aria-hidden>{brief}</span>
              {to === '/' && waiting > 0 && (
                <span className="sf-badge num grid h-[18px] min-w-[18px] place-items-center rounded-full bg-wait/20 px-1 text-[11px] font-semibold text-wait" title={`${waiting} ${waiting === 1 ? 'thing waits' : 'things wait'} for you`}>{waiting}</span>
              )}
            </NavLink>
          ))}
        </nav>
        <div className="ml-auto flex shrink-0 items-center gap-3">
          <NewBuild />
          <span className="simple-eyebrow sf-wideonly">Creative takes</span>
          <Link to="/ship" className="simple-chip" title="The Ship: the cockpit as a sea chart, with every instrument page behind it">
            <Sailboat size={14} aria-hidden /> <span className="sf-notphone">The Ship</span>
          </Link>
          <span className="flex items-center" title={LINK_WORDS[status] ?? status} role="status" aria-label={LINK_WORDS[status] ?? status}>
            <LiveDot tone={status === 'open' ? 'ok' : status === 'connecting' ? 'wait' : 'fault'} pulse={status !== 'open'} size={8} />
          </span>
          <LookToggle />
        </div>
      </header>
      <main className="sf-main">
        <Suspense fallback={<div className="p-8 text-[13px] text-ink-faint">Loading…</div>}>
          <Outlet />
        </Suspense>
      </main>
    </div>
  )
}

const LOOK: Record<ModeChoice, { Icon: typeof Sun; name: string }> = {
  light: { Icon: Sun, name: 'Light' },
  dark: { Icon: Moon, name: 'Dark' },
  system: { Icon: SunMoon, name: 'Follow the system' },
}

/** Light, dark, or the system's (`lib/mode.ts`): one button that steps through them; the choice is kept in this browser. */
function LookToggle() {
  const choice = useMode((s) => s.choice)
  const setChoice = useMode((s) => s.setChoice)
  const now = LOOK[choice]
  const next = LOOK[nextChoice(choice)]
  return (
    <button type="button" onClick={() => setChoice(nextChoice(choice))} aria-label={`The look: ${now.name}. Press for ${next.name.toLowerCase()}.`}
      title={`The look: ${now.name}. Press for ${next.name.toLowerCase()}.`}
      className="grid h-8 w-8 place-items-center rounded-lg text-ink-faint transition-colors hover:bg-white/[0.06] hover:text-ink">
      <now.Icon size={16} aria-hidden />
    </button>
  )
}
