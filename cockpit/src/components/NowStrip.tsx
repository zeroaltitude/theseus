// "Now": one card for each place he talks in and each task at work (348: as the bars count them). What it is, how long it has
// gone on, the tool calls in flight, its helpers' too, and the newest narrative line about it.
import { useMemo } from 'react'
import { useNavigate } from 'react-router'
import { AnimatePresence, motion } from 'motion/react'
import { Radio, Wrench } from 'lucide-react'
import type { ActionInfo, FleetAtWork } from '@protocol'
import { STANDS, type Row } from '@/lib/fleet'
import { usePush, useRpc } from '@/lib/rpc'
import { useTick } from '@/lib/hooks'
import { ms, usd } from '@/lib/format'
import { partTone, toneHex } from '@/lib/taxonomy'
import { LiveDot } from './ui'

export function NowStrip({ atWork, rows }: { atWork: readonly FleetAtWork[]; rows: readonly Row[] }) {
  const nav = useNavigate()
  const now = useTick(500)
  const { data: al } = useRpc<{ actions: ActionInfo[] }>('action.list', { n: 200 }, atWork.length ? 1000 : 5000)
  const narrative = usePush((s) => s.narrative)
  const lastLine = useMemo(() => {
    const m = new Map<string, (typeof narrative)[number]>()
    for (const l of narrative) if (l.session_id) m.set(l.session_id, l)
    return m
  }, [narrative])
  if (!atWork.length) return null
  return (
    <div className="grid grid-cols-1 gap-3 md:grid-cols-2 2xl:grid-cols-3">
      <AnimatePresence initial={false}>
        {atWork.map((w) => {
          const row = rows.find((r) => r.key === w.key)
          const its = [w.open, ...(row?.hands ?? []).map((h) => h.session)]
          const flying = (al?.actions ?? []).filter((a) => its.includes(a.session_id) && !a.settled_at_ms)
          const reserved = flying.reduce((a, x) => a + x.reserved_usd, 0)
          const line = its.flatMap((s) => lastLine.get(s) ?? []).sort((a, b) => b.seq - a.seq)[0]
          const task = w.key.startsWith('work:')
          return (
            <motion.button key={w.key} layout onClick={() => nav(`/session/${w.open}`)}
              initial={{ opacity: 0, y: -10, scale: 0.98 }} animate={{ opacity: 1, y: 0, scale: 1 }} exit={{ opacity: 0, scale: 0.96 }}
              className="panel relative overflow-hidden px-4 py-3 text-left ring-1 ring-live/30">
              <div className="live-sweep absolute inset-x-0 top-0 h-0.5" />
              <div className="flex items-center gap-2">
                <LiveDot tone="live" size={7} />
                <span className="text-[10px] font-semibold uppercase tracking-wider text-live">{task ? (row?.state === 'waiting' ? STANDS.waiting : STANDS.working)[0] : STANDS.talking[0]}</span>
                <span className="min-w-0 flex-1 truncate text-[13px] font-medium text-ink" title={w.name}>{w.name} <span className="text-[11px] font-normal text-ink-faint">{[task ? 'task' : 'place', task && row?.line].filter(Boolean).join(' · ')}</span></span>
                <span className="num text-[13px] font-semibold text-live">{ms(now - w.since_ms)}</span>
              </div>
              <div className="num mt-1 flex gap-3 text-[11px] text-ink-faint">
                {row && <><span>{row.turns} turn{row.turns === 1 ? '' : 's'}</span><span>spent {usd(row.usd)}</span></>}
                {reserved > 0 && <span className="text-wait">reserved {usd(reserved)}</span>}
              </div>
              {flying.length > 0 && (
                <div className="mt-2 flex flex-wrap gap-1.5">
                  {flying.map((a) => (
                    <span key={a.correlation_id} className="num inline-flex items-center gap-1 rounded-md bg-tool/10 px-1.5 py-0.5 text-[11px] text-tool ring-1 ring-tool/30">
                      <Wrench size={10} /> {a.tool} <span className="text-ink-faint">{a.state} · {ms(now - a.planned_at_ms)}</span>
                    </span>
                  ))}
                </div>
              )}
              {line && (
                <div className="mt-2 flex items-start gap-1.5 text-[12px]">
                  <Radio size={12} className="mt-0.5 shrink-0" style={{ color: toneHex[partTone[line.part] ?? 'idle'] }} />
                  <span className="text-ink-dim">{line.text}</span>
                </div>
              )}
            </motion.button>
          )
        })}
      </AnimatePresence>
    </div>
  )
}
