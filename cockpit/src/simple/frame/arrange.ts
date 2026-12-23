// The five arrangements of the simple pages (GitHub issue 158), decided in one place from the room the page has. Width
// says how many columns stand side by side; the shape says whether the open thing goes beside the lists or below them.
// `Shell.tsx` measures its own box (never the window, so a split window or a side panel is right too) and writes the
// answer on the frame as `data-arr`; `frame.css` lays each page out from that, and everything inside a column answers to
// the column by container query. One rule holds all five: a page is a path (a list, the thing, its detail, a second
// thing), and the arrangement says how many steps of the path are in sight. Pure: test/simple-frame.test.ts.

export type Arrangement = 'phone' | 'tall' | 'compact' | 'wide' | 'extra'

/** Where one arrangement ends and the next begins, in the browser's own pixels. */
export const EDGES = { phone: 700, wide: 1640, extra: 2300, more: 3100 } as const
/** Upright at this height for each pixel of width, or more: the open thing goes below the lists. */
export const UPRIGHT = 1.25

export interface Layout {
  arr: Arrangement
  /** Extra wide with room for one column more. */
  more: boolean
}

export function arrangementOf(width: number, height: number): Layout {
  if (width < EDGES.phone) return { arr: 'phone', more: false }
  if (width < EDGES.extra && height / Math.max(1, width) >= UPRIGHT) return { arr: 'tall', more: false }
  if (width < EDGES.wide) return { arr: 'compact', more: false }
  if (width < EDGES.extra) return { arr: 'wide', more: false }
  return { arr: 'extra', more: width >= EDGES.more }
}

/** How many open things have a column each. */
export const slotsOf = (l: Layout): 1 | 2 => (l.arr === 'extra' ? 2 : 1)

/** The sizes of issue 158's table, by name: what the pictures are taken at. */
export const STAGES: ReadonlyArray<{ id: string; width: number; height: number; arr: Arrangement }> = [
  { id: 'phone', width: 390, height: 844, arr: 'phone' },
  { id: 'turned-monitor', width: 1080, height: 1920, arr: 'tall' },
  { id: 'tablet-upright', width: 820, height: 1180, arr: 'tall' },
  { id: 'half-monitor', width: 960, height: 1080, arr: 'compact' },
  { id: 'half-large', width: 1280, height: 1440, arr: 'compact' },
  { id: 'tablet-side', width: 1180, height: 820, arr: 'compact' },
  { id: 'laptop', width: 1440, height: 900, arr: 'compact' },
  { id: 'monitor', width: 1920, height: 1080, arr: 'wide' },
  { id: 'large-monitor', width: 2560, height: 1440, arr: 'extra' },
  { id: 'wide-window', width: 2560, height: 1280, arr: 'extra' },
  { id: 'ultrawide', width: 3440, height: 1440, arr: 'extra' },
]

// ---------------------------------------------------------------- the widths a person dragged

/** The narrowest a dragged column gets, and the most of the row it may take. */
export const NARROWEST = 240
export const MOST = 0.6

export const clampWidth = (px: number, row: number): number => Math.round(Math.max(NARROWEST, Math.min(px, Math.max(NARROWEST, row * MOST))))

/** Where a page's widths are kept in this browser: one set for each arrangement. Only column names and pixels. */
export const widthsKey = (page: string, arr: Arrangement): string => `cockpit.cols.${page}.${arr}`

/** What storage held, less anything that is not a column's width. */
export function parseWidths(raw: string | null): Record<string, number> {
  if (!raw) return {}
  try {
    const v: unknown = JSON.parse(raw)
    if (!v || typeof v !== 'object' || Array.isArray(v)) return {}
    return Object.fromEntries(Object.entries(v).filter(([k, n]) => /^[a-z]+$/.test(k) && typeof n === 'number' && Number.isFinite(n) && n >= NARROWEST && n < 10_000))
  } catch { return {} }
}
