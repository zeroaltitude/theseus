# The board's memberships are read when asked, not held (issue 21)

The people-and-topics board is the ontology's categories and the lists of categories each session holds. On the
owner's store that is 414 categories and about 71,000 memberships over 51,000 sessions, and the daemon kept all of
it in memory for as long as it ran: 15 to 25 MiB of the 41 MiB it builds from the store at start, and it grew with
every import. A write cloned the whole of it too (`Board::write` and `Board::stage` check against a copy), so a
membership change moved the daemon's memory by the board's size and left it to the allocator to give back.

## What is held, and what is read

The snapshot (`theseus_ontology::Ontology`) holds the kinds, the categories, the guidance, and for each category how
many sessions hold it and the newest time it was held. It holds **no membership list**. A list is read from the
store (`onto:member:<session>:<kind>`) when something asks (`MemberSource`, implemented over the store by
`theseus_core::ontology::StoreMembers`). The snapshot built with `Ontology::load` still holds every list: tests,
trial copies and callers with no store use it, and it answers the same.

| Reader | What it reads | Cost now |
|---|---|---|
| a turn's walk, recall's category scene, the judges' per-session reads | one session's lists, `memberships(session)` | one range read of the store's index; the last `KEPT` (2,048) sessions read are kept, and a write to a session forgets it |
| a category's use: refusing to retire or merge one something holds, the split candidates, `ontology.list`'s counts | the counts | none: in memory |
| when each category was last held (the judge's prompt) | the newest times | none: in memory (each category's membership times, so a dropped newest one is answered too) |
| a sweep, a merge, `held_by`, `ontology.list` with every membership, the lists of one kind | every list | one scan of the store's `onto:member:` records, as the load makes |
| the sessions that hold one category, newest first (`context.history` with a category's id as its `label`) | that category's reverse keys | one bounded range read of `onto.held:<category>`, a page at a time: no scan, whatever the category holds |

## What is the same, and what moved

Every answer is the held snapshot's: the same lists, in the same key order, the same counts. Three things differ,
none of them a person's answer:

- A list the load trimmed (an entry whose category is not held) or dropped (a kind that is not held) stays trimmed or
  dropped: the snapshot holds the trimmed list and hides the dropped one, so the store's untrimmed text is never read.
- A write puts its lists in the snapshot it is checking until the store has them (`Ontology::settle`, called by the
  board after the append), so a write that puts two lists of one session sees the first when it checks the second.
- A reader that holds an older snapshot across a later write reads that write's lists, not the old ones: the store is
  the one copy. A turn's walk takes its memberships once, when it is made, and keeps them, so a turn is unchanged.

A store that cannot be read answers "no list" and warns; the held snapshot could not fail.

## How it is proved

`theseus-ontology`'s `tests_lean.rs` builds a held and a lean snapshot from the same records and asks both everything
a reader asks, after the load and after each write: lists, counts, newest times, records, merge pairs, a session's
memberships and lists, retire checks. The core's own tests run on the lean snapshot (the board loads with it), among
them the one that holds the kept snapshot equal to a restart's.

## Who holds a category: the reverse key (issue 85, 2026-12-08)

`onto:member:` is keyed by session, so "which sessions hold category C" was a scan of every list. The owner chose
(decision D1 of the data-gap plan, 2026-12-08) a reverse key written beside each membership:

- **The key**: `onto.held:<category>␁<u64::MAX - as_of_ms, 20 digits>␁<session>`, its value `{session, as_of_ms}`,
  one for each entry of a stored list. Keys sort newest filed first, then by session, as the touch index does; a page
  is one range read from its cursor (`theseus_core::ontology::held::page`). The prefix is outside `onto:` on
  purpose: every build's load reads `onto:*` and decodes each key as a record, so a key there would be read, and
  warned of, by an older build at every start.
- **Written beside each list**: `Board::write` and `Board::stage` are the only writers of a list. Each puts, in the
  list's own frame, the keys the new list adds and a tombstone for each key the old list held and the new one does
  not, the old list being the store's own record (untrimmed), so the keys mirror the stored lists exactly.
- **The mark** (`onto.held.mark`, `{version: 1}`): the keys are whole. A backfill writes it when it ends, and every
  list's frame writes it again while the keys are whole, so its position is never older than the newest list a
  build that writes the keys wrote. The snapshot's load finds the newest list's position; a list newer than the mark
  (one an older build wrote) means the keys are not whole.
- **The backfill** runs after serving (`Core::warm_ontology`), when the keys are not whole: once after the upgrade
  that brings them, and once after any start that follows a rollback. It ends the mark first; then reads the lists a
  thousand at a time and puts only the missing keys; then reads the keys a thousand at a time and ends the ones no
  stored list holds; then writes the mark. Each page is read and written under the board's writers' lock (a list
  written meanwhile is never undone), the core is held only for a page (a stop never waits on it), and it pauses
  between pages while the machine is busy. Memory is one page. A kill leaves no mark; the next start goes on, and
  puts no key twice. While it runs, a category's page says the list may be short.
- **The store format is 62.** A META key is a keyed record, and a tombstone is a record every build since format 61
  reads, so the keys need no new reader. The number moved with them anyway, on the owner's word at landing
  (2026-12-08: "if bumping helps, I don't really think we should require backwards compatibilities"): a build older
  than the keys refuses the store instead of writing lists without them. The keys' own layout is versioned by the
  mark's `version`, as the index's tables are by theirs.

### Rolling back

Restore the pre-install backup the install takes (the stopped-daemon backup, `~/.theseus-backups/<date>-pre-<sha>`),
and start the older build on it. An older build refuses the newer store as it is: its open refuses with "store at … is format 62, and this
build reads formats 2 to 61: install the newer theseusd: an older build never writes over a store a newer one wrote,
and a rollback is a restore of a copy taken before the upgrade", and writes nothing.

Going forward again from a restored backup needs nothing: the store holds no mark, so the first start of a build that
writes the keys backfills them after serving. The mark also covers any other store with lists newer than it (a
synthetic store, a store some other build wrote): the next start makes the keys whole (it ends the keys of lists
changed meanwhile, and puts the new ones).

### What it costs

On a copy of the owner's store (the install backup of 2026-12-07, format 61), a release build on the M1 Max:
the backfill read 30,628 lists and put 71,157 keys (every membership, none ended) in 927 ms, the daemon's whole
resident memory peaking at 99 MiB; a page of the topic 9,468 sessions hold took 0.02 s through the CLI. The older
build (`53ea8d933`) then opened the store, served, warned of no ontology record, left its format at 61, and filed
one membership; the next start of the new build found that list newer than the mark and put its one key in
460 ms; the start after that ran no backfill.

That run was before the store format moved to 62. With the bump (2026-12-08, the same copy, a release build on the
M1 Max): the new build served in 1.02 s, backfilled 30,628 lists and 71,157 keys (none ended) in 883 ms, and moved the
manifest to format 62; the older build (`53ea8d933`) then refused the store before serving ("store at … is format 62,
and this build reads formats 2 to 61: install the newer theseusd: …"), exit 1, no socket, the store's manifest, size
and newest file unchanged; the next start of the new build opened format 62 and ran no backfill.
