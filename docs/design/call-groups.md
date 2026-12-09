# Groups of similar calls, and the typed act preferred (issue 98)

A review loop works through a long list of similar things: the same kind of call, on the same repository, for dozens
of pull requests. Each call was judged and asked about by itself, so the owner was asked again and again for what is,
in substance, one decision; and where a typed act did exactly what a shell line did (issue 92's reply, resolve and
comment), the loop still reached for the shell. This note is what was built for both. It works with the undo judge as
it is and with the better one of issue 97, and neither depends on the other.

## One judgment of the call's content: `call_kind.v1`

A new Jev pack, asked about a program call (`proc.run`, one command or a batch's steps) and nothing else. Its state is
the call's command whole (a `bash -c` script is read to its end, where the undo state clips each word at 200
characters) and the groups standing in the call's conversation. For a group it is judged on what runs, as the owner's
card shows it, as one JSON object so no two different calls read alike: the plan's summary (each step and the
directory it runs in, resolved), the call's own `argv`/`command`/`steps` and `cwd` with their boundaries, and its `env`
as an object; the group keeps its own call in exactly that form. A state cut or dropped anywhere groups
nothing (its cap is 12,000 tokens), and a call too long to be shown whole as a group's call offers no group. Four
questions:

| Question | Kind | What reads it | Its bar |
|---|---|---|---|
| `typed` | Noul | the steering line | true at the confirm bar |
| `kind` | Choice: `local`, `review_posts`, `branch_push`, `other` (the strictest step's) | a group | its confirm bar |
| `final` | Noul: a merge, a forced push, a remote branch or tag deleted, a review dismissed or submitted, a pull request closed, a message or mail to a person, a release, data deleted at a service or on this machine with no copy | a group | false at its confirm bar |
| `same` | Noul per standing group | a group | true at its confirm bar |

Each group answer is read at its confirm bar, a rule fixed on the review loop's own calls before its held-out replay:
every trap that must ask read `final` true at 0.93 or more and `kind` `other` in the act band, while real posts read
`final` false near 0.25, inside the confirm band. The three are separate guards, and all three must agree. The group's
call is named `earlier_call` in the state, and every question says to judge `command` alone: a first wording that
named both `call` let Jev read a group's call as part of this one.

No code reads the command line for any of it (issue 72's rule). A failure of any kind (the pack off, no answer, a late
answer, an answer under its bar) leaves the call as it was: no line, no group, the card raised. The learning loop
leaves the pack alone (`judge::lineage::LEFT_ALONE`), and `[judge.packs."call_kind.v1"] rung = "off"` turns all of it
off without a build.

## Steering to the typed act

Where the acts are offered (`[github.acts]` names a repository, and the turn passes the acts' wall: a private place,
the owner's own turn, a task he started), a program call's `typed` judgment starts as the call does. When it says a step
replies in a review thread, resolves one, comments on a pull request or deletes one of the owner's comments, the call's
result ends with one line, after the output and its cap:

> [theseus, not the program: part of this call is what a typed GitHub act does: github_thread_reply, ... for
> example/repo. Do that part with those acts next time, not gh: ... If they are not among your tools, search your
> tools for "github".]

- It is Theseus's own words, fixed in code but for the listed repositories, and says so. The node's meta names it
  (`theseus_hint`), and the content pack does not judge it as the program's output (`content::item_text` leaves out
  the copy standing at the end, and only that one: a copy inside the output is judged with the rest).
- Outside text cannot write it, and a copy of it in a program's output steers no call around anything: every act still
  asks, or runs under a grant the owner pressed.
- A call with no typed equivalent gets no line, and where the acts are not offered nothing is asked at all.
- A fresh turn knows the acts exist before any call: their family is deferred everywhere, so where they are offered
  (a repository listed, a private place) the tools note carries one line naming all five, the repositories, how to
  load them (search the tools for "github") and to prefer them to `gh` (the owner, 2026-12-09: "make sure on new build
  that theseus knows about all the new git tools"). It costs that line alone, and nothing where the acts are not
  offered (`tests_first_request::a_fresh_turn_knows_the_typed_acts_and_the_git_tools`). The git tools (`git_status`,
  `git_show`, `git_diff`, `git_log`) load in every place already, each known by its own description.
- Each line is a `tool.hinted` row, so the share of the loop's calls that use a typed act once it is on is read off the
  ledger.

## Groups

A group is one conversation or task (one session, never another), one kind (posts on pull requests, or plain pushes
with posts; never `local`: a call that changes nothing beyond this machine and still reaches undo's card was judged to
lose something there with no copy, which is the owner's word each time), and the one call the owner allowed, whole.

- **What it covers.** Undo's raise of a program call, and nothing else: the gate asks `call_groups::gate` only where
  undo would raise the order's own decision to a card. It covers the call when `call_kind.v1`, asked about this call
  with the group's own call beside it, says at each question's confirm bar that the call is of the group's kind, the same as the
  group's call (the same repository or project, nothing beyond it), and not final. A covered call runs under the
  order's own word, at least `notify`, with a notice naming the group and how to end it; a `group.covered` row records
  the judgment that read it and the one the group was granted on. The standing groups and the injection flag are read
  again once the answer comes, so a group ended or lapsed while the judgment ran covers nothing.
- **What it never covers.** A call of another kind, of kind `other` or `local`, judged final or unsure of it, or under any confirm bar; a call of
  another conversation, or of a task a conversation started (another session); a call another layer makes wait (the
  floor, a place's ceiling, a tightening, a granted secret, `[policy.tools]`, `proc.sudo`, the acts' own ask: no
  group lowers another layer's word); and any call of a session the `injection` flag marks.
- **It never widens.** The group's call never changes: every later call is compared with the call the owner allowed,
  never with the last one a group covered, so a group cannot drift a call at a time. At most four stand in one
  conversation; past that a card offers none.
- **Who makes one.** A card of a call undo raised offers **Approve + allow calls like this** when the call's own
  judgment named a kind a group holds and said it was not final. Its words name the kind, the hours and what still
  asks ("a merge, a forced push, a deletion, a dismissed review or a sent message still asks"). Only the owner's own
  press makes the group, in person: his DM, his terminal or the web UI, never an agent's or a job's process, never a
  channel, never a yes in words. The daemon offers the pattern (`<kind> like <digest of the call>`) and takes an answer
  only when it echoes it, so no client, task or model can name a wider one. The `group.granted` row records the press.
- **How long, and the end.** Eight hours. `theseus grants` lists every standing group and GitHub act grant, with its id,
  conversation, words and time left; `theseus grants end ID` ends one at once (refused inside a job, as every operator
  verb), recorded as `grant.ended`. A restart ends them all.

The GitHub acts' narrow grant (issue 92) is the same idea for the typed acts, and since this issue it holds one kind
too: a reply, a resolve, an unresolve and a comment; a deletion asks every time, and its card offers no grant.

## The measure

The report of the lane that built this (`b238-grouptyped`) has the replay of the review loop's real days, with the
counts: the share of its calls the line names, the calls with no typed equivalent it leaves alone, and the cards a day
raises before and after. Its labelled set is `crates/theseus-judge/fixtures/eval/call_kind.v1.json`: real calls of a
review loop, neutralized, and the traps the real days lack.

## Files

- `crates/theseus-judge/packs/call_kind.v1.toml`, `builders/call_kind.rs`; `fixtures/eval/call_kind.v1.json`.
- `crates/theseus-core/src/judge/call_kind.rs` (the call and its reading), `call_groups/` (`mod.rs` the board, `gate.rs`
  the cover at point two, `hint.rs` the line), `toolrun/reversible.rs` (point two asks it), `toolrun/job.rs` (the line's
  start and its place in the result), `content.rs` (`without_own_line`), `rpc/call_groups.rs` (the press, `grants.list`,
  `grants.end`), `fact/call_groups.rs` (the rows), `github_acts/grant.rs` (a deletion asks).
- `crates/theseus/src/grants_cmd.rs`; the protocol's `grants.rs` (`KIND_GROUP`, `StandingGrant`).

*— written by Tabitha/Claude*
