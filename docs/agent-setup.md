# Setting Theseus up for the person you work for

You are an agent, and your person said something like "set up Theseus on this machine for me". This page is for you. If
you are that person, one sentence to your agent is enough, or do it yourself with [setup.md](setup.md).

Theseus runs on Linux with systemd (WSL2 included). It is built on the machine, which takes 20 to 30
minutes (longer on fewer than eight cores), 20 GB of disk and 8 GB of memory. You do the steps. Your person decides, and keeps their keys to themselves.

## Two rules

- **You never see a key.** Do not ask for one, do not take one in the chat, and do not open a file that holds one. Your
  person types theirs into a command in their own terminal, which shows nothing of it. You are told that a key is there,
  and whether its maker takes it. If they paste one into the chat, ask them to replace it where they made it.
- **A step that says `yours` is your person's.** Send them its `say` and its `run` (some have none), as they are, and wait. Do not run it
  for them, and do not write another command in its place: `run` already does everything that is needed there. When a new look at
  the plan still says `yours`, it has not worked yet: tell them what is missing and wait. Never get it some other way.

## Two commands

Each looks first and changes nothing (`--plan`), then does exactly the plan it showed (`--apply ID`), and asks nothing.
Every step has a `state`: `done`, `to_do` (`--apply` does it) or `yours`. When something has changed in between, the ID is
refused and nothing is done: look again. Write nothing into the checkout, a log neither: a changed checkout is another plan.
`theseus init --apply` and `scripts/setup.sh --wait` end with 0 when nothing is left, and with 3 when something is your person's;
`scripts/setup.sh --apply` ends with 0 as soon as the work has begun.

```bash
git clone https://github.com/zeroaltitude/theseus && cd theseus

# 1. The programs. Usually one thing is theirs first: a line with sudo, for a compiler and a few tools.
scripts/setup.sh --plan --json
scripts/setup.sh --apply ID     # works in the background, and comes back at once
scripts/setup.sh --wait         # waits for its end, and says how it ended and what comes next

# 2. The settings, and the start. Theirs: `theseus init --keys`, in their own terminal.
~/.local/bin/theseus init --plan --json
~/.local/bin/theseus init --apply ID
```

Tell your person how long the build takes when you give them the line with sudo, and that you will come back to them after it.
**In the same message send them the tables below**: Theseus needs the first two, only they can get them, and the build leaves them the time.

<!-- the needs of crates/theseus-protocol/src/setup.rs: a test writes it -->
| | What it is | Where, and what to do there | What it asks and costs |
|---|---|---|---|
| **Claude** | the model that thinks and answers | <https://platform.claude.com/keys/api-keys>: make an account, buy credit under Billing, then press Create key | A card and prepaid credit. Roughly $2 to $60 a month for 40 messages a day, by the models it uses, and more when it works with tools |
| **Jev** | the judge that picks a model for each message and checks whether an action can be undone, from TypeSafe | <https://console.typesafe.ai/keys>: sign in, add credit under Settings, Billing, then make a key | A card and prepaid credit; there is no free amount. Less than $1 a month for 300 judgments a day |
<!-- its end -->

Worth adding, and theirs to take or leave; `theseus init` offers both after the two it needs:

<!-- the additions of crates/theseus-protocol/src/setup.rs: a test writes it -->
| | What it is | Where, and what to do there | What it asks and costs |
|---|---|---|---|
| **Web search** | so that it can look things up, with Brave | <https://api-dashboard.search.brave.com/app/keys>: make an account, take the Search plan, then press Add API Key | A card. The first 1,000 searches each month are free, the next 1,000 cost $5 |
| **Discord** | where you talk to it from anywhere, and where it tells you what it did | <https://discord.com/developers/applications?new_application=true>: give your bot a name and press Create; on its Bot page turn on Message Content Intent and save, then press Reset Token and copy the token | A Discord account. No payment is asked for |
<!-- its end -->

Give `--wait` the longest time limit your tool has. It comes back after nine minutes, with 4, when the build is not over:
give it again. Being cut off stops nothing but the waiting. The log has a line a minute, and long silences are normal. `theseus init --apply` may
take five minutes: that one works while you wait, so give it a limit that is long enough.

`theseus init --keys` asks your person for the two, tries each at once, offers web search and Discord in one list, which one Enter passes, and asks whether a task may start by itself and what this server is called. For
Discord it shows a code, which they send to their bot in a direct message within ten minutes. Tell them so. They can leave it at
any question, and the same command goes on from there. The plan's step `keys` tells you which are
there and which are missing, and never a key. It says of each whether its maker takes it, or that this could not be seen from here, which is
no fault: Theseus's service may be the only one that can read it. Tell your person no more than it says.

You need nothing else. Rust, Node, the web pages and the model that memory searches with are seen to by step 1. 1Password is one place for keys, not a
requirement. Do not write the settings yourself, and do not write a service file.

## How you know that it works

`theseus init --apply` starts Theseus as a service, asks it one question and shows the answer. After that
`theseus init --plan` has nothing `to do`. Then tell your person, in a few words: that it runs, and how to talk to it, by
terminal, browser and their bot; **everything under "Tell your person"**, which `--apply` prints and is true of this very
machine (whether commands run in a sandbox, whether tasks ask first, what is off, what it does without asking); and what is still
theirs, if anything is. Promise nothing about its safety that does not stand there.

## When something goes wrong

- **`--apply` fails.** It says what failed. Put that right, look at `--plan` again and apply the new ID: what is done
  is not done again.
- **It does not start, or does not answer.** `journalctl --user -u theseusd -n 40 --no-pager` says why.
- **The key is refused.** Ask your person to run `theseus init --keys` again. It changes what they answer and nothing else.
- **Theseus refuses you a command.** Some are your person's alone, and the refusal ends with the command to give them.

## Later, or undone

- **A newer Theseus:** `git pull` in the checkout, then `scripts/setup.sh --plan`, `--apply ID` and `--wait`. It builds, and
  starts the service again.
- **Taken away:** `PATH=~/.local/bin:$PATH scripts/user-service.sh uninstall --yes`, in the checkout, stops the service and
  removes it. The programs are the `theseus*` files in `~/.local/bin`. Settings, keys and everything it remembers are in
  `~/.theseus`: ask before you delete that.

## On request

The first two make a Theseus. Offer the other three once, at the end, and set one up only on a yes. All five work the same way:
`COMMAND --plan --json`, then `COMMAND --apply ID`.

<!-- the list of crates/theseus-protocol/src/setup.rs: a test writes it -->
| Command | What there is after it | What it does itself | Your person's own |
|---|---|---|---|
| `scripts/setup.sh` | Theseus's programs, built on this machine | `machine`, `rust`, `node`, `build`, `programs`, `memory`, `service` | `system`, `vault`, `settings` |
| `theseus init` | a Theseus that runs and answers, in a terminal and on its web page, and on Discord where that is added | `service`, `question` | `keys`, `linger` |
| `theseus lsp setup` | better answers to questions about code | `server-*`, `program`, `settings`, `unit`, `theseus`, `theseus-code-files`, `list`, `service`, `question`, `by-hand`, `services`, `delete`, `stays`, `remove` | `folders`, `not-running`, `yours`, `theseus-code-rust`, `theseus-code`, `restart`, `clone` |
| `theseus aws bootstrap` | an AWS account it can work in | nothing | `account`, `stacks` |
<!-- its end -->

More on the last two: [lsp-service.md](lsp-service.md); and `theseus aws
bootstrap`, which is all your person's: their account, and their money. With an account, Theseus can keep a copy of itself
there: [back-up-and-restore.md](back-up-and-restore.md).
