# The history tool's label filters (issue 86, the data-gap plan's lane 5)

`context.history` is the one way the agent looks back. Its reads carry no label by default: every partition is
searched, imported or not, partner or not (the owner's D4, 2026-12-08: "global by default"). These filters let a
call keep one partition in, or out, when it wants. They are for **reads only**: nothing here touches a training
path, and no dataset is ever built from what a read returns.

## The arguments

| Argument | Reads | Does |
|---|---|---|
| `exclude` | every read | leaves out what holds any of the named labels |
| `include` | the import search only | keeps the imported conversations holding at least one of the named import labels |
| `source` | the import search only | keeps one import source's conversations |
| `notes` | a read of its own | the agents' own notes, one agent's or every one's (`"*"`): newest first, or searched by `words` (build 319) |
| `label` (with `place: "import"`) | the import search | keeps the conversations that hold the category (an id or an exact name, as a category read takes it) |

A name is one of Jev's content labels (`personal`, `secret`, `confidential`, `injection`) or an imported
conversation's label (`personal`, `company-confidential`, `partner-confidential`, `public`, `partner` for any
partner, `partner:<name>` for one codename, `credential-redacted`). Names are read in any case, in one string
separated by commas or spaces, or as a list. `personal` is both a content label and a sensitivity, and names both.
`include` takes import labels only.

## What they cannot do

- **They only narrow.** An exclude only deletes: with the same selectors, words, span and cursor, every hit an
  excluded call returns is one the call without the exclude returns, and none holds an excluded label. It is applied to each hit, never to the catalog's list of sessions: it can leave sessions out of the search's
  window (the newest 500 of a book's, a topic's or a span's, the newest 2,000 filed under a category) and never lets
  an older one into it; when it leaves out some of the best hits the page says fewer are shown. `include`, `source`
  and `label` are selectors, as `book` is (an intersection of the logical search domain, taken before the bounded
  selection): they choose the sessions before the window is cut, so `source: "wiki"`
  searches the newest wiki conversations, not the wiki ones among the newest. A filter that holds nothing it knows
  is an error, never a no-op: a name the tool does not know is refused with the list of names; `source` and `include`
  on a read that is not an import search, or beside an `open`, are refused (they would narrow nothing, and so read
  wider than asked). An empty string is no filter.
- **An exclude beats an include.** A label both included and excluded is left out.
- **A read that cannot tell leaves the item out.** A record that fails to read counts as holding the label.
- **Erased tags stay gone.** An erased import is not listed by the catalog, a category's page does not list it
  (`exclude::erased`), its nodes are tombstones, and a hit is checked again against its session's own record
  (`erased` is refused).
- **A category holding no imported session reads nothing**, never every session (`import.sessions` reads an empty
  list of ids as "all", so the list is never sent empty).
- **No default.** With none of them, nothing is left out. The partner label is the only guard when a call wants
  one partition; it works as an include (`include: "partner:x"`) and as an exclude (`exclude: "partner"` or
  `"partner:x"`).

- **`notes` goes with what narrows an import search** (`label`, `include`, `exclude`, a span) and is refused beside what reads
  something else (`open`, `raw`, `source`, another `place`). An agent no note is held of is refused with the names there are.

## Where each one is applied

- **The import search** (`history_tool/imports.rs`): `label` resolves the category as `category::resolve` does
  (the newest 2,000 sessions that hold it, from the reverse keys); `source`, `label` and the labels go to
  `import.sessions` (`import/catalog.rs`, `Narrow`: the include labels), which lists the sessions the words are
  searched in (`memory_lookup.rs`, the newest 500 of them: the page says so when it cut); every hit is then read
  against its own session record and dropped when it fails any of them (the exclude among them), whatever the
  catalog said. A message carrying an excluded content label is dropped too.
- **The agents' notes** (`history_tool/notes.rs`): source `agent-notes` and the agent are selectors of the catalog
  (`Narrow::agent`), as `source` is; each note is read again against its own session record, as a hit is.
- **An exchange page** (`page::Lens::opens`, the one test of a page, a category's lines and an open): an exchange
  is left out when its turn is touched under an excluded content label's root, at the time it is keyed under
  (`item_labels::at`) or at its start, or when any record of its messages or its reply carries the label. A label
  the owner removed still leaves the exchange out: an exclude never reads a removal as a reason to show more.
- **A category's page** (`category.rs`): a session line is left out when its imported labels hold an excluded
  label; exchanges as on any page.
- **An open of a session** (`session.rs`): an imported session an exclude names reads as "no session can be
  opened here"; a message carrying an excluded content label is left out and counted ("Left out: ... messages your
  exclude leaves out").

The page says what it left out (`, leaving out <names>`) and what it kept (`, keeping only <names>`).
The MCP server's `context_history` takes none of them and has no default exclusion.

## Cost

`source`, `include` and `exclude` are three more string fields in the tool's schema, and the description names
`label`, `source`, `include` and `exclude` in one clause: measured in the DM's first request as a handful of tokens
(`DM_PERSON_TOKENS` in `tests_tasks_wake.rs`), well inside the budgets, which are untouched.
