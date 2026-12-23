// A simple page that shows instrument pages of the cockpit inside the plain frame: its tabs in the address (`?v=`),
// one view at a time, each loaded on first visit. The view is the Ship's own component, so its panes, their "?",
// its reads and its controls are exactly the Ship's; only the look and the way in differ.
import { Suspense, type ComponentType, type LazyExoticComponent } from 'react'
import { useFrame } from './frame/useFrame'
import { Page, Tabs, useTab, type TabDef } from './kit'

export interface HostedTab<T extends string> extends TabDef<T> { view: LazyExoticComponent<ComponentType> | ComponentType }

export function Hosted<T extends string>({ title, sub, tabs, rail }: { title: string; sub: string; tabs: readonly HostedTab<T>[]; /** on a wide screen the tabs are a first column, each with what it holds */ rail?: boolean }) {
  const [tab, setTab] = useTab(tabs)
  const wide = useFrame((f) => f.arr === 'wide' || f.arr === 'extra')
  const View = tabs.find((t) => t.id === tab)!.view
  const body = (
    <div className="sf-hosted">
      <Suspense fallback={<div className="p-6 text-[13px] text-ink-faint">Loading…</div>}>
        <View key={tab} />
      </Suspense>
    </div>
  )
  const aside = rail && wide
  return (
    <Page fill title={title} sub={sub} actions={tabs.length > 1 && !aside ? <Tabs tabs={tabs} value={tab} onChange={setTab} label={`${title}: what to show`} /> : undefined}>
      {aside ? (
        <div className="sf-aside">
          <div role="tablist" aria-orientation="vertical" aria-label={`${title}: what to show`} className="sf-scroll sf-sections">
            {tabs.map((t) => <button key={t.id} type="button" role="tab" aria-selected={t.id === tab} onClick={() => setTab(t.id)}><b>{t.label}</b>{t.hint && <span>{t.hint}</span>}</button>)}
          </div>
          {body}
        </div>
      ) : body}
    </Page>
  )
}
