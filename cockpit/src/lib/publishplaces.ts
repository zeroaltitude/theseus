// Where a web chat's publish control offers to put an item (issue 134): the session's own home first, labelled as
// such and offered as one press beside the list, then every other Discord place. The home is the place the Discord
// binding speaks to this session in (health's `bindings[].places[]`, whose `session_id` names it): a DM is keyed by
// its user, a channel by its id, as health's `places` list keys them. A session with no Discord home gets the list as
// it was. Choosing still asks first and never posts without the yes (the place rule).
//
// Pure, with only the protocol's types, so `node --test` runs it (test/publishplaces.test.ts).
import type { BindingStatus, PlaceInfo } from '@protocol'

/** One entry of the control: the place's key, and the words it is shown in. */
export interface PublishChoice { place: string; name: string; words: string }

/** The session's Discord home, as a place key (`discord:dm:<user id>`, `discord:channel:<id>`), or null. */
export function homePlace(bindings: readonly BindingStatus[] | undefined, sessionId: string | undefined): string | null {
  if (!sessionId) return null
  for (const b of bindings ?? []) {
    for (const p of b.places ?? []) {
      if (p.session_id !== sessionId) continue
      if (p.kind === 'dm' && p.users.length) return `discord:dm:${p.users[0]}`
      if (p.kind === 'channel' && p.channel_id) return `discord:channel:${p.channel_id}`
    }
  }
  return null
}

/** The words of the home's entry. */
export const homeWords = (name: string): string => `this conversation: ${name}`

/** The control's entries, the home first, and the home alone (for its one-press button). Only Discord places. */
export function publishChoices(
  places: readonly PlaceInfo[] | undefined,
  bindings: readonly BindingStatus[] | undefined,
  sessionId: string | undefined,
): { home: PublishChoice | null; choices: PublishChoice[] } {
  const discord = (places ?? []).filter((p) => p.place.startsWith('discord:'))
  const key = homePlace(bindings, sessionId)
  const at = discord.find((p) => p.place === key)
  const home = at ? { place: at.place, name: at.name, words: homeWords(at.name) } : null
  const rest = discord.filter((p) => p !== at).map((p) => ({ place: p.place, name: p.name, words: `${p.name} (${p.class})` }))
  return { home, choices: home ? [home, ...rest] : rest }
}

/** The question asked before anything is posted. */
export const publishAsk = (name: string): string => `Publish this into ${name}? Everyone who can read ${name} will.`
