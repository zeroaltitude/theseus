// Where he and Theseus talk (build 338): one row a place, his DM, each channel and thread, the web and the terminal, with
// the last line either of them wrote there. The daemon says which and in what order (`place.list`), for Work and Ops alike.
import { useState } from 'react'
import { Link } from 'react-router'
import type { PlaceSaid, SessionListResult } from '@protocol'
import { useRpc } from '@/lib/rpc'
import { ago } from '@/lib/format'
import { lineWords, PLACE } from '@/lib/places'
import { Empty, Panel } from '@/components/ui'
import { KindTile } from '@/components/KindTile'
import { JoinPane } from '@/ops/JoinPane'
import { ModeMenu, ModelMenu } from '@/ops/ModelMenu'
import { usePlaces } from '@/ops/usePlaces'
import { FullWidth } from '../frame/Columns'
import { Back } from './ItemPane'

/** What opens a place in the Work page's right panel (`?sel=`), and the place such a choice names. */
export const placeSel = (p: PlaceSaid): string => `place:${p.place}`
export const placeIn = (sel: string | null): string | null => (sel?.startsWith('place:') ? sel.slice(6) : null)

export function Places({ now, at, onPick }: { now: number; /** is this the open one */ at: (p: PlaceSaid) => boolean; onPick: (p: PlaceSaid) => void }) {
  const { data, error } = usePlaces()
  const places = data?.places ?? []
  return (
    <>
      {error ? <p className="wk-quiet">They could not be read: {error.message}</p> : !places.length && <p className="wk-quiet">{data ? 'Nothing was said anywhere in the last seven days.' : 'Reading…'}</p>}
      {places.map((p) => (
        <button key={p.place} type="button" className="simple-row wk-place" aria-current={at(p) ? 'true' : undefined} onClick={() => onPick(p)}>
          <span className="wk-place-t"><b>{p.name}</b><span>{ago(p.at_ms, now)}</span></span>
          <span className="wk-place-s">{lineWords(p)}</span>
        </button>
      ))}
      <Link to="/telemetry?v=safety" className="wk-quiet wk-places-all">All places</Link>
    </>
  )
}

/** A place, open beside the lists of the page he is on, as Ops opens it. */
export function PlacePane({ id, onBack }: { id: string; onBack: () => void }) {
  const { data } = usePlaces()
  const { data: sl } = useRpc<SessionListResult>('session.list', undefined, 0)
  const p = data?.places.find((x) => x.place === id)
  const session = sl?.sessions.find((x) => x.session_id === p?.session)
  const [menu, setMenu] = useState<'model' | 'mode' | null>(null)
  const Menu = menu === 'model' ? ModelMenu : ModeMenu
  return (
    <Panel help="simple.places" className="sf-fill" title={<span className="op-head"><b>{PLACE}</b> {p?.name}</span>} icon={<><Back onBack={onBack} /><KindTile kind="conversation" say={false} word={PLACE} /></>} actions={<FullWidth id="item" />} bodyClassName="flex min-h-0 flex-col overflow-hidden">
      {p ? <div className="op-talk"><JoinPane key={p.session} sessionId={p.session} session={session} onMenu={setMenu} /></div>
        : <Empty>{data ? 'Nothing was said there in the last seven days.' : 'Reading…'}</Empty>}
      {menu && session && <Menu session={session} onClose={() => setMenu(null)} />}
    </Panel>
  )
}
