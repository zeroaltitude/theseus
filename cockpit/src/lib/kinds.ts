// What kind of thing a piece of work is (the owner, 2026-12-22: "I can't tell exactly what I'm looking at in some
// cases"): one table for every surface, `theseus_protocol::work::kinds`, written here from it as `protocol.gen/KindTable.ts`.
// A kind has a word, a shape, a colour and what it means; a terminal and Discord show the same words, each with a sign of
// its own. Kind and state never share a sign: a state keeps its circle, its word and its tone (amber waits, teal works,
// green is done, rose failed), and no kind's colour is near one of those. The shape differs too, for eyes the colour does
// not reach. `components/KindTile.tsx` draws them. Pure: test/kinds.test.ts.
export { KINDS, LEGEND, type Kind, type KindLook } from '../protocol.gen/KindTable.ts'
