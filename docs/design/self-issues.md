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

## The label is a rule, not a wall

Agents file issues under the owner's account, so the author alone does not tell his work from an agent's: the label
does, and it is his to put on. No tool of Theseus's own labels an issue or creates one (`github_acts` replies to,
resolves and comments on review threads, and deletes the owner's own comments). A command, a script or an MCP server
that holds his GitHub login could put the label on. Until issue 174 the gate read each call for the label's words and
refused it; a script hid the words all the same, and the check is gone.

What stands behind a label that is not his: the work it starts costs at most the day budget, and nothing of it is
published before his press on the card.

The night's limits hold unchanged: the nightly cap on starts, the day budget, the keel guard and the owner's
signature on anything keel-held.

## What `theseus self log` says

Each issue taken is a `self.backlog.filed` row whose words are "taken from the owner's issues: #N: title", with the
repository and number in its evidence. An edited issue is new evidence on the item it already has.

*— written by Tabitha/Claude*
