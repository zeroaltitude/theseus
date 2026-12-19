# Tools listed in brief, and `tools_describe` (issue 135)

The owner's request (2026-12-18): the rarely used tool groups should always be listed, each tool in ten words or
fewer, never hidden, and the full text of any tool should come from a describe tool. The aim is one mechanism for
every model, so that no model (gpt-oss first) needs a holdout list of its own.

## What it is

- **`[tools] terse`** names tool groups: the deferral's families (`files`, `mail`, `aws-s3`, `mcp:<server>`;
  `theseus tools` lists them, and `tools_defer/family.rs` holds the table). A group named there is:
  - **always offered and never deferred**, in the request's normal tool field;
  - **listed in brief**: each tool's description is cut to ten words or fewer, and every parameter's description,
    title and examples are dropped. The schema's structure stays whole: types, `required`, enums, nesting, `items`,
    `additionalProperties`. A property's name is never dropped, even one called `description`.
- **The line in brief** is, in order: the tool's line in `[tools] shorts` (by its name, `gmail.send` or
  `mcp:<server>/<tool>`, or its wire name), else its line in `tools_defer::terse::SHORTS` (28 hand-written lines,
  for tools whose first clause is over ten words), else the automatic cut: the description's first clause (to the
  first full stop, colon, semicolon, opening parenthesis or dash), and of that the first ten words, ended with "…"
  when it was cut.
- **`tools_describe {name}`** (the tool `tools.describe`, family `tools`) gives the full description and parameter
  text of one tool, or of every tool of a group:
  - a group's name gives each of its tools; a tool's name may be its wire name (`gmail_send`), its name
    (`gmail.send`) or an MCP tool's (`mcp:<server>/<tool>`);
  - each parameter is one line: name, type (`string`, `array of string`, `one of "a", "b"`), whether it is
    required, and its own description; an object's fields are listed under it, two levels deep;
  - a name that is neither gets the list of the place's groups, each with its count of tools.
- **The tools note** carries one sentence when the place's catalog lists a tool in brief: "Some tools are listed in
  brief (ten words, no notes on their parameters): call tools_describe with a tool's or a group's name before you
  use one you are unsure of."

`tools_describe` is one tool for every group, not one per group: 45 describe tools would cost about 4,500 tokens of
definitions on every request, and `aws_describe` is already a real AWS tool.

## Where it happens, and what does not change

- **The cut is made once, where a place's catalog is built** (`toolrun/catalogs.rs`, `definitions_for`). Every
  path that offers tools starts from that catalog (a turn's spec, a narrowed set, the census, `context.explain`, the
  keep-warm read), so each offers the same bytes. The catalog is sorted and kept per place, so the prompt cache holds
  from one turn to the next.
- **What is offered at all is decided first, as before**: the place rule and the place's ceiling build the catalog,
  policy and a profile's allowlist (issue 132) narrow it, and only then does a tool's line matter.
- **A terse group is outside the deferral** (`turn/defer_step.rs`, `Deferral::terse`): the board never weighs it
  (`known` leaves it out), Jev is never asked about it, a message that names it admits nothing, and `resolve` never
  hides it, by either mechanism (`defer_loading` and the tool search, or `tools_find`). Its tools ride past the place's
  tool-loading budget by exactly their own size; no learned family is demoted for them, and nothing else about what
  loads moves. A call to one counts as use in `tools.used`, as any call does.
- **`tools_describe` reads the place's own catalog before the cut** (`ToolRuntime::describe`), so it never shows a
  tool the place may not use: in a shared channel it knows the shared place's tools alone. **It is offered where the
  place's catalog lists a tool in brief, and nowhere else**: with `terse = []` a place's catalog, and so every request,
  is byte for byte what it was. Offered everywhere, its definition (about 114 tokens) took the shared channel's first
  request to 9,788 tokens against its keel-held 9,700 (the gate's `bench turn`), and buys nothing where no
  description is cut. Where it is offered it is a public tool and a local read; no default first request loads it, so
  `first_request::ALWAYS_LOADED` does not name it. A place with a ceiling is offered it only where its ceiling names it: the ceiling
  is the owner's own list of what the place gets, and is never widened.
- **A coding place** (build 263, `docs/design/code-intelligence.md`): a private place whose session has edited code
  or run a build lists the `code` family in brief as if `terse` named it (`Terse::at`), through this same path: the
  catalog's cut, `Deferral::terse` and the note. A fresh session never is one, so no first request moves.
- **A chat act** (`chat_answer_question`, `project_item_add`, ...) is never cut: it is offered per turn, where it
  applies, and its description says what waits in that conversation now. `tools_describe` says so for one.

## The default is empty, and why

The owner asked for the rarely used groups by default (30 days, 554 turns with a `tools.used` row: the AWS families
1 turn, routines 2, helpers 1, and none for mail, calendar, code, terminals, docs, projects, extensions, mcp-restart,
plan, card, channels, prompt-files, ask, sudo, classifications and owner-runs). Listed in brief, those 66 tools are
about 23,000 bytes of tool JSON: about 9,700 tokens at Claude's 2.4 bytes a token, and 4,600 at gpt-oss-120b's 5.06.
Each place's first request has a budget in `first_request.rs` (cli and task 10,800 tokens, DM 15,000, channel 9,700,
headless 12,200, when this was built; cli, task and headless 14,100 since issue 137), which the census and `bench turn` hold and the keel guards: raising one is the owner's signed change.
The list does not fit under them, so the build ships the mechanism with `terse = []`, and the list is one config line
(the template's commented `terse`). Making it the default is the owner's call, with the budgets' raise beside it.

## Tests

- `tools_defer/tests_terse.rs`: the cut, the schema without prose (a property named `description` kept), a
  hand-written line over the cut and the config's over both, the same bytes every time, every line in `SHORTS` ten
  words or fewer and sorted, the config's check, and a terse group never hidden by either mechanism.
- `tools_defer/tests_describe.rs`: a group, one tool by each of its names, an unknown name, a call with no name.
- `tests_terse_offer.rs`, through the whole core: with no terse group the request is as before, with no
  `tools_describe` (the request goldens of `tests_private_view` and `tests_view_compile` are unchanged by this build);
  with one, its tools are offered in brief by either mechanism, beside `tools_describe`, and the note says so; the
  request's tools are the same bytes on a second turn; `tools_describe` gives a terse group's full text; a shared
  place's `tools_describe` does not know a private tool.
