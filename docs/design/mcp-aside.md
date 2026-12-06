# A tool the providers cannot take is set aside (issue 71, lines 2 and 3)

An MCP server lists its tools, and Theseus offers each to the model. A provider that cannot take one tool's schema
refuses the whole request, and names the tool only by its place in it:

```
400 invalid_request_error: tools.17.custom.input_schema: input_schema does not support oneOf, allOf, or anyOf at the top level
```

The refusal is not transient, so before this change every later turn that offered the tool failed the same way, in every
private place, and the notice said neither which tool nor why. Line 1 (`mcp/schema_fit.rs`) adapts the one defect that
was seen, a combinator at the root. The two lines here cover every other schema a provider refuses.

## Line 2: a provider's 400 sets one tool aside, and the turn goes on

`mcp/aside.rs`, `turn/aside_step.rs`. A 400 that names a part of a tool's own definition (`tools.<n>.input_schema`,
`.name` or `.description`, with or without Anthropic's `custom.`) names the tool at place `n` of the request it refused.
The turn resolves `n` against that request's `tools`, and for an MCP tool:

- the catalog stops offering it, to every session, from the next request (`McpCatalog::refuse`);
- the turn leaves it out of its spec and asks again at once, as it does for an image the provider refused
  (`model_call::hide_refused`), at most 16 tools a turn (`aside::PER_TURN`), after which it fails as it did;
- the owner is told once, naming the tool and the provider's words and never its place in the request: an `mcp_changed`
  operator notice that carries `aside` (the Discord binding words it as a tool that is not offered), the ledger row
  `mcp.tool_set_aside`, its narrative line, and the daemon's log;
- `theseus mcp` lists it under its server with who set it aside and why, health's line counts it (`McpServerStatus.aside`),
  and `mcp.list` carries it (`McpListResult.aside`). Neither field is on the wire when nothing is set aside.

**The 400 is about the definition that was sent**, so a tool is set aside only if it is still offered as that definition
(`McpTool::offers_as`): a server that listed it differently while the call was in flight (a corrected one) has a tool the
refusal says nothing of, which stays offered, while the turn that sent the old one leaves it out and asks again.

It is held while the server lists the tool with the definition that was refused (`aside::definition_digest`): a changed
listing offers it again, and a restart forgets it, so the first request that carries it meets the 400 again and sets it
aside again. Nothing else is read this way: a 400 about anything else in the request (`tools.2.cache_control`, a
message), or about a built-in tool, fails the turn as it did.

**Every word that says a tool is not offered is one line, bounded, and masked of every value Theseus keeps, whatever
the server's sign-in** (`McpTool::masked`): the provider's words, the check's reason, and the tool's own name, since a
server chooses its tools' names and its schema's fields and the provider echoes some. A reason is at most 300 characters
and each name in its path 40; what is remembered of tools already said is a digest each, and at most 4,096 of them.

**A tool whose own definition holds a value Theseus keeps is withheld whole.** A name made of a value is changed on its
way to a wire name (`=` is no character of one; a long one is cut and a digest added), and a reason quotes a field one
line and cut, so what is left of the value matches nothing to mask and shows most of it (the review of round 2). So where
anything the server said of the tool (its name, the canonical and wire names, its description, every key and value of its
schema) holds a value, in the form the server wrote it (`McpTool::holds_a_kept_value`), no word derived from it is
shown: the tool is `(withheld)`, a digest of its definition stands for its wire name (`mcp__<server>__withheld_<digest>`,
which is not the name the catalog calls it by), and the reason is `not shown: its definition holds a value Theseus
keeps`. It is still set aside, counted and listed. A part of a value is not a value: the masker matches whole values
and their encodings, so a name made of a fragment of one is shown, as it is wherever else a server's own names are shown.

**A listing says a bounded few.** A server may list thousands of tools the providers refuse. One listing says the first 20
of a server as a row and a log line each, the owner is told once with the number of the rest, and `theseus mcp` lists
every one (`aside::SAY_MAX`).

## Line 3: the listing is checked when it is listed

`mcp/schema_check.rs`, called by `McpBoard::rebuild` on the schema each tool would be offered with (`fit`'s). A tool
whose schema `check` says no to is left out of the catalog with the reason, said once (log, row, one notice a server
that counts its others), and shown by `theseus mcp`; a listing that passes offers it again.

**Every rule is one the provider was seen to enforce.** On 2026-12-06, 753 invented schemas, one defect each, were sent
to Anthropic's token-count endpoint (`POST /v1/messages/count_tokens`, which costs nothing) as the middle one of three
tools, and the answer of each was written down: `crates/theseus-core/tests/fixtures/mcp_provider_schemas.json`. The
check's first test runs over every one, both ways: it takes every schema the provider took, and refuses every one it
refused but those of other dialects. To read the provider again, send each `schema` as a tool's `input_schema`, write
200 or 400 beside it as `accepted`, and run `the_check_takes_what_the_provider_took_and_refuses_what_it_refused`.

What the provider enforces, which that fixture shows:

- the root is an object with `type` exactly `"object"`, no `oneOf`, `anyOf` or `allOf`, `properties` an object (or `null`,
  and every `null` at the root is read as absent), and `required` a list of names;
- **the root's property names are 1 to 64 of `A-Z a-z 0-9 _ . -`** (nested names are free). A name with a space or a `$`
  (`$filter`) refuses the request;
- **the schema nests at most 64 levels of objects and arrays**, the root the first (the request itself, 127);
- `$schema`, when it is there, is one of 20 URIs: draft 4, 6, 7, 2019-09 or 2020-12, over `http` or `https`, with or
  without a closing `#`;
- below the root, **the schema is read as JSON Schema in the dialect it names, 2020-12 by default**: each keyword holds
  the kind of value its metaschema says, in every place a schema can sit (`properties`, `$defs`, `items`, `anyOf`, `not`,
  `if`, `prefixItems`, ...) and nowhere else (not in a `default`, `const`, `enum` or `examples`, nor under a vendor's key).

**What it does not do.** A schema that names another dialect is read for its root alone, since draft 4, 6, 7 and 2019-09
differ from 2020-12 keyword by keyword (`items` as a list, `exclusiveMinimum: true`, `required` of one name or more, ...),
and the provider reads each by its own metaschema. The check's first test names the 18 such cases the check takes and the
provider refuses. A pattern is never compiled, and a format is never checked: the provider does neither. Any refusal the check
did not foresee is line 2's: the turn that meets it sets the tool aside then.

## Choices

- The set-aside is the catalog's, not a session's: a provider's refusal of a schema is about the schema, and every
  session that offers it meets it. A session on a provider that would take the tool loses it too, until its listing changes.
- A listing check leaves a tool out; it never repairs one (the root combinator's merge, line 1, is the only repair).
  A repair of a defect it can read, such as `required: true` in a field, would offer the model a schema the server did not
  write.
- The notice reuses `mcp_changed` with `aside`; no new operator kind.
