// Configuration, the map: every setting of Theseus that was found, in plain words, and where it is changed. What can be
// changed while Theseus runs has its control one click away (a tab of this page, which is the Ship's own component with
// its own confirmation, or a page that already holds it); what is set in the configuration file says so, with what
// Theseus is running with now; and what can change live but only at the command line says the command. The inventory is
// `settings.ts`, held by tests to the daemon's method names and to what the cockpit actually calls.
import { Link, useSearchParams } from 'react-router'
import { ArrowLeft, ArrowRight, FileCog, SlidersHorizontal, Wrench } from 'lucide-react'
import type { Health } from '@protocol'
import { Panel, Pill } from '@/components/ui'
import { useRpc } from '@/lib/rpc'
import { Col, Columns } from '../frame/Columns'
import { useFrame } from '../frame/useFrame'
import { CLI_ONLY, FIXED, LIVE, type ConfigTab, type FixedSetting, type LiveSetting } from './settings'

type CliSetting = (typeof CLI_ONLY)[number]

/** The tab names as the page's tabs say them (`Config.tsx` has the same words). */
const TAB_WORDS: Record<ConfigTab, string> = {
  settings: 'All settings', personality: 'Personality', ontology: 'Ontology and people', standing: 'Standing rules', policy: 'Policy',
  approvals: 'Tools and approvals', packs: 'Judging', controls: 'More controls', system: 'Models and system',
}

const addressOf = (s: LiveSetting) => ('tab' in s.at ? `${s.at.tab === 'settings' ? '/config' : `/config?v=${s.at.tab}`}${s.at.section ? `#${s.at.section}` : ''}` : s.at.path)
const wordsOf = (s: LiveSetting) => ('tab' in s.at ? `${TAB_WORDS[s.at.tab]} tab` : s.at.label)

type Any = { kind: 'live'; s: LiveSetting } | { kind: 'fixed'; s: FixedSetting } | { kind: 'cli'; s: CliSetting }
const keyOf = (a: Any) => `${a.kind}-${a.s.id}`
const ALL: Any[] = [...LIVE.map((s) => ({ kind: 'live' as const, s })), ...FIXED.map((s) => ({ kind: 'fixed' as const, s })), ...CLI_ONLY.map((s) => ({ kind: 'cli' as const, s }))]
const of = (kind: Any['kind']) => ALL.filter((a) => a.kind === kind)

/** The settings as a list, and the chosen one explained beside it; on a very wide screen what the file sets has a column
 *  of its own. The chosen one is `?set=`. */
export default function Settings() {
  const { data: h } = useRpc<Health>('health', undefined, 15_000)
  const [params, setParams] = useSearchParams()
  const arr = useFrame((f) => f.arr)
  const asked = ALL.find((a) => keyOf(a) === params.get('set'))
  const at = asked ?? (arr === 'phone' ? undefined : ALL[0])
  const pick = (a: Any | null) => setParams((p) => { if (a) p.set('set', keyOf(a)); else p.delete('set'); return p })
  const list = (kind: Any['kind']) => of(kind).map((a) => <SettingRow key={keyOf(a)} a={a} h={h} current={at === a} onPick={() => pick(a)} />)
  const state = h?.config ? <Pill tone={h.config.state === 'held' ? 'wait' : 'ok'} title="where Theseus read its configuration from, and whether that copy is confirmed">{h.config.state}</Pill> : undefined
  const fixed = <Panel help="simple.config.fixed" title={<>Set in the configuration file · {FIXED.length}</>} icon={<FileCog size={13} />} actions={state} className={arr === 'extra' ? 'sf-hug' : 'shrink-0'} bodyClassName="sf-scroll p-1.5">{list('fixed')}</Panel>
  const cli = <Panel help="simple.config.cli" title={<>Only at the command line · {CLI_ONLY.length}</>} icon={<Wrench size={13} />} className={arr === 'extra' ? 'sf-hug' : 'shrink-0'} bodyClassName="sf-scroll p-1.5">{list('cli')}</Panel>
  return (
    <Columns page="settings" level={asked ? 'told' : 'list'}>
      <Col id="list" name="The settings" grip={arr !== 'tall'}>
        <div className="sf-scroll sf-stack">
          <Panel help="simple.config.live" title={<>Change it now · {LIVE.length}</>} icon={<SlidersHorizontal size={13} />} className="shrink-0" bodyClassName="p-1.5">{list('live')}</Panel>
          {arr !== 'extra' && fixed}
          {arr !== 'extra' && cli}
        </div>
      </Col>
      <Col id="told" name="The chosen setting"><Told a={at} h={h} onBack={() => pick(null)} /></Col>
      {arr === 'extra' && <Col id="file" name="What the file sets">{fixed}{cli}</Col>}
    </Columns>
  )
}

/** A setting as one row: its name, and what Theseus runs with now or where it is changed. */
function SettingRow({ a, h, current, onPick }: { a: Any; h: Health | undefined; current: boolean; onPick: () => void }) {
  const sub = a.kind === 'live' ? wordsOf(a.s) : a.kind === 'fixed' ? (h && a.s.now?.(h)) || a.s.tables.map((t) => `[${t}]`).join(' ') : a.s.command
  return (
    <button type="button" className="simple-row" aria-current={current ? 'true' : undefined} onClick={onPick}>
      <span className="min-w-0 flex-1"><span className="simple-row-title block">{a.s.name}</span><span className="simple-row-sub block truncate">{sub}</span></span>
    </button>
  )
}

/** The chosen setting: what it is, what Theseus runs with now, and how it is changed. */
function Told({ a, h, onBack }: { a: Any | undefined; h: Health | undefined; onBack: () => void }) {
  if (!a) return <Panel help="simple.config.told" title="Choose a setting" className="sf-fill"><div className="p-4 text-[13px] text-ink-faint">Choose a setting and it is explained here.</div></Panel>
  const now = a.kind === 'fixed' && h ? a.s.now?.(h) : undefined
  return (
    <Panel help="simple.config.told" title={a.kind === 'live' ? 'Can change while Theseus runs' : a.kind === 'fixed' ? 'Read once, when Theseus starts' : 'Changed at the command line'} className="sf-fill" bodyClassName="sf-scroll"
      icon={<button type="button" className="sf-back" onClick={onBack} aria-label="Back to the settings"><ArrowLeft size={15} aria-hidden /></button>}>
      <article key={keyOf(a)} className="sf-told">
        <h2>{a.s.name}</h2>
        <p>{a.s.words}</p>
        {now && <dl><dt>Now</dt><dd>{now}</dd></dl>}
        {a.kind === 'live' && <div><Link to={addressOf(a.s)} className="brass-button inline-flex items-center gap-1.5" title={a.s.methods.join(' · ')}>Change it: {wordsOf(a.s)} <ArrowRight size={13} aria-hidden /></Link></div>}
        {a.kind === 'fixed' && <>
          <dl><dt>In the file</dt><dd>{a.s.tables.map((t) => <code key={t} className="num mr-2">[{t}]</code>)}</dd></dl>
          <p className="sf-small">Theseus reads its configuration file once, when it starts. To change this, edit the file and restart Theseus; nothing here can be changed while it runs.{h?.config ? <> Right now it is running on the configuration it read from <span className="text-ink">{h.config.source}</span>.</> : null}</p>
        </>}
        {a.kind === 'cli' && <dl><dt>The command</dt><dd><code className="num">{a.s.command}</code></dd></dl>}
      </article>
    </Panel>
  )
}
