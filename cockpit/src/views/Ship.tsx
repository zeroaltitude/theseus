// The Ship (theseus-logs; made legible, theseus-hnof; one ship, 344): the cockpit's hero view. One agent over one graph, on
// screen: Theseus is the ship, her benches the newest turns of every place, every tool call an oar of its turn with its
// result at the blade. A task is a boat, a place a port, a change to himself a plank. Every shape says what it is in plain
// words (its nameplate, its hover card, the key, the tour); the watch answers the operator's questions; the depth gauge says
// how deep the camera reads. Everything shown is the daemon's own data, and moves only when it happens.
import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { useSearchParams } from 'react-router'
import { Anchor, Crosshair, HelpCircle, Maximize, Search, Volume2, VolumeX, Waves } from 'lucide-react'
import { ShipEngine, type Hit } from '@/ship/engine'
import { LabelLayer } from '@/ship/labels'
import { Minimap, type MinimapHandle } from '@/ship/Minimap'
import { EngineTelegraph, Nixie, SeaGauge } from '@/ship/instruments'
import { engineReading } from '@/ship/telegraph'
import { seaHeight, seaTarget, seaWord } from '@/ship/sea'
import { useShipSound } from '@/ship/useShipSound'
import '@/ship/ship.css'
import { useShipLive, useShipSynthetic, type ShipData } from '@/ship/useShipData'
import type { Span } from '@/ship/benches'
import type { ShipModel } from '@/ship/model'
import { Crew, ShipList, ShipPanel, VesselCard } from '@/ship/ShipCards'
import { HoverCard } from '@/ship/HoverCard'
import { Key } from '@/ship/Key'
import type { KeyLine } from '@/ship/keyset'
import { Tour } from '@/ship/Tour'
import { COCKPIT_VERSION, SEEN_KEY, TOUR_KEY, tourPlan, type TourPlan } from '@/ship/news'
import { DepthGauge } from '@/ship/Depth'
import { WatchDock } from '@/ship/WatchDock'
import { DEPTH_KEY, parseDepth } from '@/lib/prefs'
import { usePref } from '@/lib/usePref'
import { Coins } from '@/ship/Coins'
import { depthOf, type Depth } from '@/ship/words'
import { ShipBoundary, ShipFallback } from '@/ship/NoWebGL'
import { Watch, type WatchFocus, type WatchTarget } from '@/ship/Watch'
import { hasWebGL, NO_WEBGL, tryBuild } from '@/ship/webgl'
import { CallInspector } from '@/components/CallInspector'
import { ModelInspector } from '@/components/ModelInspector'
import { PlankStrip } from '@/components/brass'
import { useCalm } from '@/lib/calm'
import { SonarRing } from '@/ship/Sonar'
import { useConn } from '@/lib/rpc'
import { useWorld } from '@/lib/world'
import { cn, stamp } from '@/lib/format'

// The synthetic fleet is for measuring, in dev and bench builds only (never in a production build).
const SYNTH = (import.meta.env.DEV || import.meta.env.MODE === 'bench') && new URLSearchParams(window.location.search).has('synthetic')

// Probed once a page: WebGL turned off comes back only with a browser restart, and a context that fails later is
// caught where the engine is built.
let webgl: boolean | undefined
const canDraw = () => (webgl ??= hasWebGL(() => document.createElement('canvas')))

export default function ShipRoute() {
  // Without WebGL (hardware acceleration off) the Ship can't draw: its place says why and how to fix it, and the rest
  // of the cockpit works (theseus-9k53). The probe runs before the Ship reads anything.
  const [failed, setFailed] = useState<string | null>(() => (canDraw() ? null : NO_WEBGL))
  if (failed !== null) return <ShipFallback reason={failed} />
  return <ShipBoundary>{SYNTH ? <ShipSynthetic onFail={setFailed} /> : <ShipLive onFail={setFailed} />}</ShipBoundary>
}

type OnFail = (reason: string) => void

function ShipLive({ onFail }: { onFail: OnFail }) {
  const [params] = useSearchParams()
  const world = useWorld()
  // The bench he goes close to is the one the address names, once the deck has told where its nodes are.
  const [near, setNear] = useState<{ session: string; position: number }>()
  const data = useShipLive(near, world, spanOf(params.get('st')))
  const turn = data.deck?.turns.find((t) => t.turn_id === params.get('b'))
  const at = turn?.position
  useEffect(() => { setNear(turn && { session: turn.session_id, position: turn.position }) }, [at]) // eslint-disable-line react-hooks/exhaustive-deps -- a turn's position is its name
  return <ShipView data={data} onFail={onFail} />
}

/** Which boats the chart holds: those out, and those back in the last day (the default) or the last seven. */
const SPANS: { key: Span; word: string; title: string }[] = [
  { key: 'out', word: 'Out now', title: 'The boats that are out: at work, or waiting' },
  { key: 'day', word: 'And back today', title: 'And those that came back in the last 24 hours' },
  { key: 'week', word: 'And this week', title: 'And those that came back in the last seven days' },
]
const spanOf = (st: string | null): Span => (st === 'out' || st === 'week' ? st : 'day')

function ShipSynthetic({ onFail }: { onFail: OnFail }) {
  return <ShipView data={useShipSynthetic()} onFail={onFail} />
}

declare global {
  interface Window { __ship?: { stats: ShipEngine['stats']; lights: number; vessels: number; mountedAt: number } }
}


function ShipView({ data, onFail }: { data: ShipData; onFail: OnFail }) {
  const [params, setParams] = useSearchParams()
  const calm = useCalm((s) => s.calm)
  const setCalm = useCalm((s) => s.setCalm)
  const sound = useShipSound()
  const [root, setRoot] = useState<HTMLDivElement | null>(null)
  const host = useRef<HTMLDivElement>(null)
  const labelsRoot = useRef<HTMLDivElement>(null)
  const minimap = useRef<MinimapHandle>(null)
  const [engine, setEngine] = useState<ShipEngine | null>(null)
  const labels = useRef<LabelLayer | null>(null)
  const [hover, setHover] = useState<{ hit: Hit; x: number; y: number } | null>(null)
  const fitted = useRef(false)
  // What is lit on the chart: a key line kept on (clicked) or rested on, else the watch's plate.
  const [overlay, setOverlay] = useState<WatchFocus | null>(null)
  const [depthSize, setDepthSize] = usePref(DEPTH_KEY, parseDepth)
  const [keyPreview, setKeyPreview] = useState<KeyLine | null>(null)
  const [keyPinned, setKeyPinned] = useState<KeyLine | null>(null)
  const [tour, setTour] = useState(false)
  const [depth, setDepth] = useState<Depth>('fleet')
  const model = data.model
  const span = spanOf(params.get('st'))
  const selId = params.get('s') ?? undefined
  const fly = params.get('fly')
  const setSpan = (f: Span) => setParams((p) => { if (f === 'day') p.delete('st'); else p.set('st', f); return p }, { replace: true })
  const sel = model && selId ? model.byId.get(selId) ?? -1 : -1
  const hlId = params.get('n') ?? undefined
  const benchId = params.get('b') ?? undefined
  const bench = model && sel >= 0 && benchId ? model.vessels[sel].benches.find((b) => model.benches[b].turnId === benchId) ?? -1 : -1
  const bench_ = bench >= 0 && model ? model.benches[bench] : undefined
  const inspector = !!params.get('call') || !!params.get('msg')
  // A turn's or a call's own session, which hers is not.
  const session = bench_?.session ?? (sel > 0 ? model?.vessels[sel].id : undefined)
  const benchMode = params.has('bench')
  const pin = Number(params.get('scale')) || undefined
  // In Live mode the sea rolls, always; `?swell=0` stills it for one page (screenshots, benches), beside `?calm=1`.
  const swell = params.get('swell') !== '0'

  // The engine lives as long as the view.
  useEffect(() => {
    const mountedAt = performance.now()
    // A probe can pass and the renderer's context still fail: then the Ship's place says so too.
    const made = tryBuild(() => new ShipEngine(host.current!, { calm: useCalm.getState().calm, bench: benchMode, scale: pin, swell }))
    if ('failed' in made) { onFail(made.failed); return }
    const e = made.engine
    labels.current = new LabelLayer(labelsRoot.current!)
    setEngine(e)
    window.__ship = { stats: e.stats, lights: 0, vessels: 0, mountedAt }
    if (import.meta.env.DEV || import.meta.env.MODE === 'bench') (window as unknown as { __shipEngine: ShipEngine }).__shipEngine = e
    return () => {
      labels.current?.dispose()
      labels.current = null
      e.dispose()
      setEngine(null)
    }
  }, [benchMode, pin, swell, onFail])

  // The title above, the watch or an open panel at the right, and the instruments below cover the canvas's edges.
  const panel = ['open', 'b', 'plank', 'call', 'msg'].some((k) => params.has(k))
  useEffect(() => {
    const W = window.innerWidth
    engine?.setInsets(W < 768 ? { top: 84, right: 0, bottom: 30, left: 0 } : { top: 140, right: panel ? Math.min(640, W * 0.48) : 310, bottom: 176, left: W < 1280 ? 28 : 262 })
  }, [engine, panel])
  useEffect(() => { engine?.setCalm(calm) }, [engine, calm])
  const lit = keyPinned ?? keyPreview
  useEffect(() => {
    const f = lit ? { vessels: lit.vessels, lights: lit.lights } : overlay ? { vessels: overlay.vessels, lights: overlay.lights } : null
    engine?.setFocus(f)
  }, [engine, lit, overlay, model])

  // The model into the engine and the labels. The first one fits the fleet, or lands on the vessel (and the light)
  // the address names (a deep link).
  useEffect(() => {
    if (!engine || !model) return
    const first = !fitted.current
    const at = first && selId ? model.byId.get(selId) : undefined
    engine.setModel(model, { fit: first && at === undefined })
    if (at !== undefined) engine.flyToVessel(at, false)
    fitted.current = true
    labels.current?.setModel(model)
    if (window.__ship) { window.__ship.lights = model.lights.length; window.__ship.vessels = model.vessels.length }
  }, [engine, model]) // eslint-disable-line react-hooks/exhaustive-deps -- selId matters only for the first model
  // A deep link to a light lands on it once the graph is read (the first model may not have the nodes yet).
  const landed = useRef(false)
  useEffect(() => {
    if (landed.current || !engine || !model || data.progress < 1 || !hlId) return
    const li = model.lightById.get(hlId)
    if (li === undefined) return
    landed.current = true
    engine.flyToLight(li)
  }, [engine, model, data.progress, hlId])

  useEffect(() => { engine?.setSelected(sel) }, [engine, sel, model])
  useEffect(() => {
    if (!engine || !model) return
    engine.setHighlight(hlId ? model.lightById.get(hlId) ?? -1 : -1)
  }, [engine, model, hlId])

  // Once the fleet is read: on a browser's first visit the tour, after an update what's new since it last looked
  // (`news.ts`, the owner's C6), each once and skippable; `?notour` opens neither. ? and the Tour button open the tour.
  const [plan, setPlan] = useState<TourPlan>(() => new URLSearchParams(window.location.search).has('notour') ? { kind: 'none' }
    : tourPlan(localStorage.getItem(TOUR_KEY), localStorage.getItem(SEEN_KEY)))
  const ready = !!engine && !!model && data.progress >= 1 && !data.synthetic && model.vessels.length > 0
  const touring = tour || (ready && plan.kind !== 'none')
  const news = !tour && plan.kind === 'news' ? plan.items : undefined
  const closeTour = () => {
    localStorage.setItem(TOUR_KEY, 'done')
    localStorage.setItem(SEEN_KEY, COCKPIT_VERSION)
    setPlan({ kind: 'none' })
    setTour(false)
  }

  const flyTo = (t: WatchTarget) => {
    const m = engine?.model
    if (!engine || !m) return
    const li = t.node ? m.lightById.get(t.node) : undefined
    const vi = t.session ? m.byId.get(t.session) : li !== undefined ? m.lights[li].vessel : undefined
    // A session the chart does not draw opens in the panel.
    if (vi === undefined) { if (t.session) setParams((p) => { for (const k of ['b', 'plank']) p.delete(k); p.set('open', t.session!); return p }, { replace: true }); return }
    setParams((p) => { p.set('s', m.vessels[vi].id); if (t.node && li !== undefined && m.benches[m.lights[li].bench]) p.set('b', m.benches[m.lights[li].bench].turnId); if (t.node && li !== undefined) p.set('n', t.node); else p.delete('n'); return p }, { replace: true })
    if (li !== undefined) engine.flyToLight(li)
    else engine.flyToVessel(vi)
  }

  // Pointer and frame hooks.
  const selRef = useRef(sel)
  const hoverIdx = hover?.hit.kind === 'vessel' ? hover.hit.vessel : -1
  const hoverRef = useRef(hoverIdx)
  const inspectorRef = useRef(inspector)
  useEffect(() => {
    selRef.current = sel
    hoverRef.current = hoverIdx
    inspectorRef.current = inspector
    engine?.requestRender()
  }, [sel, hoverIdx, inspector, engine])
  useEffect(() => {
    if (!engine) return
    engine.setHooks({
      onHover: (hit, x, y) => {
        setHover(hit ? { hit, x, y } : null)
        const m = engine.model
        engine.setHovered(hit?.kind === 'vessel' ? hit.vessel : hit?.kind === 'bench' && m ? m.benches[hit.bench].vessel : -1)
      },
      onClick: (hit) => {
        const m = engine.model
        if (!m) return
        if (!hit) return
        if (hit.kind === 'vessel') {
          const v = m.vessels[hit.vessel]
          setParams((p) => { for (const k of ['n', 'b', 'call', 'msg', 'plank', 'open']) p.delete(k); p.set('s', v.id); if (v.kind === 'task') p.set('open', v.id); return p }, { replace: true })
          engine.flyToVessel(hit.vessel)
        } else if (hit.kind === 'bench') {
          const b = m.benches[hit.bench]
          // One that runs opens its talk, which stays open when the turn ends; he may be writing in it.
          const [k, to] = b.unbooked && b.session ? ['open', b.session] : ['b', b.turnId]
          setParams((p) => { for (const x of ['n', 'b', 'call', 'msg', 'plank', 'open']) p.delete(x); p.set('s', m.vessels[b.vessel].id); p.set(k, to); return p }, { replace: true })
          engine.flyToBench(hit.bench)
        } else if (hit.kind === 'port' || hit.kind === 'plank') {
          const [k, to] = hit.kind === 'port' ? ['open', m.formations[hit.port].port!.session] : ['plank', String(m.planks[hit.plank].id)]
          setParams((p) => { for (const x of ['n', 'b', 'call', 'msg', 'plank', 'open']) p.delete(x); p.set(k, to); return p }, { replace: true })
        } else {
          const l = m.lights[hit.light]
          setParams((p) => {
            p.set('s', l.sessionId)
            p.set('n', l.id)
            p.delete('call'); p.delete('msg'); p.delete('open'); p.delete('plank')
            if (l.turnId) p.set('b', l.turnId)
            if ((l.kind === 'call' || l.kind === 'result') && (l.toolUseId || l.correlationId)) p.set('call', (l.toolUseId ?? l.correlationId)!)
            if (l.kind === 'model') p.set('msg', l.id)
            return p
          }, { replace: true })
        }
      },
      onDouble: (hit) => {
        if (hit?.kind === 'vessel') engine.flyToVessel(hit.vessel)
        else if (hit?.kind === 'bench') engine.flyToBench(hit.bench)
        else if (hit?.kind === 'light') engine.flyToLight(hit.light)
      },
      onFrame: (moved) => {
        labels.current?.update(engine, selRef.current, hoverRef.current)
        if (moved) minimap.current?.draw()
        // The depth gauge: how big the biggest vessel on the screen is. A vessel is on it when any point along its keel
        // is (close in on a long ship's bow, its centre is off the screen; close on an oar, both its ends are), and its
        // size is measured at the keel's point nearest the middle.
        const m = engine.model
        if (!m || !host.current) return
        const W = host.current.clientWidth
        const H = host.current.clientHeight
        let px = 0
        m.vessels.forEach((v, i) => {
          const now = engine.vesselNow(i)
          const hx = Math.cos(now.heading) * v.length * 0.5
          const hz = Math.sin(now.heading) * v.length * 0.5
          let best = Infinity
          let at = 0
          for (let k = 0; k <= 16; k++) {
            const t = k / 16
            const p = engine.project(now.x - hx + 2 * hx * t, 0, now.z - hz + 2 * hz * t)
            if (!p.on || p.x < 0 || p.x > W || p.y < 0 || p.y > H) continue
            const d = Math.hypot(p.x - W / 2, p.y - H / 2)
            if (d < best) { best = d; at = t }
          }
          if (best === Infinity) return
          px = Math.max(px, v.length * engine.pixelsPerUnit(now.x - hx + 2 * hx * at, now.z - hz + 2 * hz * at))
        })
        const d = depthOf(px, inspectorRef.current)
        setDepth((x) => (x === d ? x : d))
      },
    })
  }, [engine, setParams])

  // ?fly= (from the palette, ⌘K): a session or a node, once the deck is read. What the chart does not draw opens in the panel.
  const read = data.progress >= 1
  useEffect(() => {
    if (!fly || !engine || !model || !read) return
    const vi = model.byId.get(fly)
    const li = model.lightById.get(fly)
    setParams((p) => {
      p.delete('fly')
      if (vi === undefined && li === undefined) { if (fly.startsWith('ses_')) p.set('open', fly) }
      else if (vi !== undefined) { p.set('s', model.vessels[vi].id); p.delete('n'); if (vi !== 0 || fly !== model.vessels[0].id) p.set('open', fly) } else { p.set('s', model.lights[li!].sessionId); p.set('n', fly) }
      return p
    }, { replace: true })
    if (vi !== undefined) engine.flyToVessel(vi)
    else if (li !== undefined) engine.flyToLight(li)
  }, [fly, engine, model, read, setParams])

  /** Go to a depth: the fleet; the selected ship (or the biggest near the middle); its turn (the selected, the running,
   *  or the newest); that turn's newest call's inspector. */
  const goDepth = (d: Depth) => {
    const m = engine?.model
    if (!engine || !m) return
    if (d === 'fleet') { engine.fit(); setParams((p) => { p.delete('call'); p.delete('msg'); return p }, { replace: true }); return }
    const vi = sel >= 0 ? sel : m.vessels.reduce((best, v, i) => (best < 0 || v.benches.length > m.vessels[best].benches.length ? i : best), -1)
    if (vi < 0) return
    const v = m.vessels[vi]
    const bi = bench >= 0 ? bench : v.activeBench >= 0 ? v.activeBench : v.benches[v.benches.length - 1] ?? -1
    if (d === 'ship') {
      setParams((p) => { p.set('s', v.id); p.delete('call'); p.delete('msg'); return p }, { replace: true })
      engine.flyToVessel(vi)
      return
    }
    if (bi < 0) return
    const b = m.benches[bi]
    if (d === 'turn') {
      setParams((p) => { p.set('s', v.id); p.set('b', b.turnId); p.delete('call'); p.delete('msg'); return p }, { replace: true })
      engine.flyToBench(bi)
      return
    }
    const call = [...b.lights].reverse().map((i) => m.lights[i]).find((l) => l.kind === 'call' && !l.plain && (l.toolUseId || l.correlationId))
    const msg = [...b.lights].reverse().map((i) => m.lights[i]).find((l) => l.kind === 'model' && !l.plain)
    setParams((p) => {
      p.set('s', v.id); p.set('b', b.turnId)
      if (call) p.set('call', (call.toolUseId ?? call.correlationId)!)
      else if (msg) p.set('msg', msg.id)
      return p
    }, { replace: true })
    engine.flyToBench(bi)
  }

  // Keys: Home or 0 fits the fleet; Esc lets an overlay, then the selection, go (when no inspector is open); ? is the
  // tour; - and + step out and in a depth.
  useEffect(() => {
    const k = (e: KeyboardEvent) => {
      const t = e.target as HTMLElement | null
      if (t && (t.tagName === 'INPUT' || t.tagName === 'TEXTAREA' || t.isContentEditable)) return
      if (e.metaKey || e.ctrlKey || e.altKey || touring) return
      if (e.key === 'Home' || e.key === '0') { e.preventDefault(); engine?.fit() }
      if (e.key === '?') { e.preventDefault(); setTour(true) }
      if (e.key === '-' || e.key === '_') goDepth(depth === 'call' ? 'turn' : depth === 'turn' ? 'ship' : 'fleet')
      if (e.key === '+' || e.key === '=') goDepth(depth === 'fleet' ? 'ship' : depth === 'ship' ? 'turn' : 'call')
      if (e.key === 'Escape' && !params.get('call') && !params.get('msg')) {
        if (keyPinned || overlay) { setKeyPinned(null); setOverlay(null); return }
        setParams((p) => { for (const k2 of ['s', 'n', 'b', 'open', 'plank']) p.delete(k2); return p }, { replace: true })
      }
    }
    window.addEventListener('keydown', k)
    return () => window.removeEventListener('keydown', k)
  })

  const vessel = model && sel >= 0 ? model.vessels[sel] : undefined
  // The selected vessel's card and the key share the left side: the key takes the height below the card.
  const card = useRef<HTMLElement>(null)
  const [keyRoom, setKeyRoom] = useState<number | undefined>()
  const hasCard = !!vessel
  useLayoutEffect(() => {
    const el = card.current
    if (!hasCard || !el || !root) { setKeyRoom(undefined); return }
    const measure = () => {
      const r = el.getBoundingClientRect()
      const o = root.getBoundingClientRect()
      setKeyRoom(Math.max(110, Math.round(o.bottom - 12 - (r.bottom + 10))))
    }
    measure()
    const ro = new ResizeObserver(measure)
    ro.observe(el)
    ro.observe(root)
    return () => ro.disconnect()
  }, [hasCard, root])
  const h = data.health
  const status = useConn((s) => s.status)
  // The time machine: the gauges read the fold at its moment, not today's health.
  const g = data.past?.gauges
  // The living sea (the owner's C5): its height is the work now, tokens a minute and the turns running (the moment's,
  // under the time machine). In Live mode it rolls slowly when nothing happens, and the work raises it from there
  // (theseus-42ic); Calm, reduced motion and `?swell=0` still it: dead calm.
  const turnsRunning = g ? g.running : h?.kernel.executions_by_state.running ?? 0
  const sea = seaHeight(seaTarget(data.tpm, turnsRunning), swell && !calm)
  useEffect(() => { engine?.setSea(sea) }, [engine, sea])

  return (
    <div ref={setRoot} className="ship-root relative h-full w-full overflow-hidden" data-calm={calm ? '1' : ''}>
      <div ref={host} className="ship-chart absolute inset-0" />
      <div ref={labelsRoot} className="ship-labels pointer-events-none absolute inset-0 overflow-hidden" />
      <SonarRing />
      {data.progress < 1 && <div className="pointer-events-none absolute inset-x-0 top-0" title="Reading the deck"><PlankStrip progress={data.progress} height={6} /></div>}

      <Cartouche model={model} synthetic={data.synthetic} live={status === 'open'} asOf={data.past?.t} deck={data.deck} span={span} />
      {data.deck && <SpanBar span={span} deck={data.deck} onPick={setSpan} />}

      <div data-ship-ui className="ship-tools absolute right-3 top-4 flex items-center gap-1.5">
        <BrassButton title="Fly to a place, a task or a call (Ctrl+K)" onClick={() => window.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', ctrlKey: true }))}>
          <Search size={13} /> Fly to <span className="kbd ml-1">⌘K</span>
        </BrassButton>
        <BrassButton title="See the whole chart (Home)" onClick={() => engine?.fit()}><Maximize size={13} /> The chart</BrassButton>
        {vessel && <BrassButton title="Back to what is selected" onClick={() => engine?.flyToVessel(sel)}><Crosshair size={13} /> Ship</BrassButton>}
        <BrassButton className="ship-sound" on={sound.on} onClick={sound.toggle}
          title={sound.on
            ? 'Sound on: the sea, softly, rising a little with the work (silent in Calm); an oar going out splashes (on the Ship), something waiting for you rings the ship’s bell and a failure sounds a low horn, on every page. Click to turn it off (it is off again whenever the page opens).'
            : 'Sound is off (as it is whenever the page opens). Turn it on for the sea, soft waves that follow the work (silent in Calm), and three quiet cues: an oar going out (a splash, on the Ship), and on every page something waiting for you (the ship’s bell, heard from another window) and a failure (a low horn).'}>
          {sound.on ? <Volume2 size={13} /> : <VolumeX size={13} />} Sound
        </BrassButton>
        <BrassButton title={calm ? 'Calm: no motion or glow. Click for the full hologram.' : 'Calm mode stills the sea and drops the motion, the glow, and the particles'} on={calm} onClick={() => setCalm(!calm)}>
          {calm ? <Anchor size={13} /> : <Waves size={13} />} {calm ? 'Calm' : 'Live'}
        </BrassButton>
        <BrassButton title="The tour: what each shape is, on the chart (?)" onClick={() => setTour(true)}><HelpCircle size={13} /> Tour</BrassButton>
      </div>

      {vessel && model && data.deck && <VesselCard ref={card} v={vessel} model={model} deck={data.deck} today={data.today} fresh={data.freshPlanks} then={data.past?.t} set={setParams} onClose={() => setParams((p) => { p.delete('s'); p.delete('n'); p.delete('b'); return p }, { replace: true })} />}
      {hover && model && !touring && <HoverCard hover={hover} model={model} />}
      <Key model={model} pinned={keyPinned?.id ?? null} onPreview={setKeyPreview} onPin={setKeyPinned} onTour={() => setTour(true)} maxHeight={keyRoom} sea={seaWord(sea)} />

      {/* The console: the engine (admission) and tokens a minute, the two gauges no other place shows (the owner's C3).
          The compass's live profile and the chronometer's uptime are the top bar's profile chip and UP, which read the
          time machine's moment too, marked "then". */}
      <div data-ship-ui className="ship-console pointer-events-auto absolute bottom-3 left-[46%] flex -translate-x-1/2 items-end gap-3.5 px-5 pb-2 pt-2.5">
        <EngineTelegraph reading={engineReading(h, g)} />
        <Nixie value={data.tpm} label="Tokens / min" title="Tokens a minute: input, cache, and output of every model call in the last sixty seconds (provider.call rows)." />
        <SeaGauge height={sea} word={seaWord(sea)}
          title={`The sea is the work now: ${seaWord(sea)}. A slow roll when nothing runs; the swell on the chart rises with tokens a minute (${(data.tpm ?? 0).toLocaleString('en-US')}) and the turns running (${turnsRunning}), and settles as they end. Calm mode stills it.`} />
        <Crew h={data.past ? undefined : h} model={model} />
      </div>

      <WatchDock>
        <Watch model={model} data={data} focus={overlay} onFocus={(f) => { setKeyPinned(null); setOverlay(f) }} onFly={flyTo} />
      </WatchDock>

      {/* The porthole and the depth gauge stand left of the watch's column, in the foot's row; when the watch folds to
          its strip at the top (under 1400 px wide or 900 px tall), they move to the right edge, clear of the console. */}
      <div className="ship-depth-slot absolute bottom-[200px] right-3 [@media(min-width:1400px)_and_(min-height:900px)]:right-[306px]"><DepthGauge depth={depth} onGo={goDepth} size={depthSize} onSize={setDepthSize} /></div>
      <div data-ship-ui className="ship-porthole-slot absolute bottom-3 right-3 [@media(min-width:1400px)_and_(min-height:900px)]:right-[306px]"><Minimap ref={minimap} engine={engine} model={model} selected={sel} /></div>

      <Coins engine={engine} host={root} />
      {touring && engine && model && root && <Tour key={news ? 'news' : 'tour'} engine={engine} model={model} host={root} news={news} onClose={closeTour} />}

      {model && data.deck && <ShipList model={model} set={setParams} />}
      {model && data.deck && !inspector && <ShipPanel params={params} set={setParams} model={model} deck={data.deck} h={h} />}
      {session && <CallInspector sessionId={session} />}
      {session && <ModelInspector sessionId={session} />}
    </div>
  )
}

function BrassButton({ children, onClick, title, on, className }: { children: React.ReactNode; onClick: () => void; title: string; on?: boolean; className?: string }) {
  return (
    <button type="button" onClick={onClick} title={title} className={cn('brass-button pointer-events-auto', on && 'brass-button-on', className)}>
      {children}
    </button>
  )
}

/** The Ship's title, its counts, and the time machine's moment ("as of"). What the top bar's readouts said then (the
 *  profile, the uptime, or that the daemon was down) the top bar says itself, marked "then" (theseus-hnof). */
function Cartouche({ model, synthetic, live, asOf, deck, span }: { model: ShipModel | null; synthetic: boolean; live: boolean; asOf?: number; deck?: ShipData['deck']; span: Span }) {
  const n = (x: number | undefined, tone = 'text-ink') => <b className={cn('num', tone)}>{x ?? '…'}</b>
  const boats = model?.vessels.filter((v) => v.kind === 'task') ?? []
  const waiting = model?.vessels.filter((v) => v.rig === 'lantern').length ?? 0
  const failed = boats.filter((v) => v.rig === 'flare').length
  // The chart draws twenty boats; the Fleet page has every one.
  const back = deck ? { out: 0, day: deck.back_day, week: deck.back_week }[span] : 0
  const more = deck ? deck.out + back - boats.length : 0
  return (
    <div data-ship-ui className="ship-cartouche pointer-events-none absolute left-4 top-4">
      <div className="flex items-baseline gap-3">
        <h1 className="ship-title">The Ship</h1>
        {synthetic && <span className="ship-synthetic">synthetic fleet · dev only</span>}
        {asOf !== undefined && <span className="ship-engraved text-[11px] !text-wait">as of {stamp(asOf)}</span>}
      </div>
      <div className="mt-0.5 flex flex-wrap gap-x-3 text-[12px] text-ink-dim">
        <span>{n(model?.vessels[0]?.kind === 'task' ? 0 : model?.vessels[0]?.benches.length)} turns on deck</span>
        <span>{n(model?.formations.filter((f) => f.port).length)} places</span>
        <span className="text-live">{n(deck?.out ?? boats.filter((v) => v.out).length, '')} boats out</span>
        {span !== 'out' && <span>{n(back)} back</span>}
        {more > 0 && <span className="text-ink-faint">{more} more on the Fleet page</span>}
        {!!waiting && <span className="text-wait">{n(waiting, '')} waiting for you</span>}
        {!!failed && <span className="text-fault">{n(failed, '')} failed</span>}
      </div>
      {!synthetic && !live && <div className="mt-1 text-[11.5px] text-wait">the link to the daemon is down: reconnecting…</div>}
    </div>
  )
}

/** Out now · And back today · And this week, each with how many boats that is, as the daemon counts them. */
function SpanBar({ span, deck, onPick }: { span: Span; deck: NonNullable<ShipData['deck']>; onPick: (f: Span) => void }) {
  const counts = { out: deck.out, day: deck.out + deck.back_day, week: deck.out + deck.back_week }
  return (
    <div data-ship-ui className="ship-statebar pointer-events-auto absolute left-4 top-[98px] flex items-center gap-1" role="radiogroup" aria-label="Which boats the chart holds">
      {SPANS.map((f) => (
        <button key={f.key} type="button" role="radio" aria-checked={span === f.key} title={f.title} onClick={() => onPick(f.key)}
          className={cn('brass-button !px-2 !py-0.5 text-[11.5px]', span === f.key && 'brass-button-on')}>
          {f.word} <b className="num ml-1 text-ink">{counts[f.key]}</b>
        </button>
      ))}
    </div>
  )
}
