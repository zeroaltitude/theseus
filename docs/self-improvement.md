# Self-improvement on your own Theseus

Theseus can find faults in its own code, fix them, and offer you each fix. This page is how you set that up when the
shared Theseus is somebody else's repository. How the loop itself works is in `docs/design/`.

## What happens to a fix

There is one shared Theseus, the **root**: the repository this build comes from. A fix your Theseus makes to itself is
built and tested in a folder of its own, and a second model reads it. Then you are asked:

| The question | A yes | The setting |
|---|---|---|
| Send it? | It goes to your **fork** on GitHub, where anyone can read it, and a pull request is opened on the root under your name. | `[contribute] keep`, `propose` |
| Use it here? | Your Theseus is built from the root's code of today with this fix and the others you use, checked, and restarts on it. | `[self] install` |

`keep` and `propose` are `"ask"` (the default), `"yes"` or `"no"`. With `propose = "no"` the first card asks about your
fork alone. The card has a third button, **Approve, and always from now on**; `theseus grants` shows it and
`theseus grants end ID` ends it. A standing yes still tells you what went out, each time.

What is sent is one commit, made for sending: the files of the fix, the title and text you see on the card, and your
account's GitHub no-reply address. Nothing else leaves: not the fault's evidence, not the report, not a log. The text says
what was wrong and what changed, how it was checked, and which model read it, and that Theseus wrote it.

**What is never sent, whatever you said:**

- a change that holds a secret, or anything of your own: names, ids, e-mail addresses, your home folder, your machine's
  name, or eight words in a row from the conversation it came from. You are told what kind of thing it is and where;
- a change to a guarded part of Theseus (its approvals, its budgets, its keel, the project's own checks). You may still use
  it here, by your own press in your private chat;
- anything to the root's `main`. Only the people who keep the root merge.

**What is said on your pull request comes to you.** Once an hour Theseus looks at what the project's own people wrote there, and at
the project's checks. You get what was said in a sentence, and what should follow, made ready:

- a question has an answer ready. The card shows the whole comment; a yes sends it under your name. Its third button is a
  standing yes for answers alone;
- a wish, or a check that failed, goes back to be built. The new version is checked and read like the first, and its card
  shows the whole change. A yes puts it on the same pull request as one more commit;
- the rest is yours to answer, and Theseus says so.

What strangers write there starts nothing. An answer that holds something of your own, by the check above, is not sent.

**Two do not mend one thing.** Before Theseus builds a fix it asks whether the root has it: on its main already, in an open pull
request, or in one that was declined. Then you are told which, and nothing is built; `theseus self retry ITEM` builds it all the
same.

At most three of your pull requests are open at once. Once an hour Theseus asks GitHub how they stand. When one is
accepted, the root's own copy takes the fix's place in your next build. When one is declined, you choose: go on using it
here, or let it go. Either way its branch goes from your fork; the pull request keeps its commit. `theseus self revert COMMIT` takes a fix you use out again. A fix you use that no longer fits the root's
code stops the next build, and you say whether it goes: nothing you use is dropped by itself.

## Setting it up

```
theseus self setup                 look, show what it would do, and do it after your yes
theseus self setup --plan          only look (--json: for the agent that sets Theseus up for you)
theseus self setup --apply ID       do that plan with no question
theseus self setup --remove        take away what it made (with --plan and --apply too)
```

An agent can carry the setup for you. The plan marks each step as done, to do, or **yours**, and `--apply` takes the id the
plan printed: if anything moved since, it changes nothing and says so. What is yours is never done for you: the key, a
system package, and starting self-improvement, which costs money. For those the plan has the words for you, the one
command you run, and how the agent sees that it is done. No key is in any plan.

It checks the machine and its tools, helps you make a GitHub key, makes your fork and a clone, installs the pinned Rust and
the two tools the checks need, writes the settings (your old file is kept beside them), and builds Theseus once as a proof.
A fix is read by another model than the one that wrote it: where your settings name one model only, the setup adds a second
of the same provider (`[self] reviewer_profile`), or says that this step is yours.
Run it again whenever something is missing: what is done is found again and not done twice. It never runs anything as
root; a missing system package is yours to install, and it says which. It writes over nothing it did not make: what is in its
way it names and leaves.

In your private chat, `self setup` shows the same plan on a card. A yes there does the long parts. The key and the settings
are finished at a terminal, because a key is never typed in a chat.

**What it needs.** A GitHub account; Linux with git, a C compiler, Python 3, Node 22 with npm; 12 GB of memory with swap and
60 GB of free disk. On a smaller machine it offers to **only report** (`[contribute] only_report = true`): nothing is built,
and one card at a time asks whether to tell the root about a fault. A report holds the fault's kind, how often it was
seen and the build, and no example.

### The GitHub key

The key is a classic token with one box ticked, `public_repo`. It can change every public repository your account can
change (code, and settings such as hooks and collaborators), make new public ones, star, and open pull requests as you. It
cannot see private repositories, delete one, or change your account. GitHub has no narrower key that can open a pull
request on a project you are not a member of. Theseus uses it to make your fork, put branches on it, and open pull requests
and reports on the root.

It is kept in 1Password. Without 1Password, put it in a file only you can read and give `--key file:PATH`: every program
you run can read that file, Theseus's own builds too. A variable is refused, because every program Theseus starts would
get it. The daemon alone uses the key, in a request's header and in the one git process that pushes; no model, job, build
or gate is given it.

A fine-grained key for your fork alone is narrower and works too, with `--key`: then a yes puts the fix on your fork, and
Theseus gives you GitHub's own page, filled in, for the last press.

End the key at <https://github.com/settings/tokens> when you no longer want it. `--remove` empties nothing in 1Password:
it tells you which item to take out. What self-improvement built beside the clone it names and leaves too.

## By hand

A config that is a note in 1Password is not written by the setup. These are the lines:

```toml
[self]
mode = "act"
repo = "/home/you/.theseus/self/source"   # the clone; its `origin` is the root
remote = "origin"
install = "ask"

[contribute]
fork = "you/theseus"

[secrets]
github_contribute = "op://<vault>/Theseus GitHub/credential"
```

In the clone: `git config theseus.pushmain never`, and `user.name` and `user.email` as your GitHub account shows them.

## If the root is yours

An install with a checkout and no `[contribute]` section (or a `fork` that is the root) goes the same road with its fixes, and
merges them itself. You are asked once for each fix, on one card that shows all of what would be public. Nothing of it is on
GitHub before your yes. After it:

1. the fix goes to a branch of the root, `self/…`, and a pull request is opened, with exactly the title and text of the card;
2. Theseus merges it with `main` of that moment, runs the project's whole gate on the merge, signs it and pushes `main`,
   never by force, and only if nobody moved it meanwhile;
3. GitHub shows the pull request as merged. Theseus adds one line to it, takes the branch away, and installs the fix if
   `[self] install` says so.

If somebody of the project writes on the pull request while the gate runs, `main` waits until it was read: an answer has its card, an
asked change goes on the same pull request, and what only you can say asks you whether the merge goes on.

If it does not come to that (the gate is red, something else changed the same place), the pull request is closed with the
reason in one sentence. You may merge or close it yourself on GitHub: Theseus takes your word for it. A stop in between, or
a GitHub that does not answer, loses nothing: it goes on where it was. `theseus self revert COMMIT` goes the same way, and so
does a fix Theseus takes back by itself.

**The key.** The branch and `main` go with whatever git itself uses in that checkout. The pull request needs a GitHub key that
may write to the root: `[github] token_secret`, the one the loop reads the root's issues with. Without one Theseus says so once,
and joins nothing until it has it.

A fix that holds something of your own, by the same check as above, goes back to be written again before anything is asked. A
change to a guarded part is named on the card, and then only your press in your private chat says yes.

`theseus self setup` says that there is nothing for it to do here. If the root turns
out not to be yours to push to, take `repo` out of `[self]` and run the setup: it makes a fork and a clone of its own. A
`[contribute]` section with neither a `fork` nor `only_report` does not load, so a half-made setup is never taken for
the root's own.

## Not there yet

Theseus has no releases to update to: until it has, the root's `main` stands for the next release. It does not claim a fault before
it builds the fix: two that begin on the same day may both build it.
