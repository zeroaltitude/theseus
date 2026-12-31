// The model menu's floor (theseus-jid7t.6): which profile the menu greys for a session. The restricted-origin rule is
// gone (2026-11-21) and `ProfileInfo.cleared` with it, so the menu greys only a profile that is not configured.

/** What the menu knows of a profile: its name. */
export interface FloorProfile { name: string }

/** Why the menu greys `name`, or null if it runs. A missing profile is not configured; every configured one runs. */
export function greyOf(name: string, profile: FloorProfile | undefined): string | null {
  return profile ? null : `\`${name}\` is not a configured profile`
}
