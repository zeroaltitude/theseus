// Each place's colour, the same on the Ship and in the Log (352): by the order of the places that `place.list` names, his
// own DM first. A place it does not name flies the last one. Pure: test/log.test.ts.
const PENNANTS = ['#22d3ee', '#a78bfa', '#34d399', '#f0abfc', '#d6a548', '#60a5fa', '#fb923c', '#94a3b8'] as const
export const NO_PENNANT: string = PENNANTS[PENNANTS.length - 1]

export function pennants(places: readonly string[]): (place: string) => string {
  const keys = [...places].sort((a, b) => Number(b.includes(':dm:')) - Number(a.includes(':dm:')) || a.localeCompare(b))
  return (place) => PENNANTS[keys.indexOf(place)] ?? NO_PENNANT
}
