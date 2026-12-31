// Where a piece of work is acted on: Ops, open at it.
export const opsHref = (id: string): string => `/?sel=${encodeURIComponent(id)}`
// Where something that waits for him is answered on Work: its list, open at it.
export const waitsHref = (key: string): string => `/work?view=waiting&sel=${encodeURIComponent(key)}`
