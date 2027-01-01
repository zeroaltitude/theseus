// Memories, search: one box over what Theseus remembers. The same words are put to three things at once and each answer
// is its own card: the people and topics that carry them, what Theseus's recall would bring to a turn for them
// (`memory.search`, which writes nothing and calls no model), and the imported conversations that hold them
// (`import.sessions`). What is chosen opens beside them (`?open=`), and on a very wide screen where it comes from stands
// next to that. With no words it says how much Theseus holds.
import { useState } from 'react'
import { Link, useNavigate, useSearchParams } from 'react-router'
import { ArrowLeft, Search as SearchIcon } from 'lucide-react'
import type { Health, ImportListResult, ImportSessionsResult, RecallItem, RecallManifest, SessionListResult } from '@protocol'
import { useRpc } from '@/lib/rpc'
import { short } from '@/lib/format'
import { Empty, Panel, Pill } from '@/components/ui'
import { count, namedParams, sensitivityWords, when } from '@/lib/explorer'
import { Col, Columns } from '../frame/Columns'
import { useFrame } from '../frame/useFrame'
import { Stat } from '../kit'
import { CategoryPage, HeldConversations } from './Kinds'
import { FOUND, episodeHere, exploreHref, excerpt, foundKinds, lineOf, listAll, sessionHref, turnHere, wordsOf } from './find'
import { Conversations, EpisodeRow, useCategories } from './parts'

/** How many notes recall is asked for: enough to read, few enough to read at once. */
const NOTES = 20

export default function Search() {
  const [params, setParams] = useSearchParams()
  const q = wordsOf(params.get('q'))
  const ask = (t: string) => setParams((p) => { const w = wordsOf(t); if (w) p.set('q', w); else p.delete('q'); p.delete('open'); return p })
  const arr = useFrame((s) => s.arr)
  const open = params.get('open')
  const set = (id: string | null) => setParams((p) => { if (id) p.set('open', id); else p.delete('open'); return p })
  const { data: onto } = useCategories()
  const cats = onto?.categories ?? []
  const category = cats.find((c) => c.id === open)
  const { data: recalled } = useRpc<RecallManifest>('memory.search', { query: q, k: NOTES }, 0, { enabled: !!q })
  const note = open ? recalled?.admitted.find((i) => noteKey(i) === open) : undefined
  const apart = arr === 'extra'
  return (
    <Columns page="memories" level={q && open ? 'open' : 'find'} className={q ? undefined : 'no-words'}>
     <Col id="find" name="The search" grip={arr === 'wide' || arr === 'extra'}><div className="sf-scroll sf-stack">
      <Panel help="simple.memories.search" title="Search what Theseus remembers" icon={<SearchIcon size={13} />} className="shrink-0">
        <Box key={q} initial={q} submit={ask} />
        <p className="px-4 pb-3 text-[12px] text-ink-faint">
          A person’s name, a topic, a word from a conversation. Theseus looks in its own conversations and in the history that was imported, and says what it found in each.
        </p>
      </Panel>
      <Holdings />
     </div></Col>
     {q && <Col id="found" name="What was found" grip={arr === 'wide' || arr === 'extra'}><div className="sf-scroll sf-stack"><Answers q={q} open={open} onOpen={set} /></div></Col>}
     {q && <Col id="open" name="What is open"><div className="sf-scroll sf-stack">
      <button type="button" className="sf-back" onClick={() => set(null)} aria-label="Back to what was found"><ArrowLeft size={16} aria-hidden /></button>
      {category ? <CategoryPage c={category} cats={cats} apart={apart} />
        : note ? <NotePage i={note} />
        : <Panel help="simple.memories.open" title="Nothing open"><div className="p-4 text-[13px] text-ink-dim">Choose a person, a topic or a remembered note, and it opens here beside what was found.</div></Panel>}
     </div></Col>}
     {q && apart && <Col id="from" name="Where it comes from"><div className="sf-scroll sf-stack">
      {category ? <HeldConversations c={category} /> : note ? <NoteSource i={note} /> : <Panel help="simple.memories.source" title="Where it comes from"><div className="p-4 text-[13px] text-ink-dim">The conversation a note was taken from, or the conversations filed under a person or a topic.</div></Panel>}
     </div></Col>}
    </Columns>
  )
}

/** A recalled note's own name in the address. */
const noteKey = (i: RecallItem) => `${i.node_id}:${i.chunk}`

/** One remembered note, whole. */
function NotePage({ i }: { i: RecallItem }) {
  return (
    <Panel help="simple.memories.open" title="A note Theseus kept">
      <p className="max-w-[70ch] whitespace-pre-wrap p-5 text-[15px] leading-relaxed text-ink">{i.text}</p>
      <div className="flex flex-wrap gap-4 border-t border-line px-5 py-2.5 text-[12.5px]">
        {i.session_id.startsWith('ses_ep') ? <Link to={episodeHere(i.session_id)} className="text-live hover:underline">Open the conversation</Link> : <>
          <Link to={sessionHref(i.session_id)} className="text-live hover:underline">Open the transcript</Link>
          <Link to={turnHere(i.session_id)} className="text-live hover:underline">What its newest turn was shown</Link>
        </>}
      </div>
    </Panel>
  )
}

/** The conversation a note was taken from. */
function NoteSource({ i }: { i: RecallItem }) {
  const isEp = i.session_id.startsWith('ses_ep')
  return <Panel help="simple.memories.source" title="Where it comes from"><Conversations imported={isEp ? [i.session_id] : []} native={isEp ? [] : [i.session_id]} total={1} /></Panel>
}

function Box({ initial, submit }: { initial: string; submit: (t: string) => void }) {
  const [text, setText] = useState(initial)
  return (
    <form className="flex gap-2 p-3" onSubmit={(e) => { e.preventDefault(); submit(text) }}>
      <input value={text} onChange={(e) => setText(e.target.value)} placeholder="What do you want to find?" aria-label="words to search for" autoFocus={!initial}
        className="min-w-0 flex-1 rounded-lg bg-white/5 px-3 py-2 text-[14px] text-ink outline-none ring-1 ring-line placeholder:text-ink-faint focus:ring-live/40" />
      <button type="submit" className="brass-button">Search</button>
    </form>
  )
}

/** What Theseus holds, in five numbers: where a search is looking. */
function Holdings() {
  const { data: h } = useRpc<Health>('health', undefined, 0)
  const { data: tags } = useRpc<ImportListResult>('import.list', undefined, 0)
  const { data: onto } = useCategories()
  const cats = onto?.categories ?? []
  const people = cats.filter((c) => c.kind === 'person').length
  const topics = cats.filter((c) => c.kind === 'topic').length
  const nav = useNavigate()
  const episodes = (tags?.tags ?? []).reduce((a, t) => a + t.sessions - t.erased, 0)
  return (
    <Panel help="simple.memories.holdings" title="What Theseus holds">
      <div className="sf-figures p-3">
        <Stat n={count(h?.turns ?? 0)} label="turns with Theseus" title="every time he was asked something or went on, in every place and task" />
        <Stat n={count(episodes)} label="imported conversations" />
        <Stat n={count(people)} label="people" onClick={people ? () => nav(listAll('person', '')) : undefined} />
        <Stat n={count(topics)} label="topics" onClick={topics ? () => nav(listAll('topic', '')) : undefined} />
        <Stat n={count(h?.index?.status?.nodes ?? 0)} label="notes in the index" title={h?.index ? `the index is ${h.index.state}` : undefined} />
      </div>
    </Panel>
  )
}

interface Opens { open: string | null; onOpen: (id: string) => void }

function Answers({ q, ...o }: { q: string } & Opens) {
  return (
    <>
      <Kinds q={q} {...o} />
      <Recalled q={q} {...o} />
      <Episodes q={q} />
    </>
  )
}

/** The people and topics that carry the words. */
function Kinds({ q, open, onOpen }: { q: string } & Opens) {
  const { data } = useCategories()
  const cats = data?.categories ?? []
  const f = foundKinds(cats, q)
  if (data && !f.people.length && !f.topics.length) return null
  return (
    <Panel help="simple.memories.kinds" title="People and topics">
      {!data ? <Empty>reading…</Empty> : (
        <div className={`grid grid-cols-1 gap-x-4 p-2 ${f.people.length && f.topics.length ? '@min-[560px]/col:grid-cols-2' : ''}`}>
          <div className={f.people.length ? '' : 'hidden'}>
            {f.people.length > 0 && <div className="simple-eyebrow px-3 pb-1 pt-1">People</div>}
            {f.people.map((c) => <OpenRow key={c.id} title={c.name} sub={lineOf(cats, c)} current={open === c.id} onPick={() => onOpen(c.id)} />)}
            {f.morePeople > 0 && <More n={f.morePeople} to={listAll('person', q)} what="people" />}
          </div>
          <div className={f.topics.length ? '' : 'hidden'}>
            {f.topics.length > 0 && <div className="simple-eyebrow px-3 pb-1 pt-1">Topics</div>}
            {f.topics.map((c) => <OpenRow key={c.id} title={c.name} sub={lineOf(cats, c)} current={open === c.id} onPick={() => onOpen(c.id)} />)}
            {f.moreTopics > 0 && <More n={f.moreTopics} to={listAll('topic', q)} what="topics" />}
          </div>
        </div>
      )}
    </Panel>
  )
}

/** A row that opens beside the list. */
function OpenRow({ title, sub, current, onPick }: { title: string; sub?: string; current: boolean; onPick: () => void }) {
  return <button type="button" className="simple-row" aria-current={current ? 'true' : undefined} onClick={onPick}><span className="min-w-0 flex-1"><span className="simple-row-title block truncate">{title}</span>{sub && <span className="simple-row-sub block truncate">{sub}</span>}</span></button>
}

function More({ n, to, what }: { n: number; to: string; what: string }) {
  return <Link to={to} className="block px-3 py-1.5 text-[12px] text-live hover:underline">{n} more {what} →</Link>
}

/** What recall would bring a turn for the words, each note with where it came from. */
function Recalled({ q, open, onOpen }: { q: string } & Opens) {
  const { data, error, isFetching } = useRpc<RecallManifest>('memory.search', { query: q, k: NOTES }, 0)
  const hits = data?.admitted.filter((i) => i.text) ?? []
  const imported = [...new Set(hits.map((i) => i.session_id).filter((s) => s.startsWith('ses_ep')))]
  const { data: rows } = useRpc<ImportSessionsResult>('import.sessions', namedParams(imported), 0, { enabled: imported.length > 0 })
  const own = [...new Set(hits.map((i) => i.session_id).filter((s) => !s.startsWith('ses_ep')))].sort()
  const { data: ses } = useRpc<SessionListResult>('session.list', { ids: own }, 0, { enabled: own.length > 0 })
  return (
    <Panel help="simple.memories.recalled" title={data ? `What Theseus would remember · ${hits.length}` : 'What Theseus would remember'}>
      {error ? <div className="p-4 text-[12.5px] text-fault">Theseus could not look this up: {(error as Error).message}</div>
        : !data ? <Empty>{isFetching ? 'looking…' : '—'}</Empty>
        : data.outcome !== 'ran' ? <div className="p-4 text-[12.5px] text-wait">Theseus’s index did not answer ({data.outcome}){data.why ? `: ${data.why}` : ''}. The conversations below were still searched.</div>
        : !hits.length ? <Empty>Nothing in Theseus’s memory answers these words.</Empty>
        : (
          <ul className="flex flex-col gap-0.5 p-2" aria-label="remembered notes">
            {hits.map((i) => <Note key={noteKey(i)} i={i} current={open === noteKey(i)} onPick={() => onOpen(noteKey(i))} episode={rows?.episodes.find((e) => e.session_id === i.session_id)} title={ses?.sessions.find((s) => s.session_id === i.session_id)?.title} />)}
          </ul>
        )}
    </Panel>
  )
}

function Note({ i, episode, title, current, onPick }: { i: RecallItem; episode?: ImportSessionsResult['episodes'][number]; title?: string; current: boolean; onPick: () => void }) {
  const isEp = i.session_id.startsWith('ses_ep')
  const s = episode ? sensitivityWords(episode.sensitivity) : null
  return (
    <li><button type="button" className="simple-row !block" aria-current={current ? 'true' : undefined} onClick={onPick}>
      <div className="flex flex-wrap items-center gap-x-2 gap-y-1 text-[12px] text-ink-faint">
        <span className="text-ink-dim">{isEp ? `imported · ${episode?.place_name ?? episode?.place_kind ?? 'an episode'}` : title ?? `a conversation (${short(i.session_id)})`}</span>
        {episode?.end_ms ? <span className="num">{when(episode.end_ms).slice(0, 10)}</span> : null}
        {s && <Pill tone={s.tone}>{s.word}</Pill>}
      </div>
      <p className="mt-1 line-clamp-4 whitespace-pre-wrap text-[13px] leading-relaxed text-ink">{excerpt(i.text ?? '')}</p>
    </button></li>
  )
}

/** The imported conversations whose title, place or topics hold the words. */
function Episodes({ q }: { q: string }) {
  const { data, error } = useRpc<ImportSessionsResult>('import.sessions', { q, limit: FOUND, summaries: true }, 0)
  if (data && data.all === 0) return null
  return (
    <Panel help="simple.memories.episodes" title={data ? `Imported conversations · ${count(data.total)}` : 'Imported conversations'}
      actions={data && data.total > data.episodes.length ? <Link to={exploreHref(q)} className="text-[12px] text-live hover:underline">See all {count(data.total)} →</Link> : undefined}>
      {error ? <div className="p-4 text-[12.5px] text-fault">Theseus could not read these: {(error as Error).message}</div>
        : !data ? <Empty>reading…</Empty>
        : !data.episodes.length ? <Empty>No imported conversation has these words in its title, place or topics.</Empty>
        : (
          <div className="flex flex-col gap-0.5 p-2">
            {data.withheld && <div className="px-3 pb-1 text-[12px] text-wait">{data.withheld}</div>}
            {data.episodes.map((e) => <EpisodeRow key={e.session_id} e={e} words />)}
          </div>
        )}
    </Panel>
  )
}
