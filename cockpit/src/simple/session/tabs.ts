// The session page's two inspectors (GitHub issue 158): which tab each shows, decided together, so that they never show
// the same one and a tab chosen in the first is never taken from it by the second. Pure: test/simple-frame.test.ts.

export const TAB_IDS = ['timeline', 'context', 'spend', 'graph', 'ledger'] as const
export type TabId = (typeof TAB_IDS)[number]
const known = (t: string | null): TabId | undefined => TAB_IDS.find((x) => x === t)

/** The first keeps what was asked of it; the second gives way, to what the pair opens with. */
export function tabsOf(asked: string | null, second: string | null): [TabId, TabId] {
  const a = known(asked) ?? 'timeline'
  const b = known(second)
  return [a, b && b !== a ? b : a === 'context' ? 'timeline' : 'context']
}
