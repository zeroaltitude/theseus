# Typed GitHub review acts (issue 92)

A task that works through a review bot's comments used to reply, resolve and re-request review with `gh` in a shell.
The undo judge (undo.v2) sees a shell line, cannot tell that a reply can be deleted or a thread unresolved, and judges
the line `irreversible_final`, so the owner pressed Approve once per batch, dozens of times a day. Since issue 72 no
decision reads a command line, so a shell line cannot be granted narrowly either. The fix is typed acts that carry
their inverse: the judge can say what is true of each, and a grant can name them.

## The acts

| Act (wire name) | What it does at GitHub | Its inverse |
|---|---|---|
| `github_thread_reply` | a reply in a pull request's review thread (`PRRT_...`) | `github_comment_delete` of the reply |
| `github_thread_resolve` | marks the thread resolved | `github_thread_unresolve` |
| `github_thread_unresolve` | marks it unresolved | `github_thread_resolve` |
| `github_pr_comment` | a comment on the pull request's conversation (`@bot review`) | `github_comment_delete` of it |
| `github_comment_delete` | deletes one of the owner's own comments (`IC_...`, or a review reply `PRRC_...` with its thread) | its words posted back: `github_pr_comment`, or `github_thread_reply` in its thread |

**`github_read`** (issue 174) is the one read beside them: an issue or a pull request by its number, its text, newest
comments, reviews and threads with the ids the acts take. It is offered with the acts and behind the same wall, reads any
repository the token sees, asks nothing, and its result is always marked as outside text. A shell line is not read for
`gh`, so this is the marked way to a stranger's words (`docs/design/outside-text.md`).

An act that changes nothing (resolving a resolved thread) says so and has no inverse. A merge, a force-push, a branch
delete and a dismissed review have no inverse: they are not acts, and stay shell commands under today's approval.
Deleting a thread's first comment is refused (posting it back would not begin the thread again), and so is a comment
the owner did not write.

Each act takes `repo` (`owner/name`) and `pr`. Before it changes anything it reads what it names (the thread, the
comment) and checks it is on that pull request, so a call cannot reach a thread of another pull request while naming
the one the gate and a grant judged.

## The token stays with the daemon

The daemon calls GitHub's GraphQL API itself (`github_acts/api.rs`), with the token `[github] token_secret` names. It
reads the token from the secrets board for each call and puts it in one place, the `Authorization` header, marked
sensitive. No job is started, so no job is handed it. Every text an act returns (its result, GitHub's words in an
error) is scrubbed of every secret value the board holds, and a text to post that holds one is refused before
anything is sent. The `[broker]` grant of `github_token` to `gh` (the template's example) is unchanged: it is the
owner's own setting, for his shell use, and these acts do not use it.

## Only where, and only whom, the owner says

- **`[github.acts] repos`**: the repositories the acts work in. Empty by default, and then no act is registered, so
  none is offered. A call naming another repository is refused at the gate, before any card, and GitHub hears
  nothing. A change Theseus proposes to the table is **the owner's own press of Approve, with no authenticator code**
  (issue 94), by the same rule as the work hosts, AWS and budgets (`config_change/press.rs`; `docs/settings.md`,
  "Hosts, AWS, budgets and the GitHub acts: your own press"; the work-hosts design's §1.4): his press in a DM, at his
  terminal or in the web UI counts; a yes in words, an agent's or a job's answer, and a press in a channel stay
  refused; one press writes exactly the change the card shows, only while the file is the one it was made on. The card
  names the setting and the repositories added and removed. The table stays sensitive (`GITHUB_ACTS_REASON`); only
  `endpoint`, an address, keeps the code beside the press. The owner editing his own file is untouched. So no one
  hand-edits the file, and Theseus can say what is switched on (a read of the setting, `config.show github.acts`,
  whose answer carries the setting's own description) and propose the change in one step.
- **The owner's own turns, and tasks he started**: a private place only he writes in, no agent's or job's input, no
  other participant's turn (a guest's, a bot's), the operator's principal; in a task, one whose record says the owner
  started it (not self-started). Refused at the gate otherwise, before any card.
- **Shared places** are not offered the acts at all (they are not public tools).
- **The card** of an act is approved only by the owner in person, as a sudo card is (`rpc/grants.rs`,
  `judge_github_card`): never an agent's or a job's process, never from a channel; since an act speaks as his GitHub
  account.

## undo.v2 is not asked

Code decides (`github_acts::undo_verdict`): every act is `reversible`, judgment `code:github-acts`, because its inverse
is another act. The pack is never called for one, so it costs nothing and never holds or raises one. The act's
`github.acted` ledger row records what it acted on, the verdict, and the inverse call (tool and input). The result
names the inverse on its last line (`Undo: github_comment_delete {...}`), so when the owner says "undo that" the
model calls it; it is an act like any other, under the same gate and grant.

## The narrow grant

Each act's call asks, at every enforcement and mode, unless a grant covers it (`github_acts/grant.rs`, the gate's layer
after the routine's). The card's second button, **Approve + allow for this PR author** (`approve_grant`), approves the
call and allows, for 8 hours:

- the four acts that post or resolve, and nothing else (no shell line, no other tool); since issue 98 a deletion is
  another kind of call, asks every time, and its card offers no grant;
- in that card's repository;
- on pull requests that the card's pull request's author opened;
- in that one conversation or task: a task it starts is another session, and gets nothing.

A covered call runs at `notify`, with a notice that names the grant. The daemon builds the offer itself (the pull
request's author is read from GitHub at the gate) and takes an answer only when it echoes that offer's pattern, so no
client, task or model can widen it, and nothing but that press writes a grant. Only the owner's own press makes one:
from his DM, his terminal or the web UI, never an agent's process or a channel. A grant never lowers the floor, a
place's ceiling, a tightening, a granted secret, a session that carries the `injection` flag, or a `[policy.tools]`
line the owner wrote for an act. A restart forgets every grant (the next call asks); the `github.granted` row records
each press. The routines' grants never name the acts. `theseus grants` lists the standing ones and `theseus grants end
ID` ends one at once (issue 98, [call-groups.md](call-groups.md)), which also steers a shell line that does an act's
work to the act.

## Outside text

Every act's result, and every error that quotes GitHub, is outside text marked `github:<owner/name>#<pr>`: GitHub's
copy of a posted text and its error words are shown to the model as outside text, judged by content.v4 and labelled
as any page is. A review comment's words never become an instruction: they reach the model only as outside text, a
flagged session's calls are not covered by a grant, and every act is still bounded by its listed repository and its
pull request.

## Files

- `crates/theseus-core/src/github_acts/`: `mod.rs` (names, the wall, the verdict), `api.rs` (GraphQL, the token),
  `tool.rs` (inputs and plans), `run.rs` (each act, its checks and inverse), `read.rs` (`github.read`), `grant.rs` (the board, the layer, the
  offer); tests `tests.rs`, `tests_core.rs`, `tests_grant.rs` against `fake.rs`, a loopback GitHub with state.
- `config/github_acts.rs` (`[github.acts]`), `rpc/grants.rs` (`confirm_github`), `fact/github.rs` (the rows), and
  `tests_first_request.rs` (`the_github_acts_cost_the_first_request_nothing`).

*— written by Tabitha/Claude*
