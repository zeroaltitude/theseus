// A page older than the daemon's build (bundle 260). The cockpit is embedded in the daemon's binary, and an open tab
// keeps the JavaScript it loaded: after an install it reconnects to the new daemon and goes on drawing with the old
// code, so a feature the install brought (the speed in a turn's header, issue 133) never shows until the page is
// reloaded by hand. Health names the daemon's build (its version and commit, theseus-9o5n); the first build a page
// hears is the one that served it, and a later one that differs means the daemon now serves a newer cockpit.
//
// Pure, so `node --test` runs it (test/stale.test.ts).
import type { Build } from '@protocol'

/** A build as one word, or null when health named none (a daemon before builds were named). */
export function buildKey(b: Build | null | undefined): string | null {
  return b ? `${b.version}${b.commit ? `@${b.commit}` : ''}` : null
}

/** The build the page first heard, and whether the one heard now differs from it. The first known build is kept; a
 *  build never named says nothing either way. */
export function pageBuild(first: string | null, now: Build | null | undefined): { first: string | null; stale: boolean } {
  const key = buildKey(now)
  if (first === null) return { first: key, stale: false }
  return { first, stale: key !== null && key !== first }
}

/** The page's own record: one per page load, so a view that mounts again (the bar does when the time machine is set)
 *  keeps the build that served the page. */
let served: string | null = null

/** Hear the daemon's build now: whether the page is older than it. */
export function hearBuild(now: Build | null | undefined): boolean {
  const seen = pageBuild(served, now)
  served = seen.first
  return seen.stale
}

/** The words on the bar's button. */
export const STALE_WORDS = 'new build: reload'
export const STALE_TITLE =
  'Theseus is running a newer build than the one that served this page, so the page is drawing with its old code. Reload to get the new cockpit.'
