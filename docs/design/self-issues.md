# The owner's issues as self-improvement work (issue 128)

The self-improvement loop's night reads the repository's open GitHub issues live and takes the owner's own as work.
The owner, 2026-12-13: "let's have it take ones authored by me and with the self-improvement label please".

## What is taken

An issue is taken only when **both** locks hold (`rsi/backlog/issues.rs`, `Issue::taken`):

1. **The owner's account wrote it.** The account is the one the daemon's GitHub token belongs to (`GET /user`), so
   no setting names it and no setting can widen it.
2. **It carries the `self-improvement` label** (in any case).

Either alone takes nothing: an issue of his without the label, and a labelled issue another account wrote, are both
left out, and their words reach nothing. GitHub's own filter asks for both (`labels=self-improvement&creator=<login>`),
and each issue of the answer is checked again.

**Only the title and body are the work.** The item's objective carries the title and the body (up to 4,000
characters, cut and marked past that); no label but the lock, no other field, and **no comment is ever fetched**.
The text still reaches a model only as the objective of a task the owner can see and drop.

## How it is read

`rsi/backlog/issues/live.rs`: GitHub's REST API with the daemon's own token (`[github] token_secret`), two GETs and
nothing else (`Verb` has one variant). Redirects are not followed, the token is one sensitive header and no error
holds it. A read that fails (no token, no answer, a body that is not a listing, a repository that is not
`owner/name`) leaves the rest of the night's backlog as it was, and the night's note says it failed.

`[self_issues]` is **on by default** and reads nothing until `repo` names a repository. `endpoint` points the read at
a loopback stand-in in tests. `file` is `self.open_work`'s listing only; the night does not read it.

## The label is the lock

Agents file issues under the owner's account, so the author lock alone does not tell his work from an agent's: the
label does. No Theseus session may put it on an issue or file an issue carrying it:

- **The typed GitHub acts** (`github_acts`) reply to, resolve and comment on review threads and delete the owner's
  own comments. None labels an issue or creates one.
- **The gate refuses the writes that name it** (`issues::label_refusal`, asked beside the other owner-only refusals,
  before any approval): a program or a terminal whose text writes to GitHub (`gh issue create --label`, `gh issue
  edit --add-label`, `gh pr edit --add-label`, `gh api …/labels -f …`, a GraphQL mutation, a POST to GitHub's API by
  `curl`); an HTTP request to a GitHub host whose method is not a read; and any MCP tool whose name is not a read
  (list, get, search, read, find, query, view, show, fetch), whatever its server is called. A read is never refused:
  `gh issue list --label self-improvement`, a GET, a search, a grep over the words.

**What else could, holding the same GitHub login:**

- A Theseus job that hides the words, for example by writing a script and then running it, or by building the
  label's name from parts. A job's shell sees the owner's `gh` login (`~/.config/gh/hosts.yml` is not among the
  credentials a job's view covers). What holds such a job is the owner's approval of the run and the gate's other
  rules, not this check. Covering the `gh` login in every job's view would close it, and would also take `gh` from
  every job that uses it: that is the owner's choice, not made here.
- An MCP tool whose name reads as a read but writes.
- Any other agent or program on his machines that holds his `gh` login or a token of his: the OpenClaw agents, a
  script, a browser session. The label is a rule for them, not a wall.

The night's limits hold unchanged: the nightly cap on starts, the day budget, the keel guard and the owner's
signature on anything keel-held.

## What `theseus self log` says

Each issue taken is a `self.backlog.filed` row whose words are "taken from the owner's issues: #N: title", with the
repository and number in its evidence. An edited issue is new evidence on the item it already has.

*— written by Tabitha/Claude*
