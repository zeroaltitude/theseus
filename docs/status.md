# Theseus: status and roadmap

_Updated 2027-01-02. Workspace version 2.0.0; newest release tag `release-1.0.6` (v1 patch6) at `b8b403b7`, 2026-11-14. The design document is at v0.92._

What works today, what is rough, and what comes next. The [README](../README.md) says what Theseus is. What this page said of
earlier builds is in [the history](status-history.md), and how each step was built is in Part III of [The Ship of
Theseus](the-ship-of-theseus.md).

**The beginning, in a picture:** [the first fifteen days](assets/timeline/theseus-timeline.png), to 8 October 2026 ([SVG](assets/timeline/theseus-timeline.svg)).
**The killer features:** [one page](design/killer-features.md), with where each stands.
**The north star:** [the plan](design/north-star-plan.md) to match or beat Claude Code at coding and delight, then to go further on
memory, personality, speed, scale and long tasks ([PDF](design/north-star-plan.pdf)).

## 2.0.0: say it once, and it sees the work through

**Version 2.0.0** is what seven weeks of daily use made of version 1. Its subject is work that is carried to its end. What you say
once is written down, done, checked by a second mind where the work deserves it, and told to you, with an Undo where one is
possible. It answers you while it works.

What changed most since 1.0.6:

- **The conversation is never held up.** [No command holds it](design/no-call-holds-the-conversation.md), a message gets [an answer at
  once](design/an-answer-at-once.md) beside the turn that works, and what was written while the daemon was down [is read when it is
  back](design/missed-messages.md).
- **Plans and work are one list:** projects, an Inbox, priorities and dates, on every surface ([how plans change](design/project-plans.md),
  [how a task stands](design/task-stages.md), [what a list shows](design/now-and-drawers.md)), and [panels](design/panels.md) of several
  roles with a blind reviewer.
- **It tells, and seldom asks.** No rule reads a command's words; labels stand [on one item](design/item-labels.md) and hold nothing;
  a command as root [runs and is told](design/sudo.md). What cannot be taken back still asks.
- **One memory, many points of view.** Each request is [built afresh from the whole memory](design/context-point-of-view.md). Threads,
  the growing transcript and its compaction are gone.
- **It changes its own settings when you ask** ([how](settings.md)), on one card, with a code from your phone for what matters most.
- **Work on Theseus is work like any other.** The self-improvement loop is gone. A finished change [lands by one tool](design/landing.md),
  and once a day Theseus [looks at its own records](design/improve.md) and mends what it finds, where it has a clone it may push to.

**Before you update from 1.x:** the store moves from format 59 to 63, one way, so make a backup; `theseusd check` with the new
program says which settings it refuses or ignores; `theseus ledger rebuild-exchanges`, once after the first start, puts your older
conversations where the new history finds them; and one memory now serves every place, shared ones too ([privacy](privacy.md)).
The release's notes have the whole list.

## Working today

- **Where you talk to it:** Discord (direct messages, channels, voice), the terminal (`theseus ask`, `chat`, and `tui`), and the
  web page the daemon serves. A conversation and a task are the same thing on each.
- **Tasks:** they outlive a restart, a crash and an upgrade. Each has a budget, a live card, questions that one answer clears
  everywhere, and a report. Routines, reminders, and watches that wait on the world with no model.
- **Your plans:** projects, milestones and tasks with priority, order and dates; what you mention as something to do is written down;
  today's calendar beside them; `theseus project take` has Theseus work through a project for a sum you name.
- **The model for each message,** picked by Jev with the effort: Claude Haiku 5.5, Sonnet 5.6, Opus 5.6 and Fable 5.2, and others you add
  over Anthropic's, OpenAI's or the Chat Completions protocol. A model you pin stays ([model and effort](design/model-and-effort.md)).
- **Memory:** recall over everything said, run and read, by words, names and meaning; the past searched word for word; imports from
  Claude Code, Codex and OpenClaw; a map of people, places and topics that grows, with an undo.
- **Code:** edits that say which errors they brought, reading and replacing by name, and language servers as a service of the machine
  ([lsp-service.md](lsp-service.md)).
- **The web:** search with Brave, and pages.
- **Accounts:** Google Workspace, AWS, GitHub (reading, and review comments that can be taken back), and MCP servers, those with a browser
  sign-in too. Theseus is an MCP server itself, off until you turn it on.
- **Commands** run as you, and work that was not yours to ask for runs under a light mask. In the sandbox a command has no network but what you
  list, and no credentials but what you grant.
- **What cannot be undone** is asked first, and the only copy of a file is not overwritten.
- **Money:** each call reserves its worst case; jobs have limits, the day has brakes, and each task and project says what it cost.
- **A copy off the machine,** in your own AWS account, settings included ([back-up-and-restore.md](back-up-and-restore.md)).
- **An identity:** every daemon has a key pair of its own, which no copy holds ([identity.md](design/identity.md)).
- **Another Theseus:** two servers are paired by both their owners, who compare one code. Then each may ask the other things and leave its owner a
  message, over a line on which both prove who they are. A partner is told nothing of yours ([partners.md](design/partners.md)). Nothing from outside
  reaches the daemon until `[server] listen` names an address for other servers.
- **Setup:** `scripts/setup.sh` and `theseus init`, or the agent you already have ([setup.md](setup.md)).
- **Speed:** start, restart, upgrade, a job's start and a plain turn are held to written budgets by the gate
  ([the budgets](development.md#budgets-the-code-is-held-to)).

**Built, and off until you say:** AWS hands on Lambda and Fargate (they need their stack), the MCP server, Jev's pick of a persona
(`[threads] persona_engage`), and memory's measured arms (`[memory] arm`).

## What is still rough

- **No long benchmark has run on 2.0.0.** The numbers in [Proof points](proof.md) are from October 2026, on 1.0.0 to 1.0.3. The 2.x line is where
  measuring begins again.
- **The new memory has not been measured** against the old way of building a request, in answers or in cost.
- **The judge of what can be undone has not been measured on a large set of real use.** It never learns from a remote service whether
  that keeps old versions, so it takes a delete there for final.
- **One memory in every place:** what was said in private can come up in a shared channel. Connect only places whose people you trust.
- **The record is raw.** A key that Theseus's vault never held is stored, and sent, as it was written. A value whose secret the daemon
  does not hold at that moment, or that a size limit cut in two, is not recognised on its way out.
- **Erasing imported history hides it.** Its text stays in the log and in backups until erasing in place is built.
- **A sandboxed command** holds a granted secret for its whole run, and a daemon run as root refuses sandboxed commands.
- **Who can see a Discord channel you bound private** is checked when the binding starts, so somebody added later is seen at the next start.
- **Partners are new.** What one of them may cost a day is five dollars and cannot be changed yet, and they have a command and no page.
- **The terminal UI** loads a conversation's newest 200 messages.
- **Under WSL,** health watches the virtual disk and not the Windows drive that holds it, which fills first.
- **Voice's** speech prices are Deepgram's published rates, not read from a bill.
- **There is nothing to download.** You build it ([#178](https://github.com/zeroaltitude/theseus/issues/178)).
- Linux only, by design. One daily user so far.

## What comes next

Open work is the [GitHub issues](https://github.com/zeroaltitude/theseus/issues), each planned for a version.

| Version | What is planned |
|---|---|
| **2.0.1** | The long benchmarks, and a measurement of the new context; typed work on other machines you own; the first AWS setup from Discord; proposals for the map of topics, answered in chat |
| **3.0.0** | The next phase of building: books written from your history, tools found by looking back at finished work, its own commands as tools, deeper AWS, its roadmap shown by itself, and hardening |
| **5.0.0** | The daemon, the command line and the index each on its own machine ([remote runtimes](design/remote-runtimes.md)), working ahead on the likely next ask ([speculation](design/speculation.md)), and small collectors on other machines |

## The releases so far

| Version | Date | Its subject |
|---|---|---|
| 2.0.0 | this one | Say it once, and it sees the work through |
| 1.0.6 | 2026-11-14 | It asks before it does the one thing it cannot undo |
| 1.0.5 | 2026-11-12 | It builds, gates and lands its own change |
| 1.0.4 | 2026-11-06 | Jev chooses the model, and the approve lists go |
| 1.0.3 | 2026-10-28 | Trust, privacy and content |
| 1.0.2 | 2026-10-24 | The second fix release: voice, live learning, the Operations page |
| 1.0.1 | 2026-10-23 | The first fix release: Google Workspace, faster threads, one way of telling |
| 1.0.0 | 2026-10-18 | v1: the feature set of the design document |
