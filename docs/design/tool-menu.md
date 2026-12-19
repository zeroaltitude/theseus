# Three groups loaded, a menu for the rest, and Jev's picks (issue 137)

The owner's design of 2026-12-19, after issue 135's measurements: "the fresh context-beginning default should be that
commands, files, and look should be fully loaded"; every other tool is listed by group and name; Jev picks what each
turn needs; "We never repeat a tool that the model already has seen"; loading is native everywhere ("let's just use way
1 for everything"). Live on landing: "Yes, let's get that moving right away, I want to see how it works".

## What a fresh context loads

- **Three groups in full**: `[tools.defer] always_loaded = ["files", "commands", "look"]`, wherever the place rule, a
  ceiling and policy allow them, plus `tools_find` and `tools_describe` (the `tools` group, which never hides).
- **Nothing else by default.** No place has a standing set (`PlaceKind::defaults` is empty everywhere), nothing is
  admitted for every private turn (`always_admitted_private = []`), and the ledger's use loads and hides nothing
  (`learn = false`). Over 30 days (525 turns) the commands were called in 57% of turns, the files in 31%, the looks in
  10%; the reminders in 6%, the tasks in 5%, the history in 3%.
- **One exception, measured**: Theseus's own self-improvement turns (an author `self:*`) load the `self` group. Those
  sessions called it in 58 of their 123 turns (47%), and every one of its 16 misses was theirs; no other session called
  it once.
- What still admits a group for one turn, as before: the plan group in plan mode, the tasks for a turn with no person's
  input and for a pursuit's own session, and a group a message names by a tool's name (`want::named`, a model without
  the provider's tool search).

## The menu

Every other tool the place may use is named in the tools note, in the cached front: one sentence, then one line a group,
`group: name, name, ...` (`tools_defer::menu`). The groups and the names are sorted, from the place's kept catalog, so
the menu is byte-stable and changes only when the catalog does. A name carries ten words or fewer only where the name
misled: on 276 invented requests over 138 tools a small model picked wrongly from the name alone and rightly from ten
words for the 40 tools in `menu::GLOSS`. The ten words are `tools_defer::terse::SHORTS`'s line where there is one, else
the description's first clause cut to ten words. The loaded groups, `other`, `tools` and the groups listed in brief are
not in it.

The sentence: a listed tool loads when it is named to `tools_find` (`{"names": [...]}`) or `tools_describe`, for the
rest of the conversation, and is called in the next step. `tools_find`'s query form is as before.

## Jev's picks (`tools.v1`)

- **One Choice a prompt**, asked at the inbound point beside the route pack, for every model: the options are every
  tool the place may use (at most 254, the place kind's most used groups first, then by name; `tools_find` and
  `tools_describe` are not options), each meaning the first sentence of its description (200 characters at most), and
  the pack's own `none`. The state is the message alone.
- **The rule** (`tools_defer::picks::chosen`) reads the probabilities, not the choice: the tools at `pick_floor` (0.05)
  or more, most probable first, until their sum reaches `pick_cut` (0.90), at most `pick_max` (5). `none` counts toward
  the cut and is never a pick. None at all when route's `tools` answer says no tool at its act bar (0.90).
- **Chosen on the 276 saved requests** (Jev 1.13, the pack's wording and `none`): the wanted tool is in the three
  groups for 48 of them (17%); with the rule it is loaded for 93.5% of requests overall and 92.1% of those outside the
  three groups, at 1.70 picks a request. A floor of 0.10 gives 92.0% and 1.46 picks; a cut of 0.99 with a floor of 0.02,
  96.0% and 2.41. Jev's top-1 was 82% and its top-5 96%.
- **Inside the existing wait.** A turn the route pack routes takes the answer once the route's own wait ends (its first
  compile, then at most `[routing] max_wait_ms`); if the picks add tools the tools settle again and the turn compiles
  again before its first request, as a late raise of the ceiling does (`tools_behind`). A turn with no route wait waits
  for the picks at most `[routing] max_wait_ms` from the inbound point. Late or failed: the menu alone.
- **families.v1 does nothing while this is on** and is off by default (`judge_families = false`): it judged whole
  groups for a model without tool search, and a yes loaded every tool of the group. It is not retired in this build,
  since retiring it would remove its tests (a keel finding).

## Loading is native everywhere

- **Without the provider's tool search** (gpt-oss on Cerebras, GLM, every OpenAI-chat model): a picked or named tool
  joins the request's tools. The list is the base groups' tools, sorted, and then every other tool in the order the
  session loaded it (`Loads::appended`): a new one is appended at the end, never sorted in. On Cerebras a tool appended
  at the end kept 36% of a 12.7k prompt cached, one inserted in name order 5%. The rest of the cache cost is accepted.
- **With it** (Anthropic): the tools array never changes for a load. The harness writes its own `tools_find` call
  naming the picks, and its result, into the turn before its first request; the render carries a `tool_reference` for
  each named tool beside the result's text, which surfaces the deferred tool where it stands. A `tools_find {names}` or
  `tools_describe` the model makes carries them the same way. Measured live on claude-haiku-4-5 (a 10.8k prefix): the
  synthetic pair kept 100% of the cached prefix and wrote 157 tokens (the pair and the expanded definition); flipping
  one tool's `defer_loading` rewrote 100% of it. The server's BM25 search tool is not needed for this, and a
  `tool_reference` outside a `tool_result` is refused (400).
- **Once loaded, loaded for the session, never sent twice.** Every compilation records the tools loaded one by one
  (`Manifest::appended`, `referenced`); an append, a new turn's chain, a recompile and a compaction all start from that
  record, and the daemon keeps the same list in memory beside it. A pick already loaded loads nothing new. A tool a
  request without search loaded is sent whole by a request with it.

## Records

The turn's `tools.used` row carries, each only when there is one: `loads` (each tool loaded one by one this turn, `by`
`jev` with its probability `p`, or `find` / `describe` when the model named it), `already` (what the conversation had
loaded that way before), `called` (the tools called, by name) and `described`. The searches and misses are their own
rows, as before. `theseus why` reads the row and says which tools the turn loaded and why.

## Budgets

The first-request budgets (`first_request::{CLI_TASK,DM,CHANNEL,HEADLESS}_TOKENS`) are keel-held. A fresh context's
request on the default config (`theseus census`, Sonnet) came to 12,774 tokens in the cli, a task, a headless run and
the DM, and 2,692 in a shared channel (from 9,928, 9,928, 11,189, 12,733 and 9,880). The DM and the channel shrank or
held, as they dropped their standing sets; the cli, a task and a headless run had none to drop, and the looks
(1,878 tokens) and the menu (about 584) put them over 10,800 and 12,200. By the owner's signed raise, the rule the
budgets follow (a tenth over today's figure, to the hundred) makes `CLI_TASK_TOKENS` and `HEADLESS_TOKENS` 14,100;
`DM_TOKENS` (15,000) and `CHANNEL_TOKENS` (9,700) are unchanged.

## Edges

- **A quick reply** offers no tool, so its header leaves the menu out (`menu::without`): its request is what it was
  before the menu.
- **With deferral off** (`[tools.defer] enabled = false`, the rollback) nothing is hidden, so there is no menu, and
  `tools_describe` is offered only where a tool is listed in brief, as before.
- **Without the provider's tool search** a tool once in the request's list stays there for the session, whatever put
  it there: a wake's tasks too, which a person's next turn dropped before. With the search, the array never changes,
  and the wake's tasks are deferred again at a person's turn as before.
