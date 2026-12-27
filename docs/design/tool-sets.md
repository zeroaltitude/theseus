# A minimal tool set (issue 132)

The owner, 2026-12-17: "Can't you use a minimal tool list with the cerebras model?" A turn's request carries every
tool its place offers, and on a small-window model that set is the biggest part of the request: about 7.8k tokens of
tool definitions in a task's request (10.6k in a direct message's), by Claude's counting rates. This build lets three
things narrow what a turn is **offered**. None of them changes what a tool may do once called: the place, its ceiling,
the gate, the approvals and the floor decide that exactly as before.

Code: `crate::tool_allow` (the set, its words, a task's record), `turn/narrow_step.rs` (where a turn's tools settle and
the calls outside the set), `profile_tool/run.rs` (`profile.run`'s list), `judge::quick` and `turn/route_step/quick.rs`
(route.v23's `reads`), and `TurnRunner::too_big` with `route_step::Weight::dropping` (the fit).

## 1. A profile's allowlist: `[profiles.<name>] tools`

```toml
[profiles.gpt_oss]
provider = "cerebras"
model = "gpt-oss-120b"
tools = ["fs.read", "fs.list", "fs.grep"]
```

- Every turn that runs on the profile is offered those tools and no other: a task's turns and a conversation's alike
  (a turn pinned with `theseus ask -P gpt_oss`, a task handed to it with `profile.run`, a turn routing moved there).
  The issue said "its tasks"; a conversation turn on the same small model has the same small window, so the setting is
  the profile's, and unset changes nothing.
- **Unset is the whole set**, exactly as before. `tools = []` offers no tool.
- **A name that is not a tool is a config error**, never ignored: `profiles.<name>.tools names "fs_list", which is not
  a tool (the tools: ...)`. Names are canonical (`fs.read`, not the wire's `fs_read`): any tool `[policy.tools]` may
  name, the chat acts, the mail tools and the few the daemon registers beside them (`tool_allow::RUNTIME`; a test holds
  that every registered tool is a name a profile may give). An MCP tool is `mcp:<server>/<tool>` of a server under `[mcp.servers]` (its
  tools are known only once it lists them, so the server is what is checked).
- A narrowed set is offered whole: nothing of it is deferred behind tool search (`[tools.defer]`), since a small set
  has nothing to hide. Its definitions are sorted by name, so the request's prefix is the same bytes every turn and
  the provider's cache holds.

## 2. A task's own list: `profile.run`'s `tools`

`profile.run` takes an optional `tools` list for the one task it starts:

```json
{"profile": "gpt_oss", "work": "List the docs folder and say what each file is for.", "tools": ["fs.list", "fs.read"]}
```

- The task is offered those tools alone, within its profile's own allowlist. The list is kept in the frame that opens
  the task (META `task.tools.<task session>`, a new key: no store format change), so every turn of the task reads it.
- **Refused, and nothing started**: a name that is not one of this daemon's tools (`fs.reed is not a tool`), and a
  name the profile's own `tools` does not offer (`the profile gpt_oss offers its turns only fs.read, fs.list, fs.grep
  (its tools), so a task on it cannot be given proc.run`).
- The hand-over's words say what the task was given ("It is offered only fs.list, fs.read.").

## 3. Jev picks the set: route.v23's `tools = reads`

route.v22's `tools` question had two answers, so a reply that needed any tool was offered every tool. route.v23 adds a
third, `reads`: the reply's tools only read a file, list a folder or search files' text, and nothing runs, writes,
fetches a page or looks at a picture. `needs_tools` stays the no-match: an unsure answer keeps the whole set.

| Jev's `tools` answer (at its 0.60 bar) | what the turn is offered |
|---|---|
| `no_tools`, history `none`/`recent` | nothing: a quick reply (issue 131, unchanged) |
| `reads` | **the read set** (`tool_allow::READS`): `fs.read`, `fs.list`, `fs.grep`; `context.history`; and the code tools that only read (`lsp::READS`) |
| `needs_tools`, or no answer at the bar | the whole set |

- **The read set is the owner's call.** It was `fs.read`, `fs.list` and `fs.grep` alone, which took the code tools from
  questions about code and the history from questions about what was said, though both are answered by reading. Since
  2026-12-27 it holds those too, where the place has them. A shell is not in it, even for a listing: `proc.run` runs
  anything. `fs.glob` and `fs.stat` also only read and could be added.
- **What that costs a `reads` request**: `context.history` is 1,248 bytes of definition and the eight code tools 7,270,
  beside the three file tools' 3,086: about 3,500 tokens more at 2.4 bytes a token (about 500 with no language server).
- The turn's `tools.used` row lists a narrowed set under `narrowed`, since such a turn loads and defers nothing.
- **Only where it saves**, as for a quick reply: on a switch to another model, or on the session's own model when its
  cache is cold. On a warm stay the request keeps its whole set, since dropping tools would change the cached prefix
  and write it again.
- Only this turn's own fresh verdict acts, from a route pack that acts; a pinned or steered turn, a late
  verdict and an unsure answer change nothing (`quick::shape_now`).
- A profile's own `tools` and a task's list narrow it further: the set a turn is offered is the place's, less what any
  of the three leaves out.

## 4. A call outside the set is refused plainly

The model may still name a tool it was not offered. Such a call is answered and not run, before the gate, in words that
say what the turn was offered and why (`TurnRunner::not_offered`). It is judged on the call as fitted (`fit_uses`), so a
name the fit maps to a tool (`bash` with a `command` runs as `proc.run`) is judged as that tool. A call a restart left
ungated is judged the same way when the turn resumes (`ToolRuntime::outside_kept_set`), by the kept set (the profile's
`tools` and the task's list; Jev's `reads` is the turn's own and is not kept):

> Not run: fs.write is not offered in this turn: it was offered fs.read only (this task's own list).

A `reads` turn adds: "if the work needs more than reading, say so in the reply, and the next turn is judged afresh". A
name that is no tool at all goes on to the gate's own "unknown tool" answer.

## 5. The fit weighs the narrowed request

The context fit (issue 131, `docs/design/quick-replies.md` §2) weighs each pick by the request as it would be compiled
for it. Since this build it also weighs the tools that compile would carry (`TurnRunner::picked`, `Weight::at`):

- the request's weight carries the bytes of its tool definitions (`Weight::tools_bytes`) and the bytes a pick whose
  profile names no `tools` would carry (`Weight::tools_base`, `TurnRunner::weight_in`): the request's own, or, where
  the turn's own profile or a `reads` answer narrowed it, the place's catalog for the turn within the task's list and
  the read set;
- each pick carries its own: its profile's `tools` at their widest (each named tool's definition in a private place's
  catalog, `allowed_bytes`), within that base, or the base;
- the difference is weighed at the **pick's own JSON figure**, apart from the census's re-estimate (tool definitions
  are JSON; scaling them by a census of mostly prose would over-credit them): fewer tools weigh less, from both the
  window's bound and the plan's minute; more tools (a task narrowed by its profile, weighed for a profile that offers
  the whole set) weigh more, with the compiler's margin on the bound. A pick is never weighed lighter than its compile.

So on the free plan's 30,000 tokens a minute, a request whose tools alone outweighed the room now fits gpt_oss once the
profile names the read set (`quick::tests_reads`).

## 6. Measured (issue 132, line 5)

2026-12-17, gpt-oss-120b on Cerebras (pay as you go), through `theseus ask --spawn <this build's theseusd> -P <profile>
--trace` on a copy of the operator's config with the judge off: `gpt_oss` as configured (the whole set) and the same
profile with `tools = ["fs.read", "fs.list", "fs.grep"]`. Three invented light tasks over invented files (list a
folder, sum a file's numbers, find a word), each run once per set, each on a fresh store (a shared one let recall
carry one run's reads into the next, which the first pass showed).

| per turn, mean of 3 | whole set | read set |
|---|---|---|
| the request, tokens (the last call's) | 6,612 | 2,843 (−57%) |
| input over the turn's calls, cached included | 13,034 | 6,359 (−51%) |
| output tokens | 96 | 155 |
| cost | $0.00463 | $0.00234 (−49%) |
| the turn, ms | 1,146 | 1,108 |
| model calls, ms summed | 1,026 | 1,002 |

Every turn ended with its answer and was right. The time barely moves: gpt-oss-120b reads a few thousand tokens in a
few hundred milliseconds, so the saving is the request's size (its tokens, its cost, and room under a plan's tokens a
minute), not its speed. One read-set run took a third call to list the docs folder. The whole measurement cost $0.04.

## 7. What is open

- Jev's `reads` answer is unmeasured (issue 11); the shape file's R cases are ready.
- `theseus why` does not yet name the narrowed set; the request (`--trace`) and a refused call's words do.
- `context.explain` and the census count the place's whole set for a profile with `tools`; the request sent is smaller.
